//! Recovery changes SQLite state only. Never substitute the current file
//! for a backup, overwrite user data or infer consent from a refresh.
use super::*;
use crate::files;

pub(crate) fn pending_writes(root: &Path, detailed: bool) -> Result<Vec<Value>> {
    let conn = connect(root)?;
    let mut query=conn.prepare("SELECT id,path,operation_state,backup_path,source_sha256,expected_sha256,
        fingerprint_sha256,backup_sha256 FROM history WHERE operation_state IN ('pending','undo_pending') ORDER BY id DESC")?;
    let rows = query.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let path: String = row.get(1)?;
        let phase: String = row.get(2)?;
        let backup: Option<String> = row.get(3)?;
        let original: Option<String> = row.get(4)?;
        let written: Option<String> = row.get(5)?;
        let saved: Option<String> = row.get(6)?;
        let backup_digest: Option<String> = row.get(7)?;
        Ok((
            id,
            path,
            phase,
            backup,
            original.or(backup_digest),
            written.or(saved),
        ))
    })?;
    let mut result = vec![];
    for row in rows {
        let (id, path, phase, backup, before, after) = row?;
        let backup = backup
            .as_deref()
            .and_then(|name| safe_backup(root, Path::new(name)).ok());
        let mut entry = json!({"kind":"write","history_id":id,"path":path,"phase":phase,
            "backup":backup.as_deref().map(files::display)});
        if detailed {
            match files::preview_version(Path::new(&path)) {
                Ok(version) => {
                    let digest = version.rsplit('-').next();
                    entry["observed"] = json!(if digest == before.as_deref() {
                        "original"
                    } else if digest == after.as_deref() {
                        "written"
                    } else {
                        "changed"
                    });
                    entry["source_version"] = json!(version);
                }
                Err(e) => entry["error"] = json!(e.message),
            }
        }
        result.push(entry);
    }
    Ok(result)
}

pub(crate) fn confirm_write(root: &Path, args: &Value) -> Result<Value> {
    let path = files::normalized(Path::new(crate::string(args, "path")?))?;
    let id = args["history_id"]
        .as_i64()
        .filter(|v| *v > 0)
        .ok_or_else(|| Error::new("argument", "缺少待确认记录编号"))?;
    let observed = crate::string(args, "source_version")?;
    let guard = files::read_guard(&path)?;
    let current = files::preview_version(&path)?;
    if observed != current {
        return Err(Error::new(
            "stale_preview",
            "核对后文件再次变化，请重新读取待确认记录",
        ));
    }
    let conn = connect(root)?;
    let (phase,before,after,streams):(String,Option<String>,Option<String>,Option<String>)=conn.query_row(
        "SELECT operation_state,COALESCE(source_sha256,backup_sha256),COALESCE(expected_sha256,fingerprint_sha256),source_streams
         FROM history WHERE id=?1 AND path_key=?2 AND operation_state IN ('pending','undo_pending')",
        params![id,normalized_key(&path)],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?
        .ok_or_else(||Error::new("history_conflict","待确认记录已变化或路径不符"))?;
    let hash = file_hash(&path)?;
    let current_streams = serde_json::to_string(&files::stream_hashes(&path)?)?;
    let match_streams = streams.as_ref().is_none_or(|v| v == &current_streams);
    files::read_summary(&path)?;
    if files::preview_version(&path)? != current {
        return Err(Error::new("file_changed", "文件在核对期间发生变化"));
    }
    let status = match phase.as_str() {
        "pending" if after.as_ref() == Some(&hash) && match_streams => {
            set_fingerprint(root, id, &path, &hash)?;
            "saved"
        }
        "pending" if before.as_ref() == Some(&hash) && match_streams => {
            remove(root, id)?;
            "not_written"
        }
        "undo_pending" if before.as_ref() == Some(&hash) && match_streams => {
            finish_undo(root, id, &path, &hash)?;
            "restored"
        }
        "undo_pending" if after.as_ref() == Some(&hash) && match_streams => {
            abort_undo(root, id)?;
            "not_restored"
        }
        _ if args["keep_current"] == true => {
            // Preserve the backup and block traversing older undo records.
            conn.execute("UPDATE history SET operation_state='acknowledged' WHERE id=?1 AND operation_state=?2",params![id,phase])?;
            "acknowledged"
        }
        _ => {
            return Err(Error::new(
                "file_changed",
                "文件与原件和预计写入内容均不一致，已保留所有副本。请人工核对后再决定是否保留当前文件",
            ));
        }
    };
    drop(guard);
    Ok(json!({"path":files::display(&path),"history_id":id,"status":status,"file_modified":false}))
}

/// Only terminal batches with no recoverable or unresolved entries are eligible.
/// Re-check in the deleting transaction even when the user previewed earlier.
pub(crate) fn cleanup_batches(root: &Path, args: &Value) -> Result<Value> {
    let keep = args
        .get("keep")
        .map(|v| {
            v.as_i64()
                .filter(|n| *n >= 0)
                .ok_or_else(|| Error::new("argument", "保留数量必须为非负整数"))
        })
        .transpose()?
        .unwrap_or(1000);
    let apply = args["apply"] == true;
    let mut conn = connect(root)?;
    let tx = conn.transaction()?;
    let eligible = {
        let mut stmt=tx.prepare(
            "SELECT o.id FROM batch_operations o WHERE NOT EXISTS (
                SELECT 1 FROM batch_items i LEFT JOIN history h ON h.id=i.history_id
                WHERE i.operation_id=o.id AND (h.operation_state IN ('pending','undo_pending','acknowledged')
                    OR (i.restored=0 AND (i.rename_snapshot IS NOT NULL OR h.backup_path IS NOT NULL))))
             ORDER BY o.rowid DESC LIMIT -1 OFFSET ?1")?;
        stmt.query_map([keep], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    if apply {
        for id in &eligible {
            tx.execute("DELETE FROM batch_operations WHERE id=?1", [id])?;
        }
        tx.commit()?;
    }
    Ok(
        json!({"keep":keep,"eligible":eligible.len(),"operation_ids":eligible,"removed":if apply{eligible.len()}else{0},"applied":apply}),
    )
}
