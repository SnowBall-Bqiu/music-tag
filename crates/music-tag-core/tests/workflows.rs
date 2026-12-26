use music_tag_core::Application;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

fn directory() -> PathBuf {
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let path = std::env::current_dir()
        .unwrap()
        .join(".build/test-data")
        .join(format!(
            "{}-{}-{}",
            std::process::id(),
            music_tag_core::unique_id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
    fs::create_dir_all(&path).unwrap();
    path
}
fn call(app: &Application, command: &str, args: Value) -> Value {
    let result: Value = serde_json::from_str(
        &app.execute_json(&json!({"command":command,"args":args}).to_string()),
    )
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    result["data"].clone()
}
fn wav(path: &Path) {
    let samples: Vec<u8> = (0..3200).map(|v| ((v * 17) % 251) as u8).collect();
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + samples.len() as u32).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(8000u32.to_le_bytes());
    bytes.extend(16000u32.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend((samples.len() as u32).to_le_bytes());
    bytes.extend(samples);
    fs::write(path, bytes).unwrap();
}
fn audio_bytes(path: &Path) -> Vec<u8> {
    let bytes = fs::read(path).unwrap();
    let index = bytes.windows(4).position(|v| v == b"data").unwrap();
    let length = u32::from_le_bytes(bytes[index + 4..index + 8].try_into().unwrap()) as usize;
    bytes[index + 8..index + 8 + length].to_vec()
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn media_batch_keeps_lyrics_and_cover_work_bound_to_each_track() {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    use std::io::Cursor;

    let root = directory();
    let first = root.join("first.wav");
    let second = root.join("second.wav");
    wav(&first);
    wav(&second);
    let paths = json!([first, second]);
    let app = Application::new(Some(root.clone())).unwrap();
    let run_batch = |operation: &str, options: Value| {
        let mut args = options;
        args["operation"] = json!(operation);
        args["paths"] = paths.clone();
        let preview = call(&app, "media_batch_preview", args.clone());
        assert_eq!(preview["failed"].as_array().unwrap().len(), 0, "{preview}");
        args["items"] = preview["items"].clone();
        call(&app, "media_batch_apply", args)
    };
    fs::write(root.join("first.lrc"), "[ar:Artist]\n[00:01.23]第一首\n\n").unwrap();
    fs::write(root.join("second.LRC"), "[ar:Artist]\n[00:02.34]第二首\n\n").unwrap();

    let imported = run_batch("lyrics_import", json!({"encoding":"utf-8"}));
    assert!(imported["operation_id"].is_string(), "{imported}");
    assert_eq!(
        imported["succeeded"].as_array().unwrap().len(),
        2,
        "{imported}"
    );
    let clean = run_batch(
        "lyrics_transform",
        json!({"operations":["remove_headers","remove_blank_lines"]}),
    );
    assert_eq!(clean["succeeded"].as_array().unwrap().len(), 2, "{clean}");
    assert_eq!(
        call(&app, "read", json!({"path": first}))["tags"]["LYRICS"],
        json!(["[00:01.23]第一首"])
    );
    assert_eq!(
        call(&app, "read", json!({"path": second}))["tags"]["LYRICS"],
        json!(["[00:02.34]第二首"])
    );

    let export = root.join("export");
    fs::create_dir(&export).unwrap();
    let saved = run_batch(
        "lyrics_export",
        json!({"directory":export,"encoding":"utf-8"}),
    );
    assert_eq!(saved["succeeded"].as_array().unwrap().len(), 2, "{saved}");
    assert_eq!(
        fs::read_to_string(export.join("first.lrc")).unwrap(),
        "[00:01.23]第一首"
    );
    assert_eq!(
        fs::read_to_string(export.join("second.lrc")).unwrap(),
        "[00:02.34]第二首"
    );

    for (path, color) in [(&first, [255, 0, 0]), (&second, [0, 0, 255])] {
        let mut buffer = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(RgbImage::from_pixel(40, 20, Rgb(color)))
            .write_to(&mut buffer, ImageFormat::Png)
            .unwrap();
        let write = call(
            &app,
            "save",
            json!({
                "paths":[path],
                "pictures":[{"mime_type":"image/png","picture_type":3,"description":"","data":buffer.into_inner()}]
            }),
        );
        assert_eq!(write["succeeded"].as_array().unwrap().len(), 1, "{write}");
    }
    let resized = run_batch("cover_resize", json!({"max_dimension":20,"format":"png"}));
    assert_eq!(
        resized["succeeded"].as_array().unwrap().len(),
        2,
        "{resized}"
    );
    let extracted = run_batch("cover_export", json!({"directory":export}));
    assert_eq!(
        extracted["succeeded"].as_array().unwrap().len(),
        2,
        "{extracted}"
    );
    for (name, expected) in [("first.png", [255, 0, 0]), ("second.png", [0, 0, 255])] {
        let image = image::open(export.join(name)).unwrap().to_rgb8();
        assert_eq!(image.dimensions(), (20, 10));
        assert_eq!(image.get_pixel(0, 0).0, expected);
    }
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn media_batch_refuses_output_occupied_since_preview() {
    let root = directory();
    let audio = root.join("first.wav");
    wav(&audio);
    let app = Application::new(Some(root.clone())).unwrap();
    call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{"LYRICS":["原词"]}}),
    );
    let request = json!({"paths":[audio],"operation":"lyrics_export","encoding":"utf-8"});
    let preview = call(&app, "media_batch_preview", request.clone());
    assert_eq!(preview["items"].as_array().unwrap().len(), 1, "{preview}");
    let outside = root.join("first.lrc");
    fs::write(&outside, "外部内容").unwrap();
    let mut apply = request;
    apply["items"] = preview["items"].clone();
    let result = call(&app, "media_batch_apply", apply);
    assert_eq!(
        result["failed"][0]["code"], "destination_exists",
        "{result}"
    );
    assert_eq!(fs::read_to_string(outside).unwrap(), "外部内容");
}

#[test]
fn settings_and_errors_are_stable_json() {
    let root = directory();
    let app = Application::new(Some(root.clone())).unwrap();
    let info = call(&app, "info", json!({}));
    assert_eq!(info["abi_version"], 1);
    assert!(
        info["data_directory"]
            .as_str()
            .unwrap()
            .ends_with(root.file_name().unwrap().to_str().unwrap())
    );
    let settings = call(
        &app,
        "settings_save",
        json!({"settings":{"theme":"dark","custom_future_setting":42}}),
    );
    assert_eq!(settings["theme"], "dark");
    let settings = call(&app, "settings_get", json!({}));
    assert_eq!(settings["custom_future_setting"], 42);
    assert!(root.join("MusicTag.settings.json").exists());
    let result: Value =
        serde_json::from_str(&app.execute_json(r#"{"command":"unknown"}"#)).unwrap();
    assert_eq!(result["error"]["code"], "unknown_command");
    let result: Value = serde_json::from_str(
        &app.execute_json(r#"{"command":"settings_save","args":{"settings":{"id3v2_version":2}}}"#),
    )
    .unwrap();
    assert_eq!(result["ok"], false);
}

#[test]
fn legacy_xml_and_sqlite_import_is_repeatable_without_duplicates() {
    let root = directory();
    let source = directory();
    fs::write(source.join("MusicTag.config"),r#"<configuration><userSettings><MusicTag><setting name="ID3v2Version"><value>4</value></setting><setting name="SaveTagsKeepUpdateTime"><value>True</value></setting></MusicTag></userSettings></configuration>"#).unwrap();
    let old = rusqlite::Connection::open(source.join("MusicTag.db")).unwrap();
    // Mirror v1 WrapperTagListener's real schema, including its UTC timestamp.
    // A fabricated table without createtime cannot preserve historical order.
    old.execute_batch(
        "CREATE TABLE tagshistory(
        serial varchar(21) primary key, filepath varchar(256) not null,
        createtime datetime default(STRFTIME('%Y-%m-%d %H:%M:%f', 'NOW')),
        title varchar(64),artist varchar(64),album varchar(64),
        year varchar(4),trackstr varchar(2),discstr varchar(2));
        INSERT INTO tagshistory VALUES('202401010000000000001','C:/music/song.mp3',
            '2024-01-02 03:04:05.678','歌','人','专辑','2024','1','1');",
    )
    .unwrap();
    drop(old);
    let app = Application::new(Some(root.clone())).unwrap();
    let first = call(&app, "migration_import", json!({"directory":source}));
    assert_eq!(first["settings_imported"], 2);
    assert_eq!(first["history_imported"], 1, "{first}");
    let second = call(&app, "migration_import", json!({"directory":source}));
    assert_eq!(second["history_imported"], 0);
    let settings = call(&app, "settings_get", json!({}));
    assert_eq!(settings["id3v2_version"], 4);
    assert_eq!(settings["keep_modified_time"], true);
    let new = rusqlite::Connection::open(root.join("MusicTag.db")).unwrap();
    let (count, created_at, tags): (i64, String, String) = new
        .query_row("SELECT count(*),created_at,tags FROM history", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(created_at, "2024-01-02T03:04:05.678Z");
    let tags: Value = serde_json::from_str(&tags).unwrap();
    assert_eq!(tags["TITLE"], json!(["歌"]));
    assert_eq!(tags["TRACKNUMBER"], json!(["1"]));
    assert_eq!(tags["DISCNUMBER"], json!(["1"]));
}

#[test]
fn legacy_history_without_timestamp_is_reported_without_inventing_time() {
    let root = directory();
    let source = directory();
    let old = rusqlite::Connection::open(source.join("MusicTag.db")).unwrap();
    old.execute_batch(
        "CREATE TABLE tagshistory(path TEXT,title TEXT);
        INSERT INTO tagshistory VALUES('C:/music/song.mp3','歌');",
    )
    .unwrap();
    drop(old);
    let app = Application::new(Some(root.clone())).unwrap();
    let imported = call(&app, "migration_import", json!({"directory":source}));
    assert_eq!(imported["history_imported"], 0);
    assert!(
        imported["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning
                .as_str()
                .is_some_and(|message| message.contains("缺少创建时间列"))),
        "{imported}"
    );
    let new = rusqlite::Connection::open(root.join("MusicTag.db")).unwrap();
    let count: i64 = new
        .query_row("SELECT count(*) FROM history", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn lyrics_utf16_import_and_unrepresentable_export_are_explicit() {
    let root = directory();
    let app = Application::new(Some(root.clone())).unwrap();
    let file = root.join("歌词.lrc");
    call(
        &app,
        "lyrics_export",
        json!({"path":file,"text":"[00:01.00]🎵中文","encoding":"utf-16le"}),
    );
    assert_eq!(
        call(&app, "lyrics_import", json!({"path":file}))["text"],
        "[00:01.00]🎵中文"
    );
    let result:Value=serde_json::from_str(&app.execute_json(&json!({"command":"lyrics_export","args":{"path":root.join("latin.lrc"),"text":"中文","encoding":"windows-1252"}}).to_string())).unwrap();
    assert_eq!(result["ok"], false);
}

#[test]
#[ignore = "Requires the built native TagLib bridge; scripts/test.ps1 runs this explicitly"]
fn edit_backup_undo_rename_and_preserve_audio() {
    let root = directory();
    let music = root.join("音乐");
    fs::create_dir_all(&music).unwrap();
    let file = music.join("原始.wav");
    wav(&file);
    let original = fs::read(&file).unwrap();
    let pcm = audio_bytes(&file);
    let app = Application::new(Some(root.join("application"))).unwrap();
    let scan = call(
        &app,
        "scan",
        json!({"paths":[music,music],"recursive":true}),
    );
    assert_eq!(scan["files"].as_array().unwrap().len(), 1);
    let result = call(
        &app,
        "save",
        json!({"paths":[file],"updates":{"TITLE":["新标题"],"ARTIST":["歌手"],"COMMENT":["保留备注"]}}),
    );
    assert_eq!(result["failed"], json!([]));
    assert_eq!(audio_bytes(&file), pcm);
    let edited = call(&app, "read", json!({"path":file}));
    assert_eq!(edited["tags"]["TITLE"], json!(["新标题"]));
    let result = call(
        &app,
        "save",
        json!({"paths":[file],"updates":{"TITLE":["第二次"]}}),
    );
    assert_eq!(result["failed"], json!([]));
    assert_eq!(
        call(&app, "read", json!({"path":file}))["tags"]["COMMENT"],
        json!(["保留备注"])
    );
    let history = call(&app, "history", json!({"path":file}));
    assert_eq!(history.as_array().unwrap().len(), 2);
    call(&app, "undo", json!({"path":file}));
    assert_eq!(
        call(&app, "read", json!({"path":file}))["tags"]["TITLE"],
        json!(["新标题"])
    );
    call(&app, "undo", json!({"path":file}));
    assert_eq!(fs::read(&file).unwrap(), original);
    call(
        &app,
        "save",
        json!({"paths":[file],"updates":{"TITLE":["标题"],"ARTIST":["歌手"]}}),
    );
    fs::write(file.with_extension("lrc"), "歌词").unwrap();
    let preview = call(
        &app,
        "rename_preview",
        json!({"paths":[file],"pattern":"{artist} - {title}"}),
    );
    assert!(preview[0]["error"].is_null());
    let result = call(&app, "rename_apply", json!({"items":preview}));
    assert_eq!(result["failed"], json!([]));
    assert!(music.join("歌手 - 标题.wav").exists());
    assert!(music.join("歌手 - 标题.lrc").exists());
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn mp4_cover_metadata_limitations_are_reported_and_image_content_roundtrips() {
    let fixtures = PathBuf::from(
        std::env::var_os("MUSIC_TAG_TAGLIB_FIXTURES").expect("set MUSIC_TAG_TAGLIB_FIXTURES"),
    );
    let official = fixtures.join("no-tags.m4a");
    let original_fixture = fs::read(&official).unwrap();
    let root = directory();
    let file = root.join("cover.m4a");
    fs::copy(&official, &file).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let bytes = png.into_inner();
    let app = Application::new(Some(root.join("application"))).unwrap();
    let result = call(
        &app,
        "save",
        json!({"paths":[file],"pictures":[{
            "mime_type":"image/png", "picture_type":4, "description":"Requested back cover", "data":bytes
        }]}),
    );
    assert_eq!(result["failed"], json!([]), "{result}");
    assert_eq!(result["uncertain"], json!([]), "{result}");
    assert!(
        result["succeeded"][0]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning
                .as_str()
                .is_some_and(|warning| warning.contains("MP4/M4A格式不支持保存封面类型和描述"))),
        "{result}"
    );
    let audio = call(&app, "read", json!({"path":file}));
    assert_eq!(audio["pictures"][0]["mime_type"], "image/png");
    assert_eq!(audio["pictures"][0]["picture_type"], 0);
    assert_eq!(audio["pictures"][0]["description"], "");
    assert_eq!(audio["pictures"][0]["data"], json!(bytes));
    let result = call(
        &app,
        "save",
        json!({"paths":[file], "updates":{"TITLE":["Preserve cover"]}}),
    );
    assert_eq!(result["failed"], json!([]), "{result}");
    assert_eq!(
        call(&app, "read", json!({"path":file}))["pictures"],
        audio["pictures"]
    );
    assert_eq!(fs::read(&official).unwrap(), original_fixture);
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn refuses_overwriting_external_changes_and_readonly_files() {
    let root = directory();
    let file = root.join("file.wav");
    wav(&file);
    let app = Application::new(Some(root.join("application"))).unwrap();
    let result = call(
        &app,
        "save",
        json!({"paths":[file],"updates":{"TITLE":["song"]}}),
    );
    assert_eq!(result["failed"], json!([]));
    let mut data = fs::read(&file).unwrap();
    data.extend(b"changed");
    fs::write(&file, &data).unwrap();
    let result: Value = serde_json::from_str(
        &app.execute_json(&json!({"command":"undo","args":{"path":file}}).to_string()),
    )
    .unwrap();
    assert_eq!(result["error"]["code"], "file_changed");
    assert_eq!(fs::read(&file).unwrap(), data);
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    let result = call(
        &app,
        "save",
        json!({"paths":[file],"updates":{"TITLE":["bad"]}}),
    );
    assert_eq!(result["failed"][0]["code"], "readonly");
    assert_eq!(fs::read(&file).unwrap(), data);
    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(false);
        fs::set_permissions(&file, permissions).unwrap();
    }
}
