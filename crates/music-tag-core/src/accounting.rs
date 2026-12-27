//! Also used at the CLI boundary for results returned by a desktop instance.
use serde_json::{Value, json};
use std::collections::HashMap;

fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}
fn item_path(row: &Value) -> Option<&str> {
    row.as_str()
        .or_else(|| row["from"].as_str())
        .or_else(|| row["path"].as_str())
}

pub fn summarize(data: &mut Value, args: &Value) {
    if !data["succeeded"].is_array() {
        return;
    }
    let succeeded = array(data, "succeeded");
    let mut written = 0;
    let mut unchanged = 0;
    let mut duplicate = 0;
    let mut partial = 0;
    for row in succeeded {
        match row["status"].as_str() {
            Some("duplicate") => duplicate += 1,
            Some("unchanged") => unchanged += 1,
            Some("partial") => partial += 1,
            _ if row["partial"] == true => partial += 1,
            _ => written += 1,
        }
    }
    let mut done = HashMap::new();
    let key = |p: &str| {
        if cfg!(windows) {
            p.replace('/', "\\").to_lowercase()
        } else {
            p.to_owned()
        }
    };
    for row in ["succeeded", "failed", "uncertain", "interrupted", "skipped"]
        .iter()
        .flat_map(|k| array(data, k))
    {
        if let Some(path) = item_path(row) {
            *done.entry(key(path)).or_insert(0usize) += 1;
        }
    }
    let mut pending = Vec::new();
    // Use a multiset so that stopping between two identical arguments still
    // accounts for the second argument. Only one of these lists is primary.
    if let Some(rows) = ["items", "matches", "paths"]
        .iter()
        .map(|k| array(args, k))
        .find(|r| !r.is_empty())
    {
        for path in rows.iter().filter_map(item_path) {
            match done.get_mut(&key(path)) {
                Some(n) if *n > 0 => *n -= 1,
                Some(_) if data["cancelled"] != true => duplicate += 1,
                _ => pending.push(path),
            }
        }
        if data["cancelled"] == true {
            data["not_started"] = json!(pending);
            pending.clear();
        } else if !pending.is_empty() {
            data["unreported"] = json!(pending);
        }
    }
    let failed = array(data, "failed").len();
    let repeats = array(data, "skipped")
        .iter()
        .filter(|v| v["status"] == "duplicate")
        .count();
    duplicate += repeats;
    let skipped = array(data, "skipped").len() - repeats;
    let uncertain = array(data, "uncertain").len();
    let interrupted = array(data, "interrupted").len();
    let not_started = array(data, "not_started").len();
    let unreported = array(data, "unreported").len();
    let total = written
        + unchanged
        + duplicate
        + partial
        + failed
        + skipped
        + uncertain
        + interrupted
        + not_started
        + unreported;
    data["summary"] = json!({
        "total":total,"succeeded":written,"written":written,"unchanged":unchanged,"duplicate":duplicate,
        "partial":partial,"failed":failed,"skipped":skipped,"uncertain":uncertain,
        "interrupted":interrupted,"not_started":not_started,"unreported":unreported
    });
}
