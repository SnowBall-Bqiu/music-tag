use super::{Options, Result};
use serde_json::{Value, json};

fn redact(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|k, _| !k.to_ascii_lowercase().ends_with("api_key"));
            fields.values_mut().for_each(redact);
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}
fn array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn classify(response: &Value) -> (&'static str, i32) {
    let data = &response["data"];
    let code = response["error"]["code"].as_str().unwrap_or_default();
    let exports = || {
        array(data, "succeeded")
            .iter()
            .flat_map(|v| array(v, "exports"))
    };
    if !array(data, "uncertain").is_empty()
        || exports().any(|item| item["status"] == "uncertain")
        || matches!(
            code,
            "outcome_unknown" | "replace_partial" | "rename_partial" | "uncertain"
        )
    {
        return ("uncertain", 5);
    }
    if data["cancelled"] == true || matches!(code, "cancelled" | "task_stopped") {
        return ("cancelled", 130);
    }
    if response["ok"] != true {
        return match code {
            "usage" | "json" | "argument" | "arguments" | "invalid_argument"
            | "unknown_command" => ("invalid", 2),
            "conflict"
            | "busy"
            | "platform"
            | "ambiguous_instance"
            | "desktop_unavailable"
            | "desktop_required"
            | "task_closed"
            | "task_unknown"
            | "stale_preview"
            | "protocol" => ("unavailable", 4),
            _ => ("failed", 1),
        };
    }
    match data["migration_status"].as_str() {
        Some("no_source" | "failed") => return ("failed", 1),
        Some("partial") => return ("partial", 3),
        _ => {}
    }
    let mut success = ["succeeded", "files", "matches", "results", "items"]
        .iter()
        .map(|k| array(data, k).len())
        .sum::<usize>();
    let mut failures = array(data, "failed").len() + array(data, "errors").len();
    if data["preview_id"].is_string()
        && let Some(rows) = data["items"].as_array()
    {
        let invalid = rows.iter().filter(|row| row["error"].is_string()).count();
        failures += invalid;
        success -= invalid;
    }
    if let Some(rows) = data.as_array() {
        for row in rows {
            if row["error"].is_string() {
                failures += 1;
            } else {
                success += 1;
            }
        }
    }
    if failures > 0 && success == 0 {
        return ("failed", 1);
    }
    if failures > 0
        || array(data, "succeeded")
            .iter()
            .any(|v| v["partial"] == true)
        || exports().any(|e| e["status"] == "failed")
    {
        return ("partial", 3);
    }
    ("success", 0)
}

use music_tag_core::summarize;

fn desktop_pictures(data: &mut Value, compact: bool) {
    if data["mime_type"].is_string()
        && data["picture_type"].is_number()
        && data["data"].is_string() != compact
        && let Ok(picture) = serde_json::from_value::<music_tag_taglib::Picture>(data.clone())
        && let Ok(converted) =
            music_tag_taglib::with_compact_pictures(compact, || serde_json::to_value(picture))
    {
        data["data"] = converted["data"].clone();
        return;
    }
    match data {
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|v| desktop_pictures(v, compact)),
        Value::Array(items) => items
            .iter_mut()
            .filter(|v| v.is_object() || v.is_array())
            .for_each(|v| desktop_pictures(v, compact)),
        _ => (),
    }
}

pub(super) fn print(opt: &Options, command: &str, args: &Value, result: Result<Value>) -> i32 {
    let mut response = result.unwrap_or_else(|e| json!({"ok":false,"error":e}));
    let (status, exit) = classify(&response);
    if opt.mode == "desktop" && response["data"].is_object() {
        desktop_pictures(&mut response["data"], opt.compact_pictures);
    }
    if matches!(
        command,
        "settings_get" | "settings_save" | "migration_import"
    ) {
        redact(&mut response);
    }
    let targets = response
        .as_object_mut()
        .and_then(|fields| fields.remove("targets"));
    if response["data"].is_object() {
        if let Some(Value::Array(paths)) = targets {
            summarize(&mut response["data"], &json!({"paths":paths}));
        } else {
            summarize(&mut response["data"], args);
        }
    }
    response["version"] = json!(1);
    response["mode"] = json!(opt.mode);
    response["command"] = json!(command);
    response["status"] = json!(status);
    response["ok"] = json!(exit == 0);
    response["request_id"] = json!(opt.request);
    if let Some(instance) = &opt.instance {
        response["instance"] = json!(instance);
    }
    if response["task_id"].is_null() {
        response["task_id"] = json!(
            opt.task
                .as_deref()
                .or_else(|| response["data"]["task_id"].as_str())
        );
    }
    println!("{response}");
    exit
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_partial_exports_and_uncertain_cancellation() {
        let mut data = json!({"ok":true,"data":{"succeeded":[{"path":"A","partial":true}],"failed":[],"uncertain":[]}});
        assert_eq!(classify(&data), ("partial", 3));
        data["data"]["cancelled"] = json!(true);
        assert_eq!(classify(&data), ("cancelled", 130));
        data["data"]["uncertain"] = json!([{"path":"B"}]);
        assert_eq!(classify(&data), ("uncertain", 5));
        summarize(&mut data["data"], &json!({"paths":["A","B","c"]}));
        assert_eq!(data["data"]["not_started"], json!(["c"]));
        assert_eq!(data["data"]["summary"]["not_started"], 1);
    }

    #[test]
    fn summary_uses_platform_filename_case() {
        let mut data = json!({"succeeded":[{"path":"A.flac"}]});
        summarize(&mut data, &json!({"paths":["A.flac", "a.flac"]}));
        if cfg!(windows) {
            assert_eq!(data["summary"]["unreported"], 0);
        } else {
            assert_eq!(data["unreported"], json!(["a.flac"]));
        }
    }
}
