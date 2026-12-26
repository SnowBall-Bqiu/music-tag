//! All review fixtures are local strings or generated WAV files under .build.
use music_tag_core::Application;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn directory() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.build/lyrics-review-tests")
        .join(music_tag_core::unique_id());
    fs::create_dir_all(&root).unwrap();
    root.canonicalize().unwrap()
}
fn response(app: &Application, command: &str, args: Value) -> Value {
    serde_json::from_str(&app.execute_json(&json!({"command":command,"args":args}).to_string()))
        .unwrap()
}
fn call(app: &Application, command: &str, args: Value) -> Value {
    let result = response(app, command, args);
    assert_eq!(result["ok"], true, "{result}");
    result["data"].clone()
}
fn replace(app: &Application, target: &str, source: &str, selected: &[usize]) -> Value {
    call(
        app,
        "lyrics_replace_lines",
        json!({"target":target,"source":source,"selected_indices":selected}),
    )
}

#[test]
fn unicode_digit_timestamps_are_untimed_text_and_never_panic() {
    let app = Application::new(Some(directory())).unwrap();
    for text in [
        "[１２:３４.５６]Full width",
        "[٠١:٠٢.٣٤]Arabic digits",
        "[00:01.５]Mixed digits",
    ] {
        let result = call(&app, "lyrics_timeline", json!({"text":text}));
        assert_eq!(result["synchronized"], false, "{text}");
        assert_eq!(result["lines"][0]["text"], text);
        assert!(result["lines"][0]["time_ms"].is_null());
        let result = response(
            &app,
            "lyrics_replace_lines",
            json!({"target":text, "source":"[00:01]Source", "selected_indices":[0]}),
        );
        assert_eq!(result["error"]["code"], "lyrics_alignment");
    }
    let valid = call(&app, "lyrics_timeline", json!({"text":"[12:34.56]ASCII"}));
    assert_eq!(valid["lines"][0]["time_ms"], 754560);
}

#[test]
fn timeline_expands_multi_stamps_and_keeps_bilingual_occurrence_ids() {
    let app = Application::new(Some(directory())).unwrap();
    let text = "[ar:Artist]\r\n[offset:+250]\r\n[00:03.000][00:01.5]Repeat\r\n[00:01.500]Translation\r\nUntimed words\r\n[00:05]End\r\n";
    let result = call(&app, "lyrics_timeline", json!({"text":text}));
    assert_eq!(result["synchronized"], true);
    let lines = result["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 5);
    assert_eq!(
        lines
            .iter()
            .map(|line| line["index"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 0, 4, 3]
    );
    assert_eq!(lines[0]["time_ms"], 1250);
    assert_eq!(lines[0]["end_ms"], 2750);
    assert_eq!(lines[1]["time_ms"], 1250);
    assert_eq!(lines[1]["end_ms"], 2750);
    assert_eq!(lines[2]["text"], "Repeat");
    assert_eq!(lines[2]["time_ms"], 2750);
    assert_eq!(lines[2]["end_ms"], 4750);
    assert!(lines[3]["end_ms"].is_null());
    assert!(lines[4]["time_ms"].is_null());
    assert_eq!(lines[4]["text"], "Untimed words");
    assert_eq!(call(&app, "lyrics_timeline", json!({"text":text})), result);
}

#[test]
fn discontinuous_ranges_use_all_source_lines_and_preserve_target_headers_offset_and_crlf() {
    let app = Application::new(Some(directory())).unwrap();
    let target = "[ar:Keep Artist]\r\n[offset:100]\r\n[00:01.00]A\r\n[00:02.00]KEEP B\r\n[00:03.00]C\r\n[00:04.00]KEEP D\r\n";
    let source = "[ar:Never import source header]\n[offset:-100]\n[00:00.9]X\n[00:01.3]X translation\n[00:02.0]Not selected\n[00:02.9]Z\n[00:03.1]Z translation\n[00:04]Not selected either\n";
    let result = replace(&app, target, source, &[0, 2]);
    assert_eq!(result["replaced_count"], 2);
    assert_eq!(
        result["text"],
        "[ar:Keep Artist]\r\n[offset:100]\r\n[00:01.100]X\r\n[00:01.500]X translation\r\n[00:02.00]KEEP B\r\n[00:03.100]Z\r\n[00:03.300]Z translation\r\n[00:04.00]KEEP D\r\n"
    );
    let result = replace(
        &app,
        "[offset:-200]\n[00:01]A\n[00:02]Keep",
        "[offset:300]\n[00:01.5]X\n[00:02]Y\n[00:02.5]At excluded end",
        &[0],
    );
    assert_eq!(
        result["text"],
        "[offset:-200]\n[00:01.000]X\n[00:01.500]Y\n[00:02]Keep"
    );
}

#[test]
fn same_time_bilingual_selection_only_removes_selected_occurrences() {
    let app = Application::new(Some(directory())).unwrap();
    let target = "[00:01]Original\n[00:01]Keep translation\n[00:02]Next";
    let source =
        "[00:01]New original\n[00:01]New translation\n[00:01.5]Additional line\n[00:02]Outside";
    let result = replace(&app, target, source, &[0]);
    assert_eq!(result["replaced_count"], 1);
    assert_eq!(
        result["text"],
        "[00:01.000]New original\n[00:01.000]New translation\n[00:01.500]Additional line\n[00:01]Keep translation\n[00:02]Next"
    );
    assert!(!result["warnings"].as_array().unwrap().is_empty());
    let result = replace(&app, target, source, &[0, 1, 0]);
    assert_eq!(result["replaced_count"], 2);
    assert_eq!(
        result["text"],
        "[00:01.000]New original\n[00:01.000]New translation\n[00:01.500]Additional line\n[00:02]Next"
    );
}

#[test]
fn selecting_one_multi_timestamp_occurrence_preserves_the_other_time_and_text() {
    let app = Application::new(Some(directory())).unwrap();
    let target = "[00:01.0][00:03.00]Repeated\n[00:02]Keep middle\n[00:04]Keep last";
    let result = replace(&app, target, "[00:01.1]Replacement\n[00:03.1]Unused", &[0]);
    assert_eq!(result["replaced_count"], 1);
    assert_eq!(
        result["text"],
        "[00:01.100]Replacement\n[00:03.00]Repeated\n[00:02]Keep middle\n[00:04]Keep last"
    );
    let result = replace(&app, target, "[00:03.1]Second occurrence", &[1]);
    assert_eq!(
        result["text"],
        "[00:01.0]Repeated\n[00:03.100]Second occurrence\n[00:02]Keep middle\n[00:04]Keep last"
    );
}

#[test]
fn missing_source_range_is_retained_and_does_not_borrow_adjacent_lyrics() {
    let app = Application::new(Some(directory())).unwrap();
    let result = replace(
        &app,
        "[00:01]Keep no match\n[00:02]Replace\n[00:03]Keep last",
        "[00:02.2]Only matching source",
        &[0, 1],
    );
    assert_eq!(
        result["text"],
        "[00:01]Keep no match\n[00:02.200]Only matching source\n[00:03]Keep last"
    );
    assert_eq!(result["replaced_count"], 1);
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
}

#[test]
fn untimed_invalid_and_unaligned_selections_fail_explicitly() {
    let app = Application::new(Some(directory())).unwrap();
    for (target, source, indices, code) in [
        ("[00:01]A\n[00:02]B", "[00:01]X", vec![], "lyrics_selection"),
        (
            "[00:01]A\n[00:02]B",
            "[00:01]X",
            vec![99],
            "lyrics_selection",
        ),
        ("Untimed A", "[00:01]X", vec![0], "lyrics_alignment"),
        ("[00:01]A", "Untimed X", vec![0], "lyrics_alignment"),
        (
            "[00:01]A\n[00:02]B",
            "[00:03]X",
            vec![0],
            "lyrics_alignment",
        ),
        (
            "[offset:1]\n[offset:2]\n[00:01]A",
            "[00:01]X",
            vec![0],
            "lyrics_offset",
        ),
        ("[00:99]A", "[00:01]X", vec![0], "lyrics_time"),
    ] {
        let result = response(
            &app,
            "lyrics_replace_lines",
            json!({"target":target,"source":source,"selected_indices":indices}),
        );
        assert_eq!(result["ok"], false, "{result}");
        assert_eq!(result["error"]["code"], code, "{result}");
    }
    let result = call(
        &app,
        "lyrics_timeline",
        json!({"text":"Only untimed lyrics\nAnother line"}),
    );
    assert_eq!(result["synchronized"], false);
}

#[test]
fn untimed_source_rows_are_reported_and_never_assigned_by_row_number() {
    let app = Application::new(Some(directory())).unwrap();
    let result = replace(
        &app,
        "[00:01]Replace\n[00:02]Keep",
        "Untimed source must not be guessed\n[00:01.25]Aligned source",
        &[0],
    );
    assert_eq!(result["text"], "[00:01.250]Aligned source\n[00:02]Keep");
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
}

#[test]
fn final_open_range_bom_and_spaced_multi_tags_have_defined_behavior() {
    let app = Application::new(Some(directory())).unwrap();
    let result = replace(
        &app,
        "\u{feff}[offset:100]\r\n[00:01]A\r\n[00:02]Last",
        "[offset:0]\n[00:02]New ending\n[00:03]Additional ending",
        &[1],
    );
    assert_eq!(
        result["text"],
        "\u{feff}[offset:100]\r\n[00:01]A\r\n[00:02.100]New ending\r\n[00:03.100]Additional ending"
    );
    assert_eq!(result["warnings"].as_array().unwrap().len(), 1);
    let result = call(
        &app,
        "lyrics_timeline",
        json!({"text":"[00:01] [00:02]Repeated"}),
    );
    assert_eq!(result["lines"].as_array().unwrap().len(), 2);
    assert_eq!(result["lines"][0]["text"], "Repeated");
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
fn saved(result: &Value) {
    assert_eq!(result["failed"], json!([]), "{result}");
    assert_eq!(result["uncertain"], json!([]), "{result}");
    assert_eq!(result["succeeded"].as_array().unwrap().len(), 1, "{result}");
}
fn candidate() -> Value {
    json!({"provider":"netease","id":"offline-no-fetch","title":"Song (Instrumental)","artists":["Artist"],"album":"Album","year":null,"track":null,"cover_url":null,"lyrics":null,"translated_lyrics":null,"url":null})
}

#[test]
#[ignore = "Requires native TagLib DLL; generated WAV only, no network"]
fn reviewed_lyrics_override_only_this_field_without_remerging_or_network_fetch() {
    let root = directory();
    let audio = root.join("Song (Instrumental).wav");
    wav(&audio);
    let app = Application::new(Some(root.join("data"))).unwrap();
    saved(&call(
        &app,
        "save",
        json!({"paths":[audio],"updates":{"TITLE":["Keep title"],"LYRICS":["Original local lyrics"]}}),
    ));
    let reviewed = "[00:01.000]Reviewed original\n[00:01.000]已复核译文";
    for (mode, enabled, expected_embedded, expected_sidecar) in [
        ("both", true, reviewed, Some(reviewed)),
        ("file", true, reviewed, Some("File only reviewed")),
        ("tag", true, "Tag only reviewed", Some("File only reviewed")),
        (
            "both",
            false,
            "Tag only reviewed",
            Some("File only reviewed"),
        ),
    ] {
        let text = match mode {
            "file" => "File only reviewed",
            "tag" => "Tag only reviewed",
            _ => reviewed,
        };
        let result = call(
            &app,
            "batch_apply",
            json!({"matches":[{"path":audio,"candidate":candidate(),"reviewed_lyrics":text}],"field_options":{"TITLE":{"enabled":true,"write_mode":"tag","overwrite":false},"LYRICS":{"enabled":enabled,"write_mode":mode,"overwrite":false}},"lyric_translation_mode":"interleave","skip_instrumental_lyrics":true}),
        );
        saved(&result);
        let state = call(&app, "read", json!({"path":audio}));
        assert_eq!(state["tags"]["TITLE"], json!(["Keep title"]));
        assert_eq!(state["tags"]["LYRICS"], json!([expected_embedded]));
        if let Some(expected) = expected_sidecar {
            assert_eq!(
                fs::read_to_string(audio.with_extension("lrc")).unwrap(),
                expected
            );
        }
    }
    // A non-reviewed match still follows fill-only, including a candidate with
    // usable lyrics and no automatic instrumental skip marker.
    let mut unreviewed = candidate();
    unreviewed["title"] = json!("Plain Song");
    unreviewed["lyrics"] = json!("Online text must not replace the nonempty local field");
    let result = call(
        &app,
        "batch_apply",
        json!({"matches":[{"path":audio,"candidate":unreviewed}],"field_options":{"LYRICS":{"enabled":true,"write_mode":"tag","overwrite":false}},"skip_instrumental_lyrics":true}),
    );
    saved(&result);
    assert_eq!(
        call(&app, "read", json!({"path":audio}))["tags"]["LYRICS"],
        json!(["Tag only reviewed"])
    );
    // Explicitly clearing the reviewed string is an intentional local edit.
    let result = call(
        &app,
        "batch_apply",
        json!({"matches":[{"path":audio,"candidate":candidate(),"reviewed_lyrics":""}],"field_options":{"LYRICS":{"enabled":true,"write_mode":"both","overwrite":false}}}),
    );
    saved(&result);
    assert!(
        call(&app, "read", json!({"path":audio}))["tags"]
            .get("LYRICS")
            .is_none()
    );
    // Clearing the embedded lyric is explicit. It must never truncate the
    // independent file saved during the earlier file-only operation.
    assert_eq!(
        fs::read(audio.with_extension("lrc")).unwrap(),
        b"File only reviewed"
    );
}
