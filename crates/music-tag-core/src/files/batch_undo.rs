use super::{
    MoveCopy, RenameHistory, display, ensure_no_pending_move, rename_transaction_with_history,
    undo_expected,
};
use crate::{
    error::{Error, Result},
    store::{self, BatchItem},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

fn rename_snapshot(item: &BatchItem) -> Result<Option<Vec<MoveCopy>>> {
    let Some(snapshot) = &item.rename_snapshot else {
        return Ok(None);
    };
    let copies: Vec<MoveCopy> = serde_json::from_str(snapshot)?;
    if copies.is_empty() {
        return Err(Error::new("invalid_operation", "改名记录缺少原始文件路径"));
    }
    Ok(Some(copies))
}

fn undo_rename(root: &Path, item: &BatchItem, snapshots: &[MoveCopy]) -> Result<Value> {
    let moves: Vec<(PathBuf, PathBuf)> = snapshots
        .iter()
        .map(|file| (file.target.clone(), file.source.clone()))
        .collect();
    for (from, to) in &moves {
        ensure_no_pending_move(root, from)?;
        ensure_no_pending_move(root, to)?;
    }
    let warnings = rename_transaction_with_history(
        root,
        &moves,
        RenameHistory::Undo {
            item_id: item.id,
            snapshots,
        },
    )?;
    let (from, to) = &moves[0];
    Ok(json!({
        "path":display(to),
        "from":display(from),
        "warnings":warnings,
        "sidecars":moves.iter().skip(1).map(|(from,to)| {
            json!({"from":display(from),"path":display(to)})
        }).collect::<Vec<_>>(),
    }))
}

fn undo_item(root: &Path, item: &BatchItem) -> Result<Value> {
    let snapshot = rename_snapshot(item)?;
    let paths = match &snapshot {
        Some(files) => files
            .iter()
            .flat_map(|file| [display(&file.source), display(&file.target)])
            .collect::<Vec<_>>(),
        None => vec![item.path.clone()],
    };
    // The root lease keeps our history stable. Acquire every directory
    // needed by this one entry before rechecking files and restoring it.
    let _directories = crate::writer::reserve_directories(&json!({"paths":paths}))?;
    if let Some(snapshot) = snapshot {
        return undo_rename(root, item, &snapshot);
    }
    let Some(history_id) = item.history_id else {
        return Err(Error::new("invalid_operation", "标签条目缺少保存记录编号"));
    };
    undo_expected(root, Path::new(&item.path), Some(history_id))
}

pub(crate) fn undo_batch(root: &Path, operation_id: &str, cancelled: &AtomicBool) -> Result<Value> {
    let _writer = crate::writer::mutation_lease(root)?;
    let items = store::batch_items(root, operation_id)?;

    let progress = crate::progress::Scope::new("batch_undo", Some(items.len()));
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut uncertain = Vec::new();
    let mut skipped = Vec::new();
    let mut handled = 0;
    // Records are newest first. This reverses dependent entries in a rename
    // chain and prevents undoing through a newer tag edit.
    for item in &items {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&item.path);
        handled += 1;
        if item.restored {
            skipped.push(json!({"path":item.path,"code":"already_restored"}));
            continue;
        }
        match undo_item(root, item) {
            Ok(value) if value["history_restored"] == false => {
                uncertain.push(json!({
                    "path":value["path"],
                    "code":"undo_history_unconfirmed",
                    "warnings":value["warnings"],
                    "message":"文件已还原，但历史记录仍待确认",
                }));
            }
            Ok(value) => succeeded.push(value),
            Err(error) => {
                let row = json!({"path":item.path,"code":error.code,"message":error.message});
                if matches!(error.code.as_str(), "rename_partial" | "replace_partial") {
                    uncertain.push(row);
                } else {
                    failed.push(row);
                }
            }
        }
    }
    Ok(json!({
        "operation_id":operation_id,
        "succeeded":succeeded,
        "failed":failed,
        "uncertain":uncertain,
        "skipped":skipped,
        "remaining":items.len()-handled,
        "cancelled":cancelled.load(Ordering::Relaxed),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{RenameItem, rename_apply};
    use std::fs;

    #[test]
    fn batch_rename_undo_continues_when_another_data_dir_owns_one_album() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.build/batch-undo-lock-tests")
            .join(crate::unique_id());
        let root = fixture.join("state");
        let other = fixture.join("other-state");
        let albums = ["safe", "busy"].map(|name| fixture.join(name));
        for folder in [
            root.join("cache"),
            other.join("cache"),
            albums[0].clone(),
            albums[1].clone(),
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        let tracks = albums.each_ref().map(|album| album.join("original.wav"));
        let renamed = albums.each_ref().map(|album| album.join("renamed.wav"));
        for track in &tracks {
            fs::write(track, b"fixture audio").unwrap();
        }
        let items: Vec<_> = tracks
            .iter()
            .zip(&renamed)
            .map(|(from, to)| RenameItem {
                from: display(from),
                to: display(to),
            })
            .collect();
        let cancelled = AtomicBool::new(false);
        let applied = rename_apply(&root, &items, &cancelled).unwrap();
        assert_eq!(
            applied["succeeded"].as_array().unwrap().len(),
            2,
            "{applied}"
        );
        let id = applied["operation_id"].as_str().unwrap();

        let other_lease =
            crate::writer::acquire(&other, &json!({"paths":[display(&renamed[1])]})).unwrap();
        let partial = undo_batch(&root, id, &cancelled).unwrap();
        assert_eq!(
            partial["succeeded"].as_array().unwrap().len(),
            1,
            "{partial}"
        );
        assert_eq!(partial["failed"][0]["code"], "busy", "{partial}");
        assert!(tracks[0].is_file());
        assert!(renamed[1].is_file());
        drop(other_lease);

        let retried = undo_batch(&root, id, &cancelled).unwrap();
        assert_eq!(
            retried["succeeded"].as_array().unwrap().len(),
            1,
            "{retried}"
        );
        assert_eq!(retried["skipped"].as_array().unwrap().len(), 1, "{retried}");
        assert!(tracks[1].is_file());
        assert!(!renamed[1].exists());
    }
}
