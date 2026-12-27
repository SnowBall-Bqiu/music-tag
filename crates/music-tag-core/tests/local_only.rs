//! Privacy choices belong to the installation, not to individual requests.
use music_tag_core::{Application, network_choice, save_network_choice};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.build/local-only-tests")
        .join(music_tag_core::unique_id())
}

fn request(app: &Application, command: &str, args: Value) -> Value {
    serde_json::from_str(&app.execute_json(&json!({"command":command,"args":args}).to_string()))
        .unwrap()
}

fn call(app: &Application, command: &str, args: Value) -> Value {
    let reply = request(app, command, args);
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["data"].clone()
}

fn blocked(app: &Application, command: &str, args: Value) {
    let reply = request(app, command, args);
    assert_eq!(reply["ok"], false, "{command}: {reply}");
    assert_eq!(reply["error"]["code"], "local_only", "{command}: {reply}");
    assert_eq!(
        reply["error"]["message"],
        "当前仅使用本地功能，请在“关于与隐私”中开启在线功能。"
    );
}

fn candidate() -> Value {
    json!({
        "provider":"itunes","id":"offline-fixture","title":"Local title","artists":["Artist"],
        "album":"Local album","cover_url":"https://example.invalid/cover.jpg"
    })
}

#[test]
fn first_run_is_read_only_and_stale_answers_cannot_replace_a_choice() {
    let root = directory();
    assert_eq!(network_choice(&root).unwrap(), "ask");
    assert!(!root.exists());
    assert!(save_network_choice(&root, "ask").is_err());
    assert!(!root.exists());
    fs::create_dir_all(&root).unwrap();
    let file = root.join("MusicTag.settings.json");
    let old = br#"{"theme":"dark","custom_future_setting":42}"#;
    fs::write(&file, old).unwrap();
    assert_eq!(network_choice(&root).unwrap(), "ask");
    assert_eq!(fs::read(&file).unwrap(), old);
    save_network_choice(&root, "local").unwrap();
    assert_eq!(network_choice(&root).unwrap(), "local");
    assert_eq!(
        save_network_choice(&root, "online").unwrap_err().code,
        "conflict"
    );
    let app = Application::new(Some(root.clone())).unwrap();
    let saved = call(&app, "settings_get", json!({}));
    assert_eq!(saved["network_choice"], "local");
    assert_eq!(saved["theme"], "dark");
    assert_eq!(saved["custom_future_setting"], 42);
    let before = fs::read(&file).unwrap();
    for invalid in [json!(false), json!(null), json!("LOCAL"), json!("yes")] {
        let reply = request(
            &app,
            "settings_save",
            json!({"settings":{"network_choice":invalid}}),
        );
        assert_eq!(reply["error"]["code"], "settings", "{reply}");
        assert_eq!(fs::read(&file).unwrap(), before);
    }
    for choice in ["online", "ask", "local"] {
        let result = call(
            &app,
            "settings_save",
            json!({"settings":{"network_choice":choice}}),
        );
        assert_eq!(result["network_choice"], choice);
        assert_eq!(network_choice(&root).unwrap(), choice);
        // An empty selection fails locally without contacting a provider.
        let rejected = request(&app, "search", json!({"query":"test","providers":[]}));
        let reason = if choice == "local" {
            "local_only"
        } else {
            "provider"
        };
        assert_eq!(rejected["error"]["code"], reason, "{rejected}");
    }
}

#[test]
fn headless_settings_input_persists_and_invalid_preferences_fail_closed() {
    let root = directory();
    fs::create_dir_all(&root).unwrap();
    let input = root.join("preferences.json");
    fs::write(&input, br#"{"settings":{"network_choice":"local"}}"#).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_music-tag-cli"))
        .args(["--mode", "headless", "--data-dir"])
        .arg(&root)
        .args(["settings", "set", "--input"])
        .arg(&input)
        .output()
        .unwrap();
    let reply: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(result.status.success(), "{reply}");
    assert_eq!(reply["data"]["network_choice"], "local");
    assert_eq!(network_choice(&root).unwrap(), "local");
    let app = Application::new(Some(root.clone())).unwrap();
    let file = root.join("MusicTag.settings.json");
    for broken in [r#"{"network_choice":"invalid"}"#, "{"] {
        fs::write(&file, broken).unwrap();
        assert_eq!(network_choice(&root).unwrap(), "local");
        let saved = call(&app, "settings_get", json!({}));
        assert_eq!(saved["network_choice"], "local");
        assert!(saved["_settings_warnings"].is_array());
        blocked(&app, "search", json!({"providers":[]}));
        assert_eq!(fs::read_to_string(&file).unwrap(), broken);
    }
}

#[test]
fn local_mode_blocks_every_direct_entry_and_ignores_request_overrides() {
    let root = directory();
    save_network_choice(&root, "local").unwrap();
    let app = Application::new(Some(root)).unwrap();
    for command in [
        "search",
        "cover_search",
        "cover_download",
        "fetch_details",
        "resolve_track_reference",
        "check_update",
        "batch_match",
    ] {
        blocked(
            &app,
            command,
            json!({"network_choice":"online","settings":{"network_choice":"online"}}),
        );
    }
    assert!(call(&app, "info", json!({}))["providers"].is_array());
    assert!(call(&app, "text_encodings", json!({}))["encodings"].is_array());
    let source = directory();
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("MusicTag.config"),
        br#"<configuration><userSettings><MusicTag>
        <setting name="network_choice"><value>online</value></setting>
        <setting name="CheckForUpdatesOnStartup"><value>True</value></setting>
        <setting name="ID3v2Version"><value>4</value></setting>
        </MusicTag></userSettings></configuration>"#,
    )
    .unwrap();
    call(&app, "migration_import", json!({"directory":source}));
    let settings = call(&app, "settings_get", json!({}));
    assert_eq!(settings["id3v2_version"], 4);
    assert_eq!(settings["network_choice"], "local");
    blocked(&app, "check_update", json!({}));
}

#[test]
fn composition_only_blocks_steps_that_would_use_the_network() {
    let root = directory();
    save_network_choice(&root, "local").unwrap();
    let app = Application::new(Some(root)).unwrap();
    let song = candidate();
    let local = call(
        &app,
        "online_preview",
        json!({"candidate":song,"field_options":{"TITLE":{"enabled":true}}}),
    );
    assert_eq!(local["updates"]["TITLE"], json!(["Local title"]));
    let local = call(
        &app,
        "source_merge_preview",
        json!({"selected":[song],"include_cover":false,"include_lyrics":false}),
    );
    assert_eq!(local["updates"]["ALBUM"], json!(["Local album"]));
    blocked(
        &app,
        "source_merge_preview",
        json!({"query":"sample","providers":["lastfm"]}),
    );
    blocked(
        &app,
        "source_merge_preview",
        json!({"selected":[song],"expand_selected":true,"providers":["itunes","lastfm"]}),
    );
    blocked(
        &app,
        "online_preview",
        json!({"candidate":song,"field_options":{"COVER":{"enabled":true}}}),
    );
    let mut sparse = candidate();
    sparse["provider"] = json!("netease");
    sparse["cover_url"] = Value::Null;
    for key in ["DISCNUMBER", "LYRICS", "COVER"] {
        blocked(
            &app,
            "online_preview",
            json!({"candidate":sparse,"field_options":{(key):{"enabled":true}}}),
        );
    }
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn local_references_and_writes_still_work_and_mixed_batches_keep_receipts() {
    let root = directory();
    save_network_choice(&root, "local").unwrap();
    let app = Application::new(Some(root.clone())).unwrap();
    let first = root.join("one.wav");
    let second = root.join("two.wav");
    let mut wav = b"RIFF".to_vec();
    wav.extend(3236_u32.to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8000_u32.to_le_bytes());
    wav.extend(16000_u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(3200_u32.to_le_bytes());
    wav.extend([0_u8; 3200]);
    fs::write(&first, &wav).unwrap();
    fs::write(&second, &wav).unwrap();
    call(
        &app,
        "write_track_reference",
        json!({"path":first,"provider":"itunes","id":"123"}),
    );
    let read = call(&app, "track_reference", json!({"path":first}));
    assert_eq!(read["reference"], json!({"provider":"itunes","id":"123"}));
    blocked(&app, "resolve_track_reference", json!({"path":first}));
    let remote = json!({"path":second,"candidate":candidate()});
    blocked(&app, "batch_apply", json!({"matches":[remote]}));
    assert_eq!(fs::read(&second).unwrap(), wav);
    let mut local = candidate();
    local["cover_url"] = Value::Null;
    let result = call(
        &app,
        "batch_apply",
        json!({"matches":[{"path":first,"candidate":local},remote],
               "field_options":{"TITLE":{"overwrite":true},"COVER":{"enabled":true}}}),
    );
    assert_eq!(result["succeeded"].as_array().unwrap().len(), 1, "{result}");
    assert_eq!(result["failed"][0]["code"], "local_only", "{result}");
    let read = call(&app, "read", json!({"path":first}));
    assert_eq!(read["tags"]["TITLE"], json!(["Local title"]));
    assert_eq!(fs::read(&second).unwrap(), wav);
}
