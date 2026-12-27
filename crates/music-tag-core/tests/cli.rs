use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Fixture {
    temp: PathBuf,
    directory: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let directory = temp.join(format!(
            "music-tag-cli-test-{}",
            music_tag_core::unique_id()
        ));
        fs::create_dir(&directory).unwrap();
        Self { temp, directory }
    }

    fn data(&self) -> PathBuf {
        self.directory.join("state")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut process = Command::new(env!("CARGO_BIN_EXE_music-tag-cli"));
        process
            .current_dir(&self.directory)
            .arg("--data-dir")
            .arg(self.data())
            .args(args);
        process
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn input(&self, args: &[&str], input: &str) -> Output {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.directory.parent() == Some(self.temp.as_path()) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }
}

fn response(output: Output, code: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn help_and_schema_work_before_creating_state() {
    let fixture = Fixture::new();
    let output = fixture.output(&["--help"]);
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("music-tag-cli schema"));
    assert!(help.contains("match preview"));
    let schema = response(fixture.output(&["schema"]), 0);
    assert_eq!(schema["schema_version"], 1);
    let operations: HashSet<_> = schema["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["operation"].as_str().unwrap())
        .collect();
    let core_operations = [
        "info",
        "pending_moves",
        "scan",
        "read",
        "save",
        "history",
        "undo",
        "rename_preview",
        "rename_apply",
        "filename_tags_preview",
        "tags_transform_preview",
        "tags_apply",
        "organize_preview",
        "organize_apply",
        "filename_transform_preview",
        "tags_redecode_preview",
        "text_encodings",
        "text_redecode",
        "settings_get",
        "settings_save",
        "recycle",
        "check_update",
        "search",
        "fetch_details",
        "source_merge_preview",
        "online_preview",
        "batch_match",
        "batch_apply",
        "cover_import",
        "cover_download",
        "cover_export",
        "cover_resize",
        "lyrics_transform",
        "lyrics_timeline",
        "lyrics_replace_lines",
        "lyrics_merge",
        "lyrics_import",
        "lyrics_export",
        "migration_import",
    ];
    for operation in core_operations.into_iter().chain([
        "review_open",
        "playback_seek",
        "list_selected",
        "task_cancel",
        "desktop_instances",
    ]) {
        assert!(operations.contains(operation), "schema omitted {operation}");
    }
    let review = response(fixture.output(&["schema", "review", "open"]), 0);
    let command = &review["commands"][0];
    assert_eq!(command["operation"], "review_open");
    assert!(
        command["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|arg| arg["flag"] == "--preview")
    );
    assert!(!fixture.data().exists());
}

#[test]
fn legacy_json_stdin_and_request_file_keep_the_original_envelope() {
    let fixture = Fixture::new();
    let result = response(fixture.input(&[], r#"{"command":"info"}"#), 0);
    assert_eq!(result["ok"], true);
    assert_eq!(result["data"]["abi_version"], 1);
    assert!(result.get("status").is_none());
    assert!(result.get("version").is_none());
    fs::write(
        fixture.directory.join("request.json"),
        r#"{"command":"text_encodings"}"#,
    )
    .unwrap();
    let result = response(fixture.output(&["--request", "request.json"]), 0);
    assert_eq!(result["ok"], true);
    assert!(result["data"]["encodings"].is_array());
    let result = response(fixture.input(&[], r#"{"command":"unknown"}"#), 1);
    assert_eq!(result["error"]["code"], "unknown_command");
}

#[test]
fn headless_works_without_desktop_and_reports_invalid_arguments() {
    let fixture = Fixture::new();
    let result = response(
        fixture.input(
            &[
                "--mode",
                "headless",
                "lyrics",
                "transform",
                "--operation",
                "shift",
                "--offset-ms",
                "500",
                "--input",
                "-",
            ],
            r#"{"text":"[00:01.000]Song","offset_ms":1}"#,
        ),
        0,
    );
    assert_eq!(result["mode"], "headless");
    assert_eq!(result["status"], "success");
    assert_eq!(result["data"]["text"], "[00:01.500]Song");
    let result = response(
        fixture.output(&["--mode", "headless", "list", "selected"]),
        4,
    );
    assert_eq!(result["error"]["code"], "desktop_required");
    let bad_arguments: [&[&str]; 3] = [
        &["misspelt"],
        &["tags", "set", "song.flac", "--set", "TITLE"],
        &["review", "replace", "--lines", "3,wrong"],
    ];
    for arguments in bad_arguments {
        let result = response(fixture.output(arguments), 2);
        assert_eq!(result["error"]["code"], "usage");
    }
}

#[test]
fn cancelling_a_task_blocks_future_commands_in_separate_processes() {
    let fixture = Fixture::new();
    let started = response(fixture.output(&["--mode", "headless", "task", "begin"]), 0);
    let id = started["data"]["task_id"].as_str().unwrap();
    assert_eq!(started["data"]["state"], "active");
    response(fixture.output(&["--task", id, "info"]), 0);
    let stopped = response(fixture.output(&["task", "cancel", id]), 0);
    assert_eq!(stopped["data"]["state"], "stopped");
    let status = response(fixture.output(&["task", "status", id]), 0);
    assert_eq!(status["data"]["state"], "stopped");
    let blocked = response(
        fixture.output(&[
            "--task",
            id,
            "lyrics",
            "export",
            "cancelled.lrc",
            "--text",
            "Song",
        ]),
        130,
    );
    assert_eq!(blocked["status"], "cancelled");
    assert_eq!(blocked["error"]["code"], "task_stopped");
    assert!(!fixture.directory.join("cancelled.lrc").exists());
    response(fixture.output(&["--mode", "headless", "info"]), 0);
}

#[test]
#[ignore = "Requires the built native TagLib bridge"]
fn headless_tag_preview_and_apply_report_partial_results_on_audio_copies() {
    let fixture = Fixture::new();
    let filename = "编曲 示例.wav";
    let path = fixture.directory.join(filename);
    let mut source = Vec::new();
    let samples: Vec<u8> = (0..3200).map(|index| ((index * 17) % 251) as u8).collect();
    source.extend(b"RIFF");
    source.extend((36 + samples.len() as u32).to_le_bytes());
    source.extend(b"WAVEfmt ");
    source.extend(16u32.to_le_bytes());
    source.extend(1u16.to_le_bytes());
    source.extend(1u16.to_le_bytes());
    source.extend(8000u32.to_le_bytes());
    source.extend(16000u32.to_le_bytes());
    source.extend(2u16.to_le_bytes());
    source.extend(16u16.to_le_bytes());
    source.extend(b"data");
    source.extend((samples.len() as u32).to_le_bytes());
    source.extend(samples);
    fs::write(&path, &source).unwrap();

    let preview = response(
        fixture.output(&[
            "--mode",
            "headless",
            "tags",
            "from-filename",
            filename,
            "--pattern",
            "{title}",
        ]),
        0,
    );
    assert_eq!(preview["status"], "success");
    assert_eq!(preview["data"][0]["updates"]["TITLE"], json!(["编曲 示例"]));
    assert_eq!(fs::read(&path).unwrap(), source);
    let args = json!({
        "items": [
            preview["data"][0],
            {"path": "missing.wav", "updates": {"TITLE":["Missing"]}}
        ]
    });
    fs::write(fixture.directory.join("updates.json"), args.to_string()).unwrap();
    let incomplete = response(
        fixture.output(&[
            "--mode",
            "headless",
            "tags",
            "apply",
            "--input",
            "updates.json",
        ]),
        4,
    );
    assert_eq!(incomplete["error"]["code"], "stale_preview");
    assert_eq!(fs::read(&path).unwrap(), source);
    // Disappearing after a valid preview must not prevent independent rows from saving.
    let missing = fixture.directory.join("missing.wav");
    fs::write(&missing, &source).unwrap();
    let missing_plan = response(
        fixture.output(&[
            "--mode",
            "headless",
            "tags",
            "from-filename",
            "missing.wav",
            "--pattern",
            "{title}",
        ]),
        0,
    );
    let complete = json!({"items":[preview["data"][0],missing_plan["data"][0]]});
    fs::write(fixture.directory.join("updates.json"), complete.to_string()).unwrap();
    fs::remove_file(missing).unwrap();
    let applied = response(
        fixture.output(&[
            "--mode",
            "headless",
            "tags",
            "apply",
            "--input",
            "updates.json",
        ]),
        3,
    );
    assert_eq!(applied["status"], "partial");
    assert_eq!(applied["data"]["summary"]["succeeded"], 1);
    assert_eq!(applied["data"]["summary"]["failed"], 1);
    assert_eq!(applied["data"]["summary"]["unreported"], 0);
    assert_eq!(applied["data"]["uncertain"], json!([]));
    let stale = response(
        fixture.output(&[
            "--mode=headless",
            "tags",
            "apply",
            "--input",
            "updates.json",
        ]),
        1,
    );
    assert_eq!(stale["data"]["summary"]["failed"], 2);
    assert_eq!(stale["data"]["failed"][0]["code"], "file_changed");
    assert_eq!(stale["data"]["summary"]["written"], 0);

    let read = response(
        fixture.output(&["--mode", "headless", "tags", "read", filename]),
        0,
    );
    assert_eq!(read["data"]["tags"]["TITLE"], json!(["编曲 示例"]));
    response(
        fixture.output(&["--mode", "headless", "tags", "undo", filename]),
        0,
    );
    assert_eq!(fs::read(&path).unwrap(), source);
}

#[test]
#[ignore = "Requires the built native TagLib bridge and its upstream audio fixtures"]
fn headless_original_id3_redecode_repairs_a_lost_title_and_preserves_other_tags() {
    let fixture = Fixture::new();
    let filename = "原始标签.mp3";
    let path = fixture.directory.join(filename);
    let upstream = PathBuf::from(std::env::var_os("MUSIC_TAG_TAGLIB_FIXTURES").unwrap());
    let mp3 = fs::read(upstream.join("lame_cbr.mp3")).unwrap();
    let payload_start = if mp3.starts_with(b"ID3") {
        10 + mp3[6..10]
            .iter()
            .fold(0, |size, byte| (size << 7) | usize::from(*byte))
    } else {
        0
    };
    let syncsafe = |size: usize| [21, 14, 7, 0].map(|shift| ((size >> shift) & 127) as u8);
    let mut frames = Vec::new();
    let fields: [(&[u8; 4], &[u8]); 2] = [
        (b"TIT2", b"\x03\xc6\xf4\xba\xbd"), // GB18030 bytes falsely declared as UTF-8.
        (b"TPE1", b"\x03Keep artist"),
    ];
    for (id, payload) in fields {
        frames.extend(id);
        frames.extend(syncsafe(payload.len()));
        frames.extend([0, 0]);
        frames.extend(payload);
    }
    let mut damaged = b"ID3\x04\x00\x00".to_vec();
    damaged.extend(syncsafe(frames.len()));
    damaged.extend(frames);
    damaged.extend_from_slice(&mp3[payload_start..]);
    fs::write(&path, &damaged).unwrap();

    let before = response(
        fixture.output(&["--mode", "headless", "tags", "read", filename]),
        0,
    );
    assert_ne!(before["data"]["tags"]["TITLE"], json!(["启航"]));
    assert_eq!(before["data"]["tags"]["ARTIST"], json!(["Keep artist"]));

    let preview = response(
        fixture.output(&[
            "--mode",
            "headless",
            "tags",
            "redecode",
            filename,
            "--field",
            "TITLE",
            "--original-bytes",
            "--to-encoding",
            "gb18030",
        ]),
        0,
    );
    assert_eq!(preview["data"][0]["updates"], json!({"TITLE": ["启航"]}));
    assert!(preview["data"][0]["source_version"].is_string());
    assert_eq!(fs::read(&path).unwrap(), damaged);

    let plan = json!({"items": preview["data"]});
    let saved = response(
        fixture.input(
            &["--mode", "headless", "tags", "apply", "--input", "-"],
            &plan.to_string(),
        ),
        0,
    );
    assert_eq!(saved["data"]["summary"]["succeeded"], 1);
    let after = response(
        fixture.output(&["--mode", "headless", "tags", "read", filename]),
        0,
    );
    assert_eq!(after["data"]["tags"]["TITLE"], json!(["启航"]));
    assert_eq!(after["data"]["tags"]["ARTIST"], json!(["Keep artist"]));
}
