//! Offline candidates and generated audio, never production files or services.
use music_tag_core::Application;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn directory() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.build/online-policy-tests")
        .join(music_tag_core::unique_id());
    fs::create_dir_all(&root).unwrap();
    root.canonicalize().unwrap()
}
fn call(app: &Application, command: &str, args: Value) -> Value {
    let result: Value = serde_json::from_str(
        &app.execute_json(&json!({"command":command,"args":args}).to_string()),
    )
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    result["data"].clone()
}
fn candidate() -> Value {
    json!({"provider":"itunes","id":"offline-fixture","title":"Selected Song","artists":["Selected Artist"],"album":"Selected Album","year":"2024","track":"7","disc":"2","genre":"Pop","comment":"Selected comment","cover_url":null,"lyrics":"[00:01.00]Hello\n[00:02.00]World","translated_lyrics":"[00:01.00]你好\n[00:02.00]世界","url":null})
}
fn option(mode: &str, overwrite: bool) -> Value {
    json!({"enabled":true,"write_mode":mode,"overwrite":overwrite})
}

#[test]
fn selected_fields_preserve_existing_values_and_omit_unselected_fields() {
    let root = directory();
    let app = Application::new(Some(root)).unwrap();
    let result = call(
        &app,
        "online_preview",
        json!({"candidate":candidate(),"existing":{"TITLE":["Existing title"],"ARTIST":["Existing artist"]},"field_options":{"TITLE":option("tag",false),"ARTIST":option("tag",true),"DISCNUMBER":option("tag",false),"GENRE":option("tag",false),"COMMENT":option("tag",false)}}),
    );
    assert!(result["updates"].get("TITLE").is_none());
    assert!(result["updates"].get("ALBUM").is_none());
    assert_eq!(result["updates"]["ARTIST"], json!(["Selected Artist"]));
    assert_eq!(result["updates"]["DISCNUMBER"], json!(["2"]));
    assert_eq!(result["updates"]["GENRE"], json!(["Pop"]));
    assert_eq!(result["updates"]["COMMENT"], json!(["Selected comment"]));
    assert!(result["pictures"].is_null());
    assert_eq!(result["exports"], json!([]));
}

#[test]
fn lyrics_file_only_and_both_do_not_confuse_embedded_presence_with_export() {
    let app = Application::new(Some(directory())).unwrap();
    for (mode, overwrite, tags_expected) in [
        ("file", false, false),
        ("both", false, false),
        ("both", true, true),
        ("tag", true, true),
    ] {
        let result = call(
            &app,
            "online_preview",
            json!({"candidate":candidate(),"existing":{"LYRICS":["Keep embedded"]},"field_options":{"LYRICS":option(mode,overwrite)}}),
        );
        assert_eq!(
            result["updates"].get("LYRICS").is_some(),
            tags_expected,
            "{mode} {overwrite}: {result}"
        );
        assert_eq!(
            result["exports"].as_array().unwrap().len(),
            usize::from(mode != "tag")
        );
        if mode != "tag" {
            assert_eq!(result["exports"][0]["field"], "LYRICS");
            assert_eq!(result["exports"][0]["overwrite"], overwrite);
        }
    }
}

#[test]
fn online_preview_produces_all_six_lyric_forms_without_network() {
    let app = Application::new(Some(directory())).unwrap();
    for (mode, expected) in [
        ("original", "[00:01.00]Hello\n[00:02.00]World"),
        ("translation", "[00:01.00]你好\n[00:02.00]世界"),
        (
            "interleave",
            "[00:01.000]Hello\n[00:01.000]你好\n[00:02.000]World\n[00:02.000]世界",
        ),
        (
            "same_line",
            "[00:01.000]Hello / 你好\n[00:02.000]World / 世界",
        ),
        (
            "translation_first",
            "[00:01.000]你好\n[00:01.000]Hello\n[00:02.000]世界\n[00:02.000]World",
        ),
        (
            "delayed_translation",
            "[00:01.000]Hello\n[00:01.990]你好\n[00:02.000]World\n[00:12.000]世界",
        ),
    ] {
        let result = call(
            &app,
            "online_preview",
            json!({"candidate":candidate(),"field_options":{"LYRICS":option("tag",true)},"lyric_translation_mode":mode}),
        );
        assert_eq!(
            result["updates"]["LYRICS"],
            json!([expected]),
            "{mode}: {result}"
        );
    }
}

#[test]
fn missing_translation_does_not_replace_existing_lyrics_with_original_text() {
    let app = Application::new(Some(directory())).unwrap();
    let mut song = candidate();
    song["translated_lyrics"] = Value::Null;
    for mode in [
        "translation",
        "interleave",
        "same_line",
        "translation_first",
        "delayed_translation",
    ] {
        let result = call(
            &app,
            "online_preview",
            json!({"candidate":song,"existing":{"LYRICS":["Preserve real lyrics"]},"field_options":{"LYRICS":option("both",true)},"lyric_translation_mode":mode}),
        );
        assert!(
            result["updates"].get("LYRICS").is_none(),
            "{mode}: {result}"
        );
        assert_eq!(result["exports"], json!([]));
        assert!(!result["warnings"].as_array().unwrap().is_empty());
    }
}

#[test]
fn instrumental_only_skips_lyrics_and_keeps_selected_metadata() {
    let app = Application::new(Some(directory())).unwrap();
    let mut song = candidate();
    song["title"] = json!("Selected Song (Instrumental)");
    let result = call(
        &app,
        "online_preview",
        json!({"candidate":song,"field_options":{"TITLE":option("tag",true),"LYRICS":option("both",true)},"skip_instrumental_lyrics":true}),
    );
    assert_eq!(
        result["updates"]["TITLE"],
        json!(["Selected Song (Instrumental)"])
    );
    assert!(result["updates"].get("LYRICS").is_none());
    assert_eq!(result["exports"], json!([]));
    let result = call(
        &app,
        "online_preview",
        json!({"candidate":candidate(),"existing":{},"local_title":"Song (Instrumental)","field_options":{"TITLE":option("tag",false),"LYRICS":option("both",true)},"skip_instrumental_lyrics":true}),
    );
    assert_eq!(result["updates"]["TITLE"], json!(["Selected Song"]));
    assert!(result["updates"].get("LYRICS").is_none());
    assert_eq!(result["exports"], json!([]));
    let result = call(
        &app,
        "online_preview",
        json!({"candidate":candidate(),"existing":{"TITLE":["本地伴奏"]},"field_options":{"ARTIST":option("tag",true),"LYRICS":option("both",true)},"skip_instrumental_lyrics":true}),
    );
    assert_eq!(result["updates"]["ARTIST"], json!(["Selected Artist"]));
    assert!(result["updates"].get("LYRICS").is_none());
    assert_eq!(result["exports"], json!([]));
}

#[test]
fn online_options_persist_and_invalid_values_do_not_replace_settings() {
    let root = directory();
    let app = Application::new(Some(root.clone())).unwrap();
    let options = json!({"field_options":{"TITLE":option("tag",true)},"network_concurrency":12,"lyric_translation_mode":"translation_first","skip_instrumental_lyrics":true});
    call(
        &app,
        "settings_save",
        json!({"settings":{"online_application_options":options,"auto_match_options":options}}),
    );
    let before = fs::read(root.join("MusicTag.settings.json")).unwrap();
    let saved = call(&app, "settings_get", json!({}));
    assert_eq!(saved["auto_match_options"]["network_concurrency"], 12);
    for bad in [
        json!({"network_concurrency":0}),
        json!({"network_concurrency":13}),
        json!({"field_options":{"ARTIST":option("file",true)}}),
        json!({"lyric_translation_mode":"unknown"}),
    ] {
        let response: Value = serde_json::from_str(
            &app.execute_json(
                &json!({"command":"settings_save","args":{"settings":{"auto_match_options":bad}}})
                    .to_string(),
            ),
        )
        .unwrap();
        assert_eq!(response["ok"], false, "{response}");
        assert_eq!(
            fs::read(root.join("MusicTag.settings.json")).unwrap(),
            before
        );
    }
}

fn wav(path: &Path) {
    let samples = vec![0u8; 3200];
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
fn picture() -> Value {
    let mut output = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut output, image::ImageFormat::Png)
        .unwrap();
    json!({"mime_type":"image/png","picture_type":3,"description":"offline","data":output.into_inner()})
}
fn saved(result: &Value) {
    assert_eq!(result["failed"], json!([]), "{result}");
    assert_eq!(result["uncertain"], json!([]), "{result}");
    assert_eq!(result["succeeded"].as_array().unwrap().len(), 1, "{result}");
}

#[test]
#[ignore = "Requires the native TagLib DLL; generated WAV fixtures only"]
fn save_checks_each_fresh_field_and_exports_without_overwriting_existing_sidecars() {
    let root = directory();
    let audio = root.join("song.wav");
    wav(&audio);
    let app = Application::new(Some(root.join("data"))).unwrap();
    saved(&call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{"TITLE":["Original"],"ARTIST":["Original artist"],"ALBUM":["Keep album"]},"pictures":[picture()]}),
    ));
    let original = call(&app, "read", json!({"path":audio}));
    let result = call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{"TITLE":["Late online"],"ARTIST":["Overwrite artist"],"GENRE":["Pop"]},"pictures":[],"fill_empty_fields":["TITLE","GENRE"],"fill_empty_cover":true,"online_exports":[{"field":"LYRICS","text":"Exported lyrics","overwrite":false},{"field":"COVER","picture":picture(),"overwrite":false}]}),
    );
    saved(&result);
    let after = call(&app, "read", json!({"path":audio}));
    assert_eq!(after["tags"]["TITLE"], original["tags"]["TITLE"]);
    assert_eq!(after["tags"]["ARTIST"], json!(["Overwrite artist"]));
    assert_eq!(after["tags"]["ALBUM"], original["tags"]["ALBUM"]);
    assert_eq!(after["tags"]["GENRE"], json!(["Pop"]));
    assert_eq!(after["pictures"], original["pictures"]);
    let lrc = audio.with_extension("lrc");
    let png = audio.with_extension("png");
    assert_eq!(fs::read_to_string(&lrc).unwrap(), "Exported lyrics");
    assert_eq!(
        fs::read(&png).unwrap(),
        serde_json::from_value::<Vec<u8>>(picture()["data"].clone()).unwrap()
    );
    fs::write(&lrc, "Keep outside lyrics").unwrap();
    fs::write(&png, "Keep outside picture").unwrap();
    let bytes = fs::read(&audio).unwrap();
    let history = call(&app, "history", json!({"path":audio}));
    let result = call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{},"online_exports":[{"field":"LYRICS","text":"Must not replace","overwrite":false},{"field":"COVER","picture":picture(),"overwrite":false}]}),
    );
    saved(&result);
    assert_eq!(result["succeeded"][0]["tag_saved"], false);
    assert_eq!(fs::read(&audio).unwrap(), bytes);
    assert_eq!(call(&app, "history", json!({"path":audio})), history);
    assert_eq!(fs::read_to_string(&lrc).unwrap(), "Keep outside lyrics");
    assert_eq!(fs::read_to_string(&png).unwrap(), "Keep outside picture");
    let result = call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{},"online_exports":[{"field":"LYRICS","text":"Confirmed replacement","overwrite":true}]}),
    );
    saved(&result);
    assert_eq!(fs::read_to_string(&lrc).unwrap(), "Confirmed replacement");
    assert_eq!(fs::read(&audio).unwrap(), bytes);
    call(
        &app,
        "settings_save",
        json!({"settings":{"lyrics_encoding":"utf-16le"}}),
    );
    let result = call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{},"online_exports":[{"field":"LYRICS","text":"带BOM的歌词","overwrite":true}]}),
    );
    saved(&result);
    assert!(fs::read(&lrc).unwrap().starts_with(&[0xff, 0xfe]));
    assert_eq!(
        call(&app, "lyrics_import", json!({"path":lrc}))["text"],
        "带BOM的歌词"
    );
}

#[test]
#[ignore = "Requires the native TagLib DLL; generated WAV fixtures only"]
fn batch_and_manual_use_same_policy_and_export_failures_report_partial_commit() {
    let root = directory();
    let audio = root.join("song.wav");
    wav(&audio);
    let app = Application::new(Some(root.join("data"))).unwrap();
    saved(&call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{"TITLE":["Keep title"],"ALBUM":["Keep album"]}}),
    ));
    let fields = json!({"TITLE":option("tag",false),"ARTIST":option("tag",true),"LYRICS":option("file",false)});
    let result = call(
        &app,
        "batch_apply",
        json!({"matches":[{"path":audio,"candidate":candidate()}],"field_options":fields,"combine_sources":false}),
    );
    saved(&result);
    let audio_value = call(&app, "read", json!({"path":audio}));
    assert_eq!(audio_value["tags"]["TITLE"], json!(["Keep title"]));
    assert_eq!(audio_value["tags"]["ALBUM"], json!(["Keep album"]));
    assert_eq!(audio_value["tags"]["ARTIST"], json!(["Selected Artist"]));
    assert!(audio_value["tags"].get("LYRICS").is_none());
    assert!(audio.with_extension("lrc").is_file());
    fs::remove_file(audio.with_extension("lrc")).unwrap();
    fs::create_dir(audio.with_extension("lrc")).unwrap();
    let result = call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{"ARTIST":["Committed artist"]},"online_exports":[{"field":"LYRICS","text":"Will fail","overwrite":true}]}),
    );
    saved(&result);
    assert_eq!(result["succeeded"][0]["partial"], true);
    assert_eq!(result["succeeded"][0]["tag_saved"], true);
    assert_eq!(
        call(&app, "read", json!({"path":audio}))["tags"]["ARTIST"],
        json!(["Committed artist"])
    );
    let result = call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{},"online_exports":[{"field":"LYRICS","text":"Still fails","overwrite":true}]}),
    );
    assert_eq!(result["succeeded"], json!([]));
    assert_eq!(result["failed"].as_array().unwrap().len(), 1);
    let instrumental = root.join("song off vocal.wav");
    wav(&instrumental);
    let result = call(
        &app,
        "batch_apply",
        json!({"matches":[{"path":instrumental,"candidate":candidate()}],"field_options":{"TITLE":option("tag",true),"LYRICS":option("both",true)},"skip_instrumental_lyrics":true}),
    );
    saved(&result);
    let value = call(&app, "read", json!({"path":instrumental}));
    assert_eq!(value["tags"]["TITLE"], json!(["Selected Song"]));
    assert!(value["tags"].get("LYRICS").is_none());
    assert!(!instrumental.with_extension("lrc").exists());
}
