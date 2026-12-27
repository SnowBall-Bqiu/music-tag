use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::{path::Path, sync::OnceLock};

#[derive(serde::Deserialize)]
pub(crate) struct Column {
    pub key: String,
    pub tag: Option<String>,
    pub join: Option<String>,
}
pub(crate) fn columns() -> &'static [Column] {
    static COLUMNS: OnceLock<Vec<Column>> = OnceLock::new();
    COLUMNS.get_or_init(|| {
        serde_json::from_str(include_str!("columns.json")).expect("invalid column manifest")
    })
}
pub(crate) fn filter_field(key: &str) -> bool {
    matches!(key, "any" | "name" | "path")
        || columns().iter().any(|c| c.key == key && c.tag.is_some())
}
fn matches(row: &Value, criterion: &str, query: &str, artist_connector: &str) -> bool {
    let contains = |text: &str| text.to_lowercase().contains(query);
    let name = row["name"].as_str().unwrap_or_default();
    if matches!(criterion, "any" | "name") && contains(name)
        || matches!(criterion, "any" | "path") && row["path"].as_str().is_some_and(contains)
    {
        return true;
    }
    columns()
        .iter()
        .filter(|c| criterion == "any" || criterion == c.key)
        .any(|c| {
            let Some(tag) = &c.tag else { return false };
            let text = row["tags"][tag]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            if c.key == "title" && text.iter().all(|s| s.is_empty()) {
                return contains(name);
            }
            text.iter().any(|t| contains(t))
                || text.len() > 1
                    && (contains(&text.join("; "))
                        || c.join.as_deref() == Some("artist")
                            && artist_connector != "; "
                            && contains(&text.join(artist_connector)))
        })
}

pub(crate) fn filter_and_totals(
    mut result: Value,
    args: &Value,
    settings: &Value,
    use_preferences: bool,
) -> Result<Value> {
    let criterion = args["file_field"].as_str().unwrap_or("any");
    if !filter_field(criterion) {
        return Err(Error::new(
            "argument",
            format!("未知文件筛选字段：{criterion}"),
        ));
    }
    let preferences = if use_preferences {
        settings
    } else {
        &Value::Null
    };
    let extensions = args["restrict_extensions"]
        .as_str()
        .or_else(|| preferences["restrict_extensions"].as_str())
        .unwrap_or("");
    let allowed = extensions
        .split([';', ',', ' '])
        .map(|s| s.trim().trim_start_matches('.'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let minimum = args["minimum_duration_seconds"]
        .as_u64()
        .or_else(|| preferences["minimum_duration_seconds"].as_u64())
        .unwrap_or(0)
        .saturating_mul(1000);
    let connector = settings["artist_connector"].as_str().unwrap_or("; ");
    let Some(rows) = result["files"].as_array_mut() else {
        return Ok(result);
    };
    let scanned = rows.len();
    if !allowed.is_empty() {
        rows.retain(|row| {
            row["path"]
                .as_str()
                .and_then(|p| Path::new(p).extension()?.to_str())
                .is_some_and(|ext| allowed.iter().any(|s| s.eq_ignore_ascii_case(ext)))
        });
    }
    let filtered_extension = scanned - rows.len();
    if minimum > 0 {
        rows.retain(|row| row["duration_ms"].as_u64().unwrap_or(0) >= minimum);
    }
    let filtered_duration = scanned - rows.len() - filtered_extension;
    let before_query = rows.len();
    if let Some(text) = args["query"]
        .as_str()
        .map(str::trim)
        .filter(|q| !q.is_empty())
    {
        let query = text.to_lowercase();
        rows.retain(|row| matches(row, criterion, &query, connector));
    }
    let sum = |key: &str| {
        rows.iter()
            .filter_map(|row| row[key].as_u64())
            .fold(0u64, u64::saturating_add)
    };
    let count = rows.len();
    result["totals"] = json!({"count":count,"scanned":scanned,"duration_ms":sum("duration_ms"),"file_size_bytes":sum("file_size_bytes")});
    result["filtered_extension"] = json!(filtered_extension);
    result["filtered_duration"] = json!(filtered_duration);
    result["filtered_query"] = json!(before_query - count);
    result["use_preferences"] = json!(use_preferences);
    Ok(result)
}
