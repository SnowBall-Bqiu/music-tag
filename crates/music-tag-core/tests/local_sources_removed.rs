//! The retired local-library manager must not survive through old settings or
//! migration. Every file used here is a generated fixture under .build.
use music_tag_core::Application;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn directory() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.build/removed-source-tests")
        .join(music_tag_core::unique_id());
    fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

fn call(app: &Application, command: &str, args: Value) -> Value {
    let response: Value = serde_json::from_str(
        &app.execute_json(&json!({"command": command, "args": args}).to_string()),
    )
    .unwrap();
    assert_eq!(response["ok"], true, "{response}");
    response["data"].clone()
}

fn no_local_sources(settings: &Value) {
    assert!(settings.get("workspaces").is_none());
    assert!(settings.get("excluded_paths").is_none());
    assert!(settings.get("Workspaces").is_none());
    assert!(settings["legacy_settings"].get("workspaces").is_none());
    assert!(
        settings["legacy_settings"]
            .get("MACHINE/Excluded_Paths")
            .is_none()
    );
}

#[test]
fn reading_old_settings_ignores_library_state_without_rewriting_the_file() {
    let root = directory();
    let target = root.join("MusicTag.settings.json");
    let original = serde_json::to_vec_pretty(&json!({
        "workspaces": [{"path":root.join("removed-library"),"files":["old.flac"]}],
        "excluded_paths": ["excluded.flac"], "Workspaces": "ignored alias",
        "recursive":false,"theme":"dark","custom_future_setting":42,
        "legacy_settings":{"workspaces":"old paths","MACHINE/Excluded_Paths":"old exclusions","Language":"中文"},
        "legacy_migrations":{"fixture":{"settings_imported":true,"workspaces_imported":true}}
    })).unwrap();
    fs::write(&target, &original).unwrap();
    let app = Application::new(Some(root.clone())).unwrap();
    let settings = call(&app, "settings_get", json!({}));
    no_local_sources(&settings);
    assert_eq!(settings["recursive"], false);
    assert_eq!(settings["theme"], "dark");
    assert_eq!(settings["custom_future_setting"], 42);
    assert_eq!(settings["legacy_settings"]["Language"], "中文");
    assert_eq!(
        settings["legacy_migrations"]["fixture"]["settings_imported"],
        true
    );
    assert!(
        settings["legacy_migrations"]["fixture"]
            .get("workspaces_imported")
            .is_none()
    );
    assert_eq!(fs::read(target).unwrap(), original);
}

#[test]
fn ordinary_settings_save_cannot_restore_retired_library_keys() {
    let root = directory();
    fs::write(
        root.join("MusicTag.settings.json"),
        br#"{"workspaces":["old"],"excluded_paths":["hidden"],"custom_future_setting":42}"#,
    )
    .unwrap();
    let app = Application::new(Some(root.clone())).unwrap();
    let saved = call(
        &app,
        "settings_save",
        json!({"settings":{
            "theme":"dark","recursive":false,"workspaces":"ignored even when malformed",
            "excluded_paths":123,"Workspaces":["also ignored"],
            "legacy_settings":{"workspaces":"discard","MACHINE/Excluded_Paths":"discard","Language":"en-US"}
        }}),
    );
    no_local_sources(&saved);
    assert_eq!(saved["theme"], "dark");
    assert_eq!(saved["recursive"], false);
    assert_eq!(saved["custom_future_setting"], 42);
    let persisted: Value =
        serde_json::from_slice(&fs::read(root.join("MusicTag.settings.json")).unwrap()).unwrap();
    no_local_sources(&persisted);
    assert_eq!(call(&app, "settings_get", json!({})), persisted);
}

#[test]
fn migration_ignores_dat_and_library_settings_but_keeps_other_settings_and_history() {
    let root = directory();
    let source = directory();
    let config = br#"<configuration><userSettings><MusicTag>
      <setting name="ID3v2Version"><value>4</value></setting>
      <setting name="Language"><value>en-US</value></setting>
      <setting name="workspaces"><value>["removed-library"]</value></setting>
      <setting name="MACHINE/Excluded_Paths"><value>["removed-exclusion"]</value></setting>
      <setting name="CombTagsInfo_SourceItemList"><value>[{"Src":7,"Seq":0,"Enabled":true}]</value></setting>
    </MusicTag></userSettings></configuration>"#;
    fs::write(source.join("MusicTag.config"), config).unwrap();
    let dat = b"Deliberately malformed NRBF; must never be parsed";
    fs::write(source.join("MusicTag.dat"), dat).unwrap();
    let database = source.join("MusicTag.db");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection.execute_batch("CREATE TABLE tagshistory(serial INTEGER,filepath TEXT,createtime TEXT,title TEXT,artist TEXT);
        INSERT INTO tagshistory VALUES(1,'C:/fixture/song.flac','2024-03-04 05:06:07','Legacy title','Legacy artist');").unwrap();
    drop(connection);
    let original_database = fs::read(&database).unwrap();
    let app = Application::new(Some(root.clone())).unwrap();
    call(
        &app,
        "settings_save",
        json!({"settings":{"recursive":false}}),
    );
    let imported = call(&app, "migration_import", json!({"directory":source}));
    assert_eq!(imported["history_imported"], 1, "{imported}");
    assert!(imported["settings_imported"].as_u64().unwrap() >= 2);
    assert!(imported.get("workspaces_imported").is_none());
    assert!(
        !imported["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().unwrap().contains("NRBF")
                || warning.as_str().unwrap().contains("旧文件列表"))
    );
    let settings = call(&app, "settings_get", json!({}));
    no_local_sources(&settings);
    assert_eq!(settings["id3v2_version"], 4);
    assert_eq!(settings["language"], "en-US");
    assert_eq!(settings["recursive"], false);
    assert_eq!(
        settings["source_field_priority"]["TITLE"],
        json!(["musicbrainz"])
    );
    assert_eq!(fs::read(source.join("MusicTag.config")).unwrap(), config);
    assert_eq!(fs::read(source.join("MusicTag.dat")).unwrap(), dat);
    assert_eq!(fs::read(database).unwrap(), original_database);
    let repeated = call(&app, "migration_import", json!({"directory":source}));
    assert_eq!(repeated["history_imported"], 0);
    assert!(repeated.get("workspaces_imported").is_none());
}

#[test]
fn a_dat_only_directory_does_not_create_or_import_library_settings() {
    let root = directory();
    let source = directory();
    let dat = b"unrecognized legacy file list";
    fs::write(source.join("MusicTag.dat"), dat).unwrap();
    let app = Application::new(Some(root.clone())).unwrap();
    let imported = call(&app, "migration_import", json!({"directory":source}));
    assert_eq!(imported["settings_imported"], 0);
    assert_eq!(imported["history_imported"], 0);
    assert!(imported.get("workspaces_imported").is_none());
    assert!(!root.join("MusicTag.settings.json").exists());
    assert_eq!(fs::read(source.join("MusicTag.dat")).unwrap(), dat);
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn explicit_scan_and_manual_recursive_directory_add_remain_available() {
    let root = directory();
    let music = root.join("music");
    fs::create_dir_all(music.join("nested")).unwrap();
    let mut wav = b"RIFF".to_vec();
    wav.extend(68u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(32u32.to_le_bytes());
    wav.extend([0u8; 32]);
    let single = music.join("single.wav");
    fs::write(&single, &wav).unwrap();
    fs::write(music.join("nested/second.wav"), &wav).unwrap();
    let app = Application::new(Some(root.join("application"))).unwrap();
    let settings = call(
        &app,
        "settings_save",
        json!({"settings":{"recursive":false}}),
    );
    assert_eq!(settings["recursive"], false);
    assert_eq!(
        call(&app, "scan", json!({"paths":[single],"recursive":true}))["files"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(&app, "scan", json!({"paths":[music],"recursive":false}))["files"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(&app, "scan", json!({"paths":[music],"recursive":true}))["files"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
