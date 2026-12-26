use crate::error::{Error, Result};
use chrono::Utc;
use music_tag_taglib::AudioFile;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const NEWEST: &str = "julianday(created_at) DESC,id DESC";

pub fn path_key(path: &str) -> String {
    let normalized = std::fs::canonicalize(path).ok();
    normalized_key(normalized.as_deref().unwrap_or_else(|| Path::new(path)))
}

/// Paths from scans and rename plans already have a canonical parent. Keep
/// case and literal backslashes on Linux, including for uncreated targets.
pub(crate) fn normalized_key(path: &Path) -> String {
    let text = crate::files::display(path);
    if cfg!(windows) {
        text.replace('/', "\\").to_lowercase()
    } else {
        text
    }
}

pub fn connect(root: &Path) -> Result<Connection> {
    let mut connection = Connection::open(root.join("MusicTag.db"))?;
    connection.busy_timeout(std::time::Duration::from_secs(10))?;
    connection.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS history (
            id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL,
            created_at TEXT NOT NULL, tags TEXT NOT NULL, backup_path TEXT,
            fingerprint_size INTEGER, fingerprint_mtime INTEGER,
            path_key TEXT, fingerprint_sha256 TEXT, backup_sha256 TEXT,
            source_mtime INTEGER, operation_state TEXT NOT NULL DEFAULT 'saved');
        CREATE TABLE IF NOT EXISTS migrations (source TEXT PRIMARY KEY, imported_at TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS batch_operations (
            id TEXT PRIMARY KEY, kind TEXT NOT NULL, created_at TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS batch_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            operation_id TEXT NOT NULL REFERENCES batch_operations(id) ON DELETE CASCADE,
            history_id INTEGER UNIQUE, path TEXT NOT NULL, rename_snapshot TEXT,
            restored INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX IF NOT EXISTS batch_items_operation_id ON batch_items(operation_id, id DESC);",
    )?;
    // Serialize schema inspection and ALTERs. Multiple read requests can open
    // the database together on the first run after an upgrade.
    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let columns = {
        let mut statement = transaction.prepare("PRAGMA table_info(history)")?;
        statement
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<std::result::Result<std::collections::HashSet<_>, _>>()?
    };
    for (name, definition) in [
        ("path_key", "TEXT"),
        ("fingerprint_sha256", "TEXT"),
        ("backup_sha256", "TEXT"),
        ("source_mtime", "INTEGER"),
        ("operation_state", "TEXT NOT NULL DEFAULT 'saved'"),
    ] {
        if !columns.contains(name) {
            transaction.execute_batch(&format!(
                "ALTER TABLE history ADD COLUMN {name} {definition}"
            ))?;
        }
    }
    // Backfill old/imported rows with the same platform-specific path key.
    let missing = {
        let mut statement =
            transaction.prepare("SELECT id,path FROM history WHERE path_key IS NULL")?;
        statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (id, path) in missing {
        transaction.execute(
            "UPDATE history SET path_key=?1 WHERE id=?2",
            params![path_key(&path), id],
        )?;
    }
    transaction
        .execute_batch("CREATE INDEX IF NOT EXISTS history_key_id ON history(path_key,id DESC);")?;
    transaction.commit()?;
    Ok(connection)
}

pub fn file_hash(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub fn record(
    root: &Path,
    original: &AudioFile,
    backup: Option<&Path>,
    operation_id: &str,
) -> Result<i64> {
    let mut conn = connect(root)?;
    let backup_hash = backup.map(file_hash).transpose()?;
    let source_mtime = std::fs::metadata(&original.path)
        .ok()
        .map(|meta| crate::files::modified_stamp(&meta));
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO history(path,path_key,created_at,tags,backup_path,backup_sha256,source_mtime,operation_state)
         VALUES(?1,?2,?3,?4,?5,?6,?7,'pending')",
        params![original.path, path_key(&original.path), Utc::now().to_rfc3339(),
            serde_json::to_string(&original.tags)?, backup.map(|p| p.to_string_lossy().into_owned()),
            backup_hash,source_mtime],
    )?;
    let history_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO batch_items(operation_id,history_id,path) VALUES(?1,?2,?3)",
        params![operation_id, history_id, original.path],
    )?;
    tx.commit()?;
    Ok(history_id)
}

pub(crate) fn begin_batch_operation(root: &Path, kind: &str) -> Result<String> {
    if !matches!(kind, "save" | "rename") {
        return Err(Error::new("invalid_operation", "不支持的批量操作类型"));
    }
    let id = crate::unique_id();
    connect(root)?.execute(
        "INSERT INTO batch_operations(id,kind,created_at) VALUES(?1,?2,?3)",
        params![id, kind, Utc::now().to_rfc3339()],
    )?;
    Ok(id)
}

pub(crate) fn batch_operations(root: &Path) -> Result<Value> {
    let conn = connect(root)?;
    let mut statement = conn.prepare(
        "SELECT o.id,o.kind,o.created_at,COUNT(i.id),SUM(i.restored),
         SUM(CASE WHEN i.restored=0 AND (i.rename_snapshot IS NOT NULL OR
             (h.backup_path IS NOT NULL AND h.operation_state='saved')) THEN 1 ELSE 0 END)
         FROM batch_operations o JOIN batch_items i ON i.operation_id=o.id
         LEFT JOIN history h ON h.id=i.history_id
         GROUP BY o.id ORDER BY o.created_at DESC,o.rowid DESC LIMIT 1000",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(json!({
            "operation_id":row.get::<_,String>(0)?,
            "kind":row.get::<_,String>(1)?,
            "created_at":row.get::<_,String>(2)?,
            "items":row.get::<_,usize>(3)?,
            "restored":row.get::<_,usize>(4)?,
            "remaining_candidates":row.get::<_,usize>(5)?,
        }))
    })?;
    Ok(json!({"operations":rows.collect::<std::result::Result<Vec<_>,_>>()?}))
}

#[derive(Debug, PartialEq)]
pub(crate) struct BatchItem {
    pub id: i64,
    pub history_id: Option<i64>,
    pub path: String,
    pub rename_snapshot: Option<String>,
    pub restored: bool,
}

pub(crate) fn batch_items(root: &Path, operation_id: &str) -> Result<Vec<BatchItem>> {
    let conn = connect(root)?;
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM batch_operations WHERE id=?1)",
        [operation_id],
        |row| row.get(0),
    )?;
    if !exists {
        return Err(Error::new("operation_not_found", "批量操作记录不存在"));
    }
    let mut statement = conn.prepare(
        "SELECT i.id,i.history_id,COALESCE(h.path,i.path),i.rename_snapshot,i.restored
         FROM batch_items i LEFT JOIN history h ON h.id=i.history_id
         WHERE i.operation_id=?1 ORDER BY i.id DESC",
    )?;
    let rows = statement.query_map([operation_id], |row| {
        Ok(BatchItem {
            id: row.get(0)?,
            history_id: row.get(1)?,
            path: row.get(2)?,
            rename_snapshot: row.get(3)?,
            restored: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
}

pub(crate) fn record_batch_rename(
    tx: &rusqlite::Transaction<'_>,
    operation_id: &str,
    path: &str,
    snapshot: &str,
) -> Result<()> {
    tx.execute(
        "INSERT INTO batch_items(operation_id,path,rename_snapshot) VALUES(?1,?2,?3)",
        params![operation_id, path, snapshot],
    )?;
    Ok(())
}

pub(crate) fn finish_batch_rename(tx: &rusqlite::Transaction<'_>, id: i64) -> Result<()> {
    if tx.execute(
        "UPDATE batch_items SET restored=1 WHERE id=?1 AND rename_snapshot IS NOT NULL AND restored=0",
        [id],
    )? != 1
    {
        return Err(Error::new("operation_changed", "该改名条目已被另一操作更新"));
    }
    Ok(())
}

pub fn set_fingerprint(root: &Path, id: i64, path: &Path, expected_hash: &str) -> Result<()> {
    let guard = crate::files::read_guard(path)?;
    let meta = guard.metadata()?;
    let hash = file_hash(path)?;
    if hash != expected_hash {
        return Err(Error::new(
            "file_changed",
            "保存后的文件已被其它程序修改，未启用这条撤销记录",
        ));
    }
    let changed = connect(root)?.execute(
        "UPDATE history SET fingerprint_size=?1,fingerprint_mtime=?2,fingerprint_sha256=?3,operation_state='saved' WHERE id=?4",
        params![meta.len() as i64,crate::files::modified_stamp(&meta),hash,id],
    )?;
    if changed != 1 {
        return Err(Error::new("history", "保存记录已不存在"));
    }
    Ok(())
}

pub fn history(root: &Path, path: &str) -> Result<Value> {
    let conn = connect(root)?;
    let mut statement = conn.prepare(&format!("SELECT id,path,created_at,tags,backup_path,fingerprint_size,fingerprint_mtime,fingerprint_sha256,operation_state
        FROM history WHERE path_key=?1 ORDER BY {NEWEST} LIMIT 1000"))?;
    let rows = statement.query_map([path_key(path)], |row| {
        let tags: String = row.get(3)?;
        let backup: Option<String> = row.get(4)?;
        let hash: Option<String> = row.get(7)?;
        let state: String = row.get(8)?;
        Ok((json!({"id":row.get::<_,i64>(0)?,"path":row.get::<_,String>(1)?,
            "created_at":row.get::<_,String>(2)?,"tags":serde_json::from_str::<Value>(&tags).unwrap_or(json!({})),
            "can_undo":false,"operation_state":state}), backup, row.get::<_,Option<u64>>(5)?, row.get::<_,Option<i64>>(6)?, hash,state))
    })?;
    let mut result = Vec::new();
    for (index, row) in rows.enumerate() {
        let (mut value, backup, size, mtime, hash, state) = row?;
        let matches_file = std::fs::metadata(path).ok().is_some_and(|meta| {
            size == Some(meta.len()) && mtime == Some(crate::files::modified_stamp(&meta))
        });
        value["can_undo"] = json!(
            index == 0
                && state == "saved"
                && hash.is_some()
                && matches_file
                && backup
                    .as_deref()
                    .is_some_and(|backup| safe_backup(root, Path::new(backup)).is_ok())
        );
        result.push(value);
    }
    Ok(Value::Array(result))
}

pub struct UndoRecord {
    pub id: i64,
    pub backup: PathBuf,
    pub size: Option<u64>,
    pub modified: Option<i64>,
    pub fingerprint: String,
    pub backup_fingerprint: String,
    pub source_mtime: Option<i64>,
}

pub fn safe_backup(root: &Path, path: &Path) -> Result<PathBuf> {
    let allowed = std::fs::canonicalize(root.join("backups"))?;
    let backup = std::fs::canonicalize(path)?;
    if backup == allowed || !backup.starts_with(&allowed) || !backup.is_file() {
        return Err(Error::new(
            "undo",
            "备份路径超出程序备份目录或备份文件不可用",
        ));
    }
    Ok(backup)
}

pub fn undo_record(root: &Path, path: &str, expected_history: Option<i64>) -> Result<UndoRecord> {
    let conn = connect(root)?;
    // Never skip the newest operation merely because it has no backup or its
    // commit failed. That would undo through a newer, untracked edit.
    let record = conn.query_row(&format!("SELECT id,backup_path,fingerprint_size,fingerprint_mtime,fingerprint_sha256,backup_sha256,source_mtime,operation_state
        FROM history WHERE path_key=?1 ORDER BY {NEWEST} LIMIT 1"), [path_key(path)], |row| {
        Ok((row.get::<_,i64>(0)?,row.get::<_,Option<String>>(1)?,row.get::<_,Option<u64>>(2)?,
            row.get::<_,Option<i64>>(3)?,row.get::<_,Option<String>>(4)?,row.get::<_,Option<String>>(5)?,
            row.get::<_,Option<i64>>(6)?,row.get::<_,String>(7)?))
    }).optional()?;
    let Some((id, backup, size, modified, hash, backup_hash, source_mtime, state)) = record else {
        return Err(Error::new(
            "undo_unavailable",
            "当前文件没有可撤销的保存记录",
        ));
    };
    if expected_history.is_some_and(|expected| expected != id) {
        return Err(Error::new(
            "history_conflict",
            "此文件还有较新的标签修改，或该批次的备份已过期",
        ));
    }
    if state != "saved" {
        return Err(Error::new(
            "undo_unavailable",
            "最近的保存或撤销记录尚未完成，请保留备份目录并重新读取文件",
        ));
    }
    let (Some(backup), Some(fingerprint), Some(backup_fingerprint)) = (backup, hash, backup_hash)
    else {
        return Err(Error::new(
            "undo_unavailable",
            "最近一次操作没有完整的文件备份，无法安全撤销",
        ));
    };
    Ok(UndoRecord {
        id,
        backup: PathBuf::from(backup),
        size,
        modified,
        fingerprint,
        backup_fingerprint,
        source_mtime,
    })
}

pub fn begin_undo(root: &Path, id: i64) -> Result<()> {
    if connect(root)?.execute(
        "UPDATE history SET operation_state='undo_pending' WHERE id=?1 AND operation_state='saved'",
        [id],
    )? != 1
    {
        return Err(Error::new("undo", "撤销记录已改变，请刷新后重试"));
    }
    Ok(())
}

pub fn abort_undo(root: &Path, id: i64) -> Result<()> {
    connect(root)?.execute(
        "UPDATE history SET operation_state='saved' WHERE id=?1 AND operation_state='undo_pending'",
        [id],
    )?;
    Ok(())
}

pub fn finish_undo(root: &Path, id: i64, path: &Path, restored_hash: &str) -> Result<()> {
    let mut conn = connect(root)?;
    let guard = crate::files::read_guard(path)?;
    let meta = guard.metadata()?;
    if file_hash(path)? != restored_hash {
        return Err(Error::new(
            "file_changed",
            "撤销完成后文件又被其它程序修改，未更新历史",
        ));
    }
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM history WHERE id=?1", [id])?;
    tx.execute(
        "UPDATE batch_items SET restored=1 WHERE history_id=?1",
        [id],
    )?;
    let previous:Option<(i64,Option<String>,String)> = tx.query_row(&format!(
        "SELECT id,fingerprint_sha256,operation_state FROM history WHERE path_key=?1 ORDER BY {NEWEST} LIMIT 1"),
        [path_key(&crate::files::display(path))],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).optional()?;
    // Rebase only an identical preceding state. An external edit between saves
    // remains a boundary in the undo chain, even when timestamps were retained.
    if let Some((previous_id, Some(hash), state)) = previous {
        if hash == restored_hash && state == "saved" {
            tx.execute(
                "UPDATE history SET fingerprint_size=?1,fingerprint_mtime=?2 WHERE id=?3",
                params![
                    meta.len() as i64,
                    crate::files::modified_stamp(&meta),
                    previous_id
                ],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub fn remove(root: &Path, id: i64) -> Result<()> {
    let mut conn = connect(root)?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM batch_items WHERE history_id=?1", [id])?;
    tx.execute("DELETE FROM history WHERE id=?1", [id])?;
    tx.commit()?;
    Ok(())
}

pub fn prune(root: &Path, path: &str, count: usize) -> Result<()> {
    let mut conn = connect(root)?;
    let tx = conn.transaction()?;
    let old = {
        let mut statement = tx.prepare(&format!("SELECT id,backup_path FROM history WHERE path_key=?1 ORDER BY {NEWEST} LIMIT -1 OFFSET ?2"))?;
        statement
            .query_map(params![path_key(path), count as i64], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (id, _) in &old {
        tx.execute("DELETE FROM history WHERE id=?1", [id])?;
    }
    tx.commit()?;
    for (_, backup) in old {
        if let Some(backup) = backup {
            if let Ok(backup) = safe_backup(root, Path::new(&backup)) {
                // Failed deletion leaves an orphan recovery copy, never a
                // history entry pointing to a prematurely deleted backup.
                std::fs::remove_file(backup)?;
            }
        }
    }
    Ok(())
}
