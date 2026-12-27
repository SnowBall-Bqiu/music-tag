mod recovery;
use crate::error::{Error, Result};
use chrono::Utc;
use music_tag_taglib::AudioFile;
pub(crate) use recovery::{cleanup_batches, confirm_write, pending_writes};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

// Imported dates may be in the future. Native commits use monotonically
// increasing IDs. Only imported rows are ordered by the source timestamp.
const NEWEST: &str = "(operation_state='imported') ASC,CASE WHEN operation_state='imported' THEN julianday(created_at) END DESC,id DESC";
const SCHEMA: i64 = 4;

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
    connection.execute_batch("PRAGMA foreign_keys=ON;")?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version == SCHEMA {
        return Ok(connection);
    }
    if version > SCHEMA {
        return Err(Error::new(
            "database_version",
            "数据目录由更新版本创建，请使用相应版本打开",
        ));
    }
    connection.execute_batch(
        "PRAGMA journal_mode=WAL;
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
        ("source_identity", "TEXT"),
        ("source_streams", "TEXT"),
        ("source_sha256", "TEXT"),
        ("expected_sha256", "TEXT"),
        ("tag_changes", "TEXT"),
        ("fingerprint_identity", "TEXT"),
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
    transaction.execute_batch("UPDATE history SET operation_state='imported'
        WHERE operation_state='saved' AND backup_path IS NULL AND fingerprint_sha256 IS NULL
        AND NOT EXISTS(SELECT 1 FROM batch_items i WHERE i.history_id=history.id);
        CREATE INDEX IF NOT EXISTS batch_rename_path ON batch_items(path,id DESC) WHERE restored=0 AND rename_snapshot IS NOT NULL;
        CREATE INDEX IF NOT EXISTS pending_writes ON history(path_key) WHERE operation_state IN ('pending','undo_pending');
        DELETE FROM batch_operations WHERE NOT EXISTS(SELECT 1 FROM batch_items i WHERE i.operation_id=batch_operations.id);")?;
    transaction.pragma_update(None, "user_version", SCHEMA)?;
    transaction.commit()?;
    Ok(connection)
}

pub(crate) fn ensure_settled(conn: &Connection, key: &str) -> Result<()> {
    let unsettled:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM history WHERE path_key=?1 AND operation_state IN ('pending','undo_pending'))",[key],|r|r.get(0))?;
    if unsettled {
        return Err(Error::new(
            "recovery_pending",
            "这首歌存在未确认的保存或撤销，请先核对文件和备份再继续",
        ));
    }
    Ok(())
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
    verified: &AudioFile,
    backup: Option<&Path>,
    operation_id: &str,
    expected_hash: &str,
) -> Result<i64> {
    let mut conn = connect(root)?;
    let source = Path::new(&original.path);
    let identity = crate::files::file_identity(&crate::files::read_guard(source)?)?;
    let streams = crate::files::stream_hashes(source)?;
    let source_hash = file_hash(source)?;
    let backup_hash = backup.map(file_hash).transpose()?;
    let backup_name = if let Some(copy) = backup {
        if backup_hash.as_ref() != Some(&source_hash)
            || crate::files::stream_hashes(copy)? != streams
        {
            return Err(Error::new(
                "backup_changed",
                "备份内容或扩展属性校验失败，已保留原文件",
            ));
        }
        Some(format!(
            "backups/{}",
            copy.file_name().unwrap().to_string_lossy()
        ))
    } else {
        None
    };
    // Record differences in the verified staging file. Changes to the current
    // file must never alter the comparison shown for an earlier save.
    // A null value means removal. A null patch means no known postimage.
    let mut changes = serde_json::Map::new();
    for (key, values) in &verified.tags {
        if original.tags.get(key) != Some(values) {
            changes.insert(key.clone(), json!(values));
        }
    }
    for key in original.tags.keys() {
        if !verified.tags.contains_key(key) {
            changes.insert(key.clone(), Value::Null);
        }
    }
    let source_mtime = crate::files::modified_stamp(&std::fs::metadata(source)?);
    let tx = conn.transaction()?;
    let key = path_key(&original.path);
    ensure_settled(&tx, &key)?;
    tx.execute(
        "INSERT INTO history(path,path_key,created_at,tags,backup_path,backup_sha256,source_mtime,operation_state,
            source_identity,source_streams,source_sha256,expected_sha256,tag_changes)
         VALUES(?1,?2,?3,?4,?5,?6,?7,'pending',?8,?9,?10,?11,?12)",
        params![original.path,key,Utc::now().to_rfc3339(),serde_json::to_string(&original.tags)?,
            backup_name,backup_hash,source_mtime,identity,serde_json::to_string(&streams)?,source_hash,expected_hash,serde_json::to_string(&changes)?],
    )?;
    let history_id = tx.last_insert_rowid();
    insert_operation(&tx, operation_id, "save")?;
    tx.execute(
        "INSERT INTO batch_items(operation_id,history_id,path) VALUES(?1,?2,?3)",
        params![operation_id, history_id, original.path],
    )?;
    tx.commit()?;
    Ok(history_id)
}

pub(crate) fn begin_batch_operation(_root: &Path, kind: &str) -> Result<String> {
    if !matches!(kind, "save" | "rename") {
        return Err(Error::new("invalid_operation", "不支持的批量操作类型"));
    }
    // Reserve a name only. Create the operation in the same transaction as
    // its first history or rename item, so no-op runs leave no orphan rows.
    Ok(crate::unique_id())
}
fn insert_operation(tx: &rusqlite::Transaction<'_>, id: &str, kind: &str) -> Result<()> {
    tx.execute("INSERT INTO batch_operations(id,kind,created_at) VALUES(?1,?2,?3) ON CONFLICT(id) DO NOTHING",
        params![id,kind,Utc::now().to_rfc3339()])?;
    Ok(())
}
pub(crate) fn operation_status(root: &Path, id: &str) -> Result<(bool, bool)> {
    Ok(connect(root)?.query_row(
        "SELECT COUNT(*)>0,COUNT(CASE WHEN i.restored=0 AND (i.rename_snapshot IS NOT NULL OR
        (h.backup_path IS NOT NULL AND h.operation_state='saved')) THEN 1 END)>0
        FROM batch_items i LEFT JOIN history h ON i.history_id=h.id WHERE i.operation_id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

#[cfg(test)]
pub(crate) fn batch_operations(root: &Path) -> Result<Value> {
    batch_page(root, &Value::Null)
}
pub(crate) fn batch_page(root: &Path, args: &Value) -> Result<Value> {
    let limit = args
        .get("limit")
        .map(|v| {
            v.as_i64()
                .filter(|n| (1..=1000).contains(n))
                .ok_or_else(|| Error::new("argument", "每页记录数应为 1–1000"))
        })
        .transpose()?
        .unwrap_or(1000);
    let offset = args
        .get("offset")
        .map(|v| {
            v.as_i64()
                .filter(|n| *n >= 0)
                .ok_or_else(|| Error::new("argument", "起始位置应为非负整数"))
        })
        .transpose()?
        .unwrap_or(0);
    let conn = connect(root)?;
    let mut statement = conn.prepare(
        "SELECT o.id,o.kind,o.created_at,COUNT(i.id),SUM(i.restored),
         SUM(CASE WHEN i.restored=0 AND (i.rename_snapshot IS NOT NULL OR
             (h.backup_path IS NOT NULL AND h.operation_state='saved')) THEN 1 ELSE 0 END)
         FROM batch_operations o JOIN batch_items i ON i.operation_id=o.id
         LEFT JOIN history h ON h.id=i.history_id
         GROUP BY o.id ORDER BY o.rowid DESC LIMIT ?1 OFFSET ?2",
    )?;
    let rows = statement.query_map(params![limit + 1, offset], |row| {
        Ok(json!({
            "operation_id":row.get::<_,String>(0)?,
            "kind":row.get::<_,String>(1)?,
            "created_at":row.get::<_,String>(2)?,
            "items":row.get::<_,usize>(3)?,
            "restored":row.get::<_,usize>(4)?,
            "remaining_candidates":row.get::<_,usize>(5)?,
        }))
    })?;
    let mut operations = rows.collect::<std::result::Result<Vec<_>, _>>()?;
    let more = operations.len() > limit as usize;
    operations.truncate(limit as usize);
    Ok(
        json!({"operations":operations,"limit":limit,"offset":offset,"has_more":more,"next_offset":more.then(||offset.saturating_add(limit))}),
    )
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
    insert_operation(tx, operation_id, "rename")?;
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
    let identity = crate::files::file_identity(&guard)?;
    let streams = serde_json::to_string(&crate::files::stream_hashes(path)?)?;
    let changed=connect(root)?.execute(
        "UPDATE history SET fingerprint_size=?1,fingerprint_mtime=?2,fingerprint_sha256=?3,
            operation_state='saved',fingerprint_identity=?5 WHERE id=?4 AND operation_state='pending'
            AND (source_streams IS NULL OR source_streams=?6) AND (expected_sha256 IS NULL OR expected_sha256=?3)",
        params![meta.len() as i64,crate::files::modified_stamp(&meta),hash,id,identity,streams],
    )?;
    if changed != 1 {
        return Err(Error::new("history", "保存记录已不存在"));
    }
    Ok(())
}

pub fn history(root: &Path, path: &str) -> Result<Value> {
    let conn = connect(root)?;
    let mut statement = conn.prepare(&format!("SELECT id,path,created_at,tags,backup_path,fingerprint_size,fingerprint_mtime,fingerprint_sha256,operation_state,tag_changes
        FROM history WHERE path_key=?1 ORDER BY {NEWEST} LIMIT 1000"))?;
    let rows = statement.query_map([path_key(path)], |row| {
        let tags: String = row.get(3)?;
        let backup: Option<String> = row.get(4)?;
        let hash: Option<String> = row.get(7)?;
        let state: String = row.get(8)?;
        let changes = if matches!(state.as_str(), "saved" | "undo_pending") {
            row.get::<_, Option<String>>(9)?.and_then(|s| serde_json::from_str::<Value>(&s).ok()).filter(Value::is_object)
        } else {
            None
        };
        Ok((json!({"id":row.get::<_,i64>(0)?,"path":row.get::<_,String>(1)?,
            "created_at":row.get::<_,String>(2)?,"tags":serde_json::from_str::<Value>(&tags).unwrap_or(json!({})),
            "can_undo":false,"operation_state":state,"tag_changes":changes}), backup, row.get::<_,Option<u64>>(5)?, row.get::<_,Option<i64>>(6)?, hash,state))
    })?;
    let mut result = Vec::new();
    for (index, row) in rows.enumerate() {
        let (mut value, backup, size, mtime, hash, state) = row?;
        let usable = backup
            .as_deref()
            .and_then(|name| safe_backup(root, Path::new(name)).ok());
        let status = if state == "imported" {
            "imported"
        } else if state == "acknowledged" {
            "acknowledged"
        } else if state != "saved" {
            "pending"
        } else if backup.is_none() {
            "no_backup"
        } else if usable.is_none() {
            "missing"
        } else if index > 0 {
            "older"
        } else if hash.is_none() || size.is_none() || mtime.is_none() {
            "incomplete"
        } else {
            let current = undo_record(root, path, value["id"].as_i64()).and_then(|record| {
                crate::files::verify_record(root, Path::new(path), &record).map(|_| ())
            });
            match current {
                Ok(()) => "verified",
                Err(e) if e.code == "backup_changed" => "backup_changed",
                Err(e) if e.code == "readonly" => "readonly",
                Err(e) if e.code == "file_changed" => "file_changed",
                _ => "unavailable",
            }
        };
        value["backup_status"] = json!(status);
        value["backup"] = json!(usable.as_deref().map(crate::files::display));
        value["has_backup"] = json!(usable.is_some());
        value["can_undo"] = json!(status == "verified");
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
    pub streams: Option<String>,
    pub identity: Option<String>,
}

pub fn safe_backup(root: &Path, path: &Path) -> Result<PathBuf> {
    let allowed = root.join("backups");
    let invalid = || Error::new("undo", "备份路径无效或备份文件不可用");
    let directory = path.parent().ok_or_else(invalid)?;
    // Earlier builds used an absolute path. Relocate only its direct child
    // name. Every restore or deletion separately verifies the recorded digest.
    if !(directory == Path::new("backups")
        || (path.is_absolute() && directory.file_name() == Some("backups".as_ref())))
    {
        return Err(invalid());
    }
    let folder = std::fs::canonicalize(&allowed)?;
    if folder.parent() != Some(std::fs::canonicalize(root)?.as_path())
        || folder.file_name() != Some("backups".as_ref())
    {
        return Err(invalid());
    }
    let backup = folder.join(path.file_name().ok_or_else(invalid)?);
    if !std::fs::symlink_metadata(&backup)?.is_file()
        || std::fs::canonicalize(&backup)?.parent() != Some(folder.as_path())
    {
        return Err(invalid());
    }
    Ok(backup)
}

pub fn undo_record(root: &Path, path: &str, expected_history: Option<i64>) -> Result<UndoRecord> {
    let conn = connect(root)?;
    // Never skip the newest operation merely because it has no backup or its
    // commit failed. That would undo through a newer, untracked edit.
    let record = conn.query_row(&format!("SELECT id,backup_path,fingerprint_size,fingerprint_mtime,fingerprint_sha256,backup_sha256,source_mtime,operation_state,source_streams,fingerprint_identity
        FROM history WHERE path_key=?1 AND operation_state!='imported' ORDER BY {NEWEST} LIMIT 1"), [path_key(path)], |row| {
        Ok((row.get::<_,i64>(0)?,row.get::<_,Option<String>>(1)?,row.get::<_,Option<u64>>(2)?,
            row.get::<_,Option<i64>>(3)?,row.get::<_,Option<String>>(4)?,row.get::<_,Option<String>>(5)?,
            row.get::<_,Option<i64>>(6)?,row.get::<_,String>(7)?,row.get::<_,Option<String>>(8)?,row.get::<_,Option<String>>(9)?))
    }).optional()?;
    let Some((
        id,
        backup,
        size,
        modified,
        hash,
        backup_hash,
        source_mtime,
        state,
        streams,
        identity,
    )) = record
    else {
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
        streams,
        identity,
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
    type UndoSource = (
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<i64>,
    );
    let (old_identity,source_mtime,streams,source_hash,position): UndoSource = tx.query_row(
        "SELECT h.source_identity,h.source_mtime,h.source_streams,h.source_sha256,i.id FROM history h
         LEFT JOIN batch_items i ON i.history_id=h.id WHERE h.id=?1 AND h.operation_state='undo_pending'
         AND h.path_key=?2 AND NOT EXISTS(SELECT 1 FROM history n WHERE n.path_key=h.path_key AND n.id>h.id AND n.operation_state!='imported')",
        params![id,normalized_key(path)],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    let current_identity = crate::files::file_identity(&guard)?;
    let current_streams = crate::files::stream_hashes(path)?;
    if source_hash
        .as_deref()
        .is_some_and(|hash| hash != restored_hash)
        || streams
            .as_ref()
            .is_some_and(|v| serde_json::to_string(&current_streams).as_ref().ok() != Some(v))
    {
        return Err(Error::new(
            "file_changed",
            "撤销后的内容或附加数据与原记录不一致",
        ));
    }
    if let (Some(old), Some(before), Some(time)) = (&old_identity, position, source_mtime) {
        crate::files::rebase_rename_chain(&tx, path, before, old, time, restored_hash, &guard)?;
    }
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
    if let Some((previous_id, Some(hash), state)) = previous
        && hash == restored_hash
        && state == "saved"
    {
        tx.execute(
                "UPDATE history SET fingerprint_size=?1,fingerprint_mtime=?2,fingerprint_identity=?4 WHERE id=?3
                 AND (fingerprint_identity IS NULL OR fingerprint_identity=?5)",
                params![
                    meta.len() as i64,
                    crate::files::modified_stamp(&meta),
                    previous_id,current_identity,old_identity
                ],
            )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn remove(root: &Path, id: i64) -> Result<()> {
    let mut conn = connect(root)?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM batch_operations WHERE id IN (SELECT operation_id FROM batch_items WHERE history_id=?1)
                AND NOT EXISTS(SELECT 1 FROM batch_items WHERE operation_id=batch_operations.id AND history_id IS NOT ?1)",[id])?;
    tx.execute("DELETE FROM batch_items WHERE history_id=?1", [id])?;
    tx.execute("DELETE FROM history WHERE id=?1", [id])?;
    tx.commit()?;
    Ok(())
}

pub fn prune(root: &Path, path: &str, count: usize) -> Result<()> {
    let mut conn = connect(root)?;
    let tx = conn.transaction()?;
    let old = {
        let mut statement = tx.prepare(&format!("SELECT id,backup_path,backup_sha256 FROM history WHERE path_key=?1 AND operation_state NOT IN ('pending','undo_pending','acknowledged') ORDER BY {NEWEST} LIMIT -1 OFFSET ?2"))?;
        statement
            .query_map(params![path_key(path), count.max(1) as i64], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    for (id, _, _) in &old {
        tx.execute("DELETE FROM history WHERE id=?1", [id])?;
    }
    tx.commit()?;
    for (_, backup, digest) in old {
        if let (Some(backup), Some(digest)) = (backup, digest)
            && let Ok(backup) = safe_backup(root, Path::new(&backup))
            && file_hash(&backup).as_ref().ok() == Some(&digest)
        {
            // Failed deletion leaves an orphan recovery copy, never a
            // history entry pointing to a prematurely deleted backup.
            std::fs::remove_file(backup)?;
        }
    }
    Ok(())
}
