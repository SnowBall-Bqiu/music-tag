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

/// Verify only the batch the user selected. This is a snapshot of current
/// conditions. Undo always repeats the checks with directory leases in place.
pub(crate) fn check_batch(
    root: &Path,
    operation_id: &str,
    cancelled: &AtomicBool,
) -> Result<Value> {
    let batch = store::batch_items(root, operation_id)?;
    let progress = crate::progress::Scope::new("batch_check", Some(batch.len()));
    let mut items = Vec::new();
    let (mut restored, mut verified, mut blocked) = (0, 0, 0);
    for row in &batch {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let _item = progress.item(&row.path);
        if row.restored {
            restored += 1;
            items.push(json!({"path":row.path,"status":"restored"}));
            continue;
        }
        let result = (|| -> Result<()> {
            if let Some(snapshot) = rename_snapshot(row)? {
                let moves = snapshot
                    .iter()
                    .map(|file| (file.target.clone(), file.source.clone()))
                    .collect::<Vec<_>>();
                for (from, to) in &moves {
                    ensure_no_pending_move(root, from)?;
                    ensure_no_pending_move(root, to)?;
                }
                let (journal, _guards) = super::prepare_rename_journal(&moves)?;
                super::verify_rename_undo(&journal.files, &snapshot)?;
            } else {
                let path = Path::new(&row.path);
                ensure_no_pending_move(root, path)?;
                let history = row
                    .history_id
                    .ok_or_else(|| Error::new("undo_unavailable", "缺少批次历史编号"))?;
                let record = store::undo_record(root, &row.path, Some(history))?;
                super::verify_record(root, path, &record)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                verified += 1;
                items
                    .push(json!({"path":row.path,"history_id":row.history_id,"status":"verified"}));
            }
            Err(e) => {
                blocked += 1;
                items.push(json!({"path":row.path,"history_id":row.history_id,"status":"blocked","code":e.code,"message":e.message}));
            }
        }
    }
    Ok(
        json!({"operation_id":operation_id,"verified":verified,"restored":restored,"blocked":blocked,
        "unvisited":batch.len()-items.len(),"items":items,"cancelled":cancelled.load(Ordering::Relaxed)}),
    )
}

pub(crate) fn batch_targets(root: &Path, id: &str) -> Result<Value> {
    let mut paths = Vec::new();
    for row in store::batch_items(root, id)?
        .into_iter()
        .filter(|row| !row.restored)
    {
        if let Some(moves) = rename_snapshot(&row)? {
            paths.extend(
                moves
                    .iter()
                    .flat_map(|m| [display(&m.source), display(&m.target)]),
            );
        } else {
            paths.push(row.path);
        }
    }
    Ok(json!(paths))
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
        "not_started":items[handled..].iter().map(|i|&i.path).collect::<Vec<_>>(),
        "remaining":items.len()-handled+failed.len()+uncertain.len(),
        "retryable":failed.len(),
        "unvisited":items.len()-handled,
        "cancelled":cancelled.load(Ordering::Relaxed),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{RenameItem, rename_apply};
    use std::fs;

    #[test]
    #[ignore = "Requires the built native TagLib bridge"]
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
            crate::files::safety_regression_tests::test_wav(track);
        }
        let items: Vec<_> = tracks
            .iter()
            .zip(&renamed)
            .map(|(from, to)| RenameItem::fixture(from, to))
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
