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
    let mut success = ["succeeded", "files", "matches", "results", "items"]
        .iter()
        .map(|k| array(data, k).len())
        .sum::<usize>();
    let mut failures = array(data, "failed").len() + array(data, "errors").len();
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

fn item_path(row: &Value) -> Option<&str> {
    row.as_str()
        .or_else(|| row["from"].as_str())
        .or_else(|| row["path"].as_str())
}

fn path_key(path: &str) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}

fn summarize(data: &mut Value, args: &Value) {
    if !data["succeeded"].is_array() {
        return;
    }
    let done = ["succeeded", "failed", "uncertain"]
        .iter()
        .flat_map(|k| array(data, k))
        .filter_map(item_path)
        .map(path_key)
        .collect::<std::collections::HashSet<_>>();
    let pending: Vec<_> = ["paths", "items", "matches"]
        .iter()
        .flat_map(|k| array(args, k))
        .filter_map(item_path)
        .filter(|path| !done.contains(&path_key(path)))
        .collect();
    let partial = array(data, "succeeded")
        .iter()
        .filter(|row| row["partial"] == true)
        .count();
    data["summary"] = json!({
        "succeeded":array(data,"succeeded").len()-partial,
        "partial":partial, "failed":array(data,"failed").len(),
        "uncertain":array(data,"uncertain").len(), "unreported":pending.len()
    });
    if !pending.is_empty() {
        data["unreported"] = json!(pending);
    }
}

pub(super) fn print(opt: &Options, command: &str, args: &Value, result: Result<Value>) -> i32 {
    let mut response = result.unwrap_or_else(|e| json!({"ok":false,"error":e}));
    let (status, exit) = classify(&response);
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
        assert_eq!(data["data"]["unreported"], json!(["c"]));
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
