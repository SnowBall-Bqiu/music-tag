//! Explicit opt-in regression against copies of user-authorized local fixtures.
//! MUSIC_TAG_USER_FIXTURES points at the read-only source folder. No network or
//! recycle-bin command is used; all writes stay under workspace .build.
use music_tag_core::Application;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

fn hash_reader(mut input: impl Read) -> String {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let length = input.read(&mut buffer).unwrap();
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    format!("{:x}", hash.finalize())
}

fn hash(path: &Path) -> String {
    hash_reader(fs::File::open(path).unwrap())
}

fn flac_frames_hash(path: &Path) -> String {
    let mut file = fs::File::open(path).unwrap();
    let mut signature = [0; 4];
    file.read_exact(&mut signature).unwrap();
    assert_eq!(&signature, b"fLaC", "{}", path.display());
    loop {
        let mut block = [0; 4];
        file.read_exact(&mut block).unwrap();
        let size = u32::from_be_bytes([0, block[1], block[2], block[3]]);
        file.seek(SeekFrom::Current(i64::from(size))).unwrap();
        if block[0] & 0x80 != 0 {
            break;
        }
    }
    hash_reader(file)
}

fn call(app: &Application, command: &str, args: Value) -> Value {
    let response: Value = serde_json::from_str(
        &app.execute_json(&json!({"command": command, "args": args}).to_string()),
    )
    .unwrap();
    assert_eq!(response["ok"], true, "command={command}: {response}");
    response["data"].clone()
}

fn properties(audio: &Value) -> Value {
    [
        "format",
        "duration_ms",
        "bitrate",
        "sample_rate",
        "channels",
        "bits_per_sample",
    ]
    .into_iter()
    .map(|key| (key.to_owned(), audio[key].clone()))
    .collect::<serde_json::Map<_, _>>()
    .into()
}

#[test]
#[ignore = "Requires native DLL and MUSIC_TAG_USER_FIXTURES with the four authorized FLAC samples"]
fn four_flac_copies_scan_save_undo_preserve_sources_and_audio() {
    let source = PathBuf::from(
        std::env::var_os("MUSIC_TAG_USER_FIXTURES")
            .expect("Set MUSIC_TAG_USER_FIXTURES to the explicitly authorized fixture directory"),
    );
    let mut sources: Vec<_> = fs::read_dir(&source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|v| v.eq_ignore_ascii_case("flac"))
        })
        .collect();
    sources.sort();
    assert_eq!(
        sources.len(),
        4,
        "This regression expects the four authorized FLAC samples"
    );
    let before: BTreeMap<_, _> = sources
        .iter()
        .map(|path| (path.clone(), hash(path)))
        .collect();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let run = workspace
        .join(".build/fixture-regressions")
        .join(music_tag_core::unique_id());
    let music = run.join("music");
    fs::create_dir_all(&music).unwrap();
    let app = Application::new(Some(run.join("application"))).unwrap();
    let mut copies = Vec::new();
    for path in &sources {
        let target = music.join(path.file_name().unwrap());
        fs::copy(path, &target).unwrap();
        assert_eq!(hash(&target), before[path]);
        copies.push(target);
    }
    for path in &copies {
        let scanned = call(&app, "scan", json!({"paths": [path], "recursive": true}));
        assert_eq!(
            scanned["files"].as_array().unwrap().len(),
            1,
            "single-file scan expanded: {scanned}"
        );
        assert_eq!(scanned["errors"], json!([]));
        assert!(
            scanned["files"][0]["path"]
                .as_str()
                .unwrap()
                .ends_with(path.file_name().unwrap().to_str().unwrap())
        );
    }
    let folder = call(&app, "scan", json!({"paths": [music], "recursive": true}));
    assert_eq!(folder["files"].as_array().unwrap().len(), 4);
    assert_eq!(folder["errors"], json!([]));
    let deduplicated = call(
        &app,
        "scan",
        json!({"paths": [music, music, copies[0]], "recursive": true}),
    );
    assert_eq!(deduplicated["files"].as_array().unwrap().len(), 4);
    let mut report = Vec::new();
    for (index, path) in copies.iter().enumerate() {
        let original = call(&app, "read", json!({"path": path}));
        let frames = flac_frames_hash(path);
        let title = format!("MusicTag regression 中文 🎵 {index}");
        let saved = call(
            &app,
            "save",
            json!({"paths": [path], "updates": {"TITLE": [title]}}),
        );
        assert_eq!(saved["failed"], json!([]), "{saved}");
        assert_eq!(saved["uncertain"], json!([]), "{saved}");
        assert_eq!(saved["succeeded"].as_array().unwrap().len(), 1);
        let edited = call(&app, "read", json!({"path": path}));
        assert_eq!(edited["tags"]["TITLE"], json!([title]));
        assert_eq!(
            properties(&edited),
            properties(&original),
            "audio properties changed for {}",
            path.display()
        );
        assert_eq!(flac_frames_hash(path), frames, "FLAC audio frames changed");
        assert_eq!(
            edited["pictures"], original["pictures"],
            "unedited pictures changed"
        );
        for (key, value) in original["tags"].as_object().unwrap() {
            if key != "TITLE" {
                assert_eq!(&edited["tags"][key], value, "unedited tag {key}");
            }
        }
        let restored = call(&app, "undo", json!({"path": path}));
        assert_eq!(properties(&restored), properties(&original));
        assert_eq!(restored["tags"], original["tags"]);
        assert_eq!(restored["pictures"], original["pictures"]);
        assert_eq!(
            hash(path),
            before[&sources[index]],
            "undo was not byte-exact"
        );
        report.push(json!({"file": path.file_name().unwrap().to_string_lossy(),
            "source_sha256": before[&sources[index]], "restored_sha256": hash(path),
            "audio_frames_sha256": frames, "properties": properties(&original),
            "save": saved, "undo_warnings": restored["warnings"]}));
    }
    for path in &sources {
        assert_eq!(hash(path), before[path], "source fixture changed");
    }
    fs::write(
        run.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    println!(
        "Copied-fixture regression report: {}",
        run.join("report.json").display()
    );
}

#[test]
#[ignore = "Requires native DLL and MUSIC_TAG_TAGLIB_FIXTURES pointing at official TagLib fixtures"]
fn mp4_video_handler_is_reported_and_filtered_without_hiding_audio() {
    let source = PathBuf::from(
        std::env::var_os("MUSIC_TAG_TAGLIB_FIXTURES")
            .expect("Set MUSIC_TAG_TAGLIB_FIXTURES to the official TagLib tests/data directory"),
    );
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let run = workspace
        .join(".build/fixture-regressions")
        .join(music_tag_core::unique_id());
    let music = run.join("music");
    fs::create_dir_all(&music).unwrap();
    let audio = music.join("audio.m4a");
    let video = music.join("video.mp4");
    fs::copy(source.join("no-tags.m4a"), &audio).unwrap();
    fs::copy(source.join("blank_video.m4v"), &video).unwrap();
    let audio_before = hash(&audio);
    let video_before = hash(&video);
    let app = Application::new(Some(run.join("application"))).unwrap();
    let scan = call(
        &app,
        "scan",
        json!({"paths": [music], "ignore_video": false}),
    );
    assert_eq!(scan["errors"], json!([]), "{scan}");
    assert_eq!(scan["files"].as_array().unwrap().len(), 2);
    assert_eq!(scan["filtered_video"], 0);
    let audio_row = scan["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "audio.m4a")
        .unwrap();
    let video_row = scan["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "video.mp4")
        .unwrap();
    assert_eq!(audio_row["is_video"], false);
    assert_eq!(video_row["is_video"], true);
    let filtered = call(
        &app,
        "scan",
        json!({"paths": [music], "ignore_video": true}),
    );
    assert_eq!(filtered["errors"], json!([]));
    assert_eq!(filtered["files"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["files"][0]["name"], "audio.m4a");
    assert_eq!(filtered["filtered_video"], 1);
    assert_eq!(hash(&audio), audio_before);
    assert_eq!(hash(&video), video_before);
}
