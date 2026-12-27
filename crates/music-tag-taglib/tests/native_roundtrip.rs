//! Run with MUSIC_TAG_NATIVE_PATH pointing to the built shared library:
//! cargo test -p music-tag-taglib --test native_roundtrip -- --ignored

#![cfg(any(windows, target_os = "linux"))]

use music_tag_taglib::{
    read, read_original_id3_text, read_summary, write, OriginalId3Source, Picture,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct Fixture {
    directory: PathBuf,
    path: PathBuf,
}

impl Fixture {
    fn wav() -> Self {
        Self::new("标签保真_🎵.wav", &wav_fixture())
    }

    fn new(name: &str, bytes: &[u8]) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "music-tag-native-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(name);
        std::fs::write(&path, bytes).unwrap();
        Self { directory, path }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn syncsafe(value: usize) -> [u8; 4] {
    [
        ((value >> 21) & 127) as u8,
        ((value >> 14) & 127) as u8,
        ((value >> 7) & 127) as u8,
        (value & 127) as u8,
    ]
}

fn append_chunk(output: &mut Vec<u8>, name: &[u8; 4], bytes: &[u8]) {
    output.extend_from_slice(name);
    output.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    output.extend_from_slice(bytes);
    if !bytes.len().is_multiple_of(2) {
        output.push(0);
    }
}

fn wav_fixture() -> Vec<u8> {
    let mut result = b"RIFF\0\0\0\0WAVE".to_vec();
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes()); // PCM
    fmt.extend_from_slice(&1u16.to_le_bytes()); // mono
    fmt.extend_from_slice(&8000u32.to_le_bytes());
    fmt.extend_from_slice(&16000u32.to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());
    append_chunk(&mut result, b"fmt ", &fmt);
    append_chunk(&mut result, b"JUNK", b"preserve unrelated RIFF chunk");
    let private_data = b"music-tag.fixture\0\x00\x01\x02private opaque bytes";
    let mut frame = b"PRIV".to_vec();
    frame.extend_from_slice(&syncsafe(private_data.len()));
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(private_data);
    let mut id3 = b"ID3\x04\0\0".to_vec();
    id3.extend_from_slice(&syncsafe(frame.len()));
    id3.extend_from_slice(&frame);
    append_chunk(&mut result, b"ID3 ", &id3);
    let audio: Vec<u8> = (0..16000).map(|index| (index % 251) as u8).collect();
    append_chunk(&mut result, b"data", &audio);
    let size = (result.len() - 8) as u32;
    result[4..8].copy_from_slice(&size.to_le_bytes());
    result
}

fn riff_chunk(path: &std::path::Path, key: &[u8; 4]) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).unwrap();
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        if offset + 8 + size > bytes.len() {
            return None;
        }
        if bytes[offset..offset + 4].eq_ignore_ascii_case(key) {
            return Some(bytes[offset + 8..offset + 8 + size].to_vec());
        }
        offset += 8 + size + size % 2;
    }
    None
}

fn edits(items: &[(&str, Option<&[&str]>)]) -> BTreeMap<String, Option<Vec<String>>> {
    items
        .iter()
        .map(|(key, values)| {
            (
                (*key).to_owned(),
                values.map(|values| values.iter().map(|value| (*value).to_owned()).collect()),
            )
        })
        .collect()
}

fn cover(kind: u32, description: &str) -> Picture {
    // A valid 1x1 PNG. Cover handling must preserve bytes without decoding.
    Picture {
        mime_type: "image/png".into(),
        picture_type: kind,
        description: description.into(),
        data: vec![
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 4, 0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31,
            0, 3, 3, 2, 0, 239, 163, 223, 0, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
        ],
    }
}

#[test]
#[ignore = "requires the native TagLib bridge; see module documentation"]
fn unicode_wav_preserves_audio_unknown_frames_and_unedited_metadata() {
    let fixture = Fixture::wav();
    let audio = riff_chunk(&fixture.path, b"data").unwrap();
    let junk = riff_chunk(&fixture.path, b"JUNK").unwrap();
    let initial = read(&fixture.path).unwrap();
    assert_eq!(initial.sample_rate, 8000);
    assert_eq!(initial.bits_per_sample, 16);
    assert_eq!(initial.channels, 1);
    assert_eq!(initial.duration_ms, 1000);
    assert_eq!(initial.bitrate, 128);

    write(
        &fixture.path,
        &edits(&[
            ("TITLE", Some(&["原始标题"])),
            ("ARTIST", Some(&["Alice", "歌手二"])),
            ("ALBUM", Some(&["Keep this album"])),
            ("COMMENT", Some(&["Delete this"])),
        ]),
        Some(&[cover(3, "正面"), cover(4, "背面")]),
        false,
        4,
    )
    .unwrap();
    let first = read(&fixture.path).unwrap();
    assert_eq!(first.tags["ARTIST"], ["Alice", "歌手二"]);
    assert_eq!(first.pictures.len(), 2);
    let summary = read_summary(&fixture.path).unwrap();
    assert_eq!(summary.audio.tags, first.tags);
    assert_eq!(summary.audio.path, fixture.path.to_str().unwrap());
    assert!(summary.has_picture);
    assert!(summary.audio.pictures.is_empty());

    write(
        &fixture.path,
        &edits(&[("TITLE", Some(&["Only change title"])), ("COMMENT", None)]),
        None,
        false,
        4,
    )
    .unwrap();
    let changed = read(&fixture.path).unwrap();
    assert_eq!(changed.tags["TITLE"], ["Only change title"]);
    assert_eq!(changed.tags["ALBUM"], ["Keep this album"]);
    assert_eq!(changed.tags["ARTIST"], first.tags["ARTIST"]);
    assert!(!changed.tags.contains_key("COMMENT"));
    assert_eq!(changed.pictures.len(), 2);
    for (index, picture) in changed.pictures.iter().enumerate() {
        assert_eq!(picture.picture_type, 3 + index as u32);
        assert_eq!(picture.data, first.pictures[index].data);
        assert_eq!(picture.description, first.pictures[index].description);
    }
    assert_eq!(riff_chunk(&fixture.path, b"data").unwrap(), audio);
    assert_eq!(riff_chunk(&fixture.path, b"JUNK").unwrap(), junk);
    let id3 = riff_chunk(&fixture.path, b"ID3 ").unwrap();
    assert_eq!(id3[3], 4);
    assert!(id3
        .windows(b"private opaque bytes".len())
        .any(|w| w == b"private opaque bytes"));

    write(&fixture.path, &BTreeMap::new(), None, true, 4).unwrap();
    let cleared = read(&fixture.path).unwrap();
    assert!(cleared.tags.is_empty(), "{:?}", cleared.tags);
    assert!(cleared.pictures.is_empty());
    assert_eq!(riff_chunk(&fixture.path, b"data").unwrap(), audio);
    assert_eq!(riff_chunk(&fixture.path, b"JUNK").unwrap(), junk);
    if let Some(id3) = riff_chunk(&fixture.path, b"ID3 ") {
        assert!(!id3.windows(4).any(|w| w == b"PRIV"));
    }
}

#[test]
#[ignore = "requires the native TagLib bridge; see module documentation"]
fn id3_version_selection_and_cover_removal_roundtrip() {
    let fixture = Fixture::wav();
    for version in [3u32, 4] {
        write(
            &fixture.path,
            &edits(&[
                ("TITLE", Some(&["中文 / Unicode 🎵"])),
                ("LYRICS", Some(&["[00:01.00]歌词"])),
            ]),
            Some(&[cover(3, "封面 🎵")]),
            false,
            version,
        )
        .unwrap();
        let result = read(&fixture.path).unwrap();
        assert_eq!(result.tags["TITLE"], ["中文 / Unicode 🎵"]);
        assert_eq!(result.tags["LYRICS"], ["[00:01.00]歌词"]);
        assert_eq!(result.pictures[0].description, "封面 🎵");
        assert_eq!(
            riff_chunk(&fixture.path, b"ID3 ").unwrap()[3],
            version as u8
        );
    }
    write(&fixture.path, &BTreeMap::new(), Some(&[]), false, 4).unwrap();
    let result = read(&fixture.path).unwrap();
    assert!(result.pictures.is_empty());
    assert_eq!(result.tags["TITLE"], ["中文 / Unicode 🎵"]);
}

#[test]
#[ignore = "requires the native TagLib bridge; see module documentation"]
fn invalid_audio_returns_error_without_touching_file() {
    let fixture = Fixture::wav();
    let garbage = b"This is not an audio file";
    std::fs::write(&fixture.path, garbage).unwrap();
    assert!(read(&fixture.path).is_err());
    assert!(write(
        &fixture.path,
        &edits(&[("TITLE", Some(&["title"]))]),
        None,
        false,
        4
    )
    .is_err());
    assert_eq!(std::fs::read(&fixture.path).unwrap(), garbage);
}

#[test]
#[ignore = "requires the native TagLib bridge; see module documentation"]
fn tak_apev2_roundtrip_keeps_the_encoded_audio_byte_for_byte() {
    let original = include_bytes!("fixtures/synthetic.tak");
    let fixture = Fixture::new("声道样本.tak", original);
    let plain = read(&fixture.path).unwrap();
    assert_eq!(plain.format, "TAK");
    assert_eq!(
        (
            plain.duration_ms,
            plain.sample_rate,
            plain.bits_per_sample,
            plain.channels
        ),
        (100, 44100, 16, 2)
    );
    assert!(plain.tags.is_empty());
    assert!(plain.tag_formats.is_empty());

    let picture = cover(3, "封面");
    write(
        &fixture.path,
        &edits(&[("TITLE", Some(&["起航"])), ("ARTIST", Some(&["甲", "乙"]))]),
        Some(std::slice::from_ref(&picture)),
        false,
        4,
    )
    .unwrap();
    let tagged = read_summary(&fixture.path).unwrap();
    assert_eq!(tagged.audio.tag_formats, ["APEv2"]);
    assert_eq!(tagged.audio.tags["ARTIST"], ["甲", "乙"]);
    assert!(tagged.has_picture);
    assert!(std::fs::read(&fixture.path).unwrap().starts_with(original));

    write(&fixture.path, &edits(&[("TITLE", None)]), None, false, 4).unwrap();
    let changed = read(&fixture.path).unwrap();
    assert!(!changed.tags.contains_key("TITLE"));
    assert_eq!(changed.tags["ARTIST"], tagged.audio.tags["ARTIST"]);
    assert_eq!(changed.pictures.len(), 1);
    assert_eq!(changed.pictures[0].mime_type, picture.mime_type);
    assert_eq!(changed.pictures[0].data, picture.data);

    write(&fixture.path, &BTreeMap::new(), None, true, 4).unwrap();
    assert!(read(&fixture.path).unwrap().tags.is_empty());
    assert_eq!(std::fs::read(&fixture.path).unwrap(), original);
}

#[test]
#[ignore = "requires the native TagLib bridge; see module documentation"]
fn tak_does_not_accept_renamed_audio_or_a_truncated_last_frame() {
    let fake = Fixture::new("sound.tak", &wav_fixture());
    assert!(read(&fake.path).unwrap_err().contains("signature"));
    let complete = include_bytes!("fixtures/synthetic.tak");
    let truncated = Fixture::new("truncated.tak", &complete[..complete.len() - 8]);
    assert!(read(&truncated.path)
        .unwrap_err()
        .contains("Truncated TAK audio stream"));
}

#[test]
#[ignore = "requires the native bridge and MUSIC_TAG_TAGLIB_FIXTURES pointing at TagLib tests/data"]
fn original_text_recovers_an_invalid_utf8_id3_frame_from_a_real_mp3() {
    let source = PathBuf::from(std::env::var_os("MUSIC_TAG_TAGLIB_FIXTURES").unwrap());
    let mp3 = std::fs::read(source.join("lame_cbr.mp3")).unwrap();
    let payload = if mp3.starts_with(b"ID3") {
        let tag_length = mp3[6..10]
            .iter()
            .fold(0usize, |length, byte| (length << 7) | usize::from(*byte));
        &mp3[10 + tag_length..]
    } else {
        &mp3[..]
    };
    let damaged_title = [3, 0xc6, 0xf4, 0xba, 0xbd];
    let mut frame = b"TIT2".to_vec();
    frame.extend(syncsafe(damaged_title.len()));
    frame.extend([0, 0]);
    frame.extend(damaged_title);
    let mut tagged_mp3 = b"ID3\x04\x00\x00".to_vec();
    tagged_mp3.extend(syncsafe(frame.len()));
    tagged_mp3.extend(frame);
    tagged_mp3.extend(payload);

    let fixture = Fixture::new("原始标题.mp3", &tagged_mp3);
    let ordinary = read(&fixture.path).unwrap();
    assert!(ordinary.tag_formats.contains(&"ID3v2.4".to_owned()));
    assert!(ordinary
        .tags
        .get("TITLE")
        .is_none_or(|values| values.iter().all(String::is_empty)));
    let original = read_original_id3_text(&fixture.path).unwrap();
    assert_eq!(original.source, OriginalId3Source::Id3v24);
    assert_eq!(original.fields["TITLE"], vec![damaged_title[1..].to_vec()]);
}

#[test]
#[ignore = "requires the native bridge and MUSIC_TAG_TAGLIB_FIXTURES pointing at TagLib tests/data"]
fn official_taglib_formats_roundtrip() {
    let source = PathBuf::from(std::env::var_os("MUSIC_TAG_TAGLIB_FIXTURES").expect(
        "Set MUSIC_TAG_TAGLIB_FIXTURES to the official TagLib source tests/data directory",
    ));
    for name in [
        "lame_cbr.mp3",
        "compressed_id3_frame.mp3",
        "empty1s.aac",
        "no-tags.flac",
        "empty.ogg",
        "correctness_gain_silent_output.opus",
        "no-tags.m4a",
        "mac-399.ape",
        "click.wv",
        "click.mpc",
        "silence-1.wma",
        "empty10ms.dsf",
        "empty10ms.dff",
        "empty.tta",
        "empty.aiff",
        "empty.wav",
    ] {
        println!("Roundtrip {name}");
        let mut fixture = Fixture::wav();
        std::fs::remove_file(&fixture.path).unwrap();
        fixture.path = fixture.directory.join(format!("格式_🎵_{name}"));
        std::fs::copy(source.join(name), &fixture.path).unwrap();
        let before = read(&fixture.path).unwrap_or_else(|e| panic!("{name} read: {e}"));
        if name == "compressed_id3_frame.mp3" {
            // This upstream regression fixture contains a compressed ID3 tag
            // without MPEG audio frames; ensure the zlib-backed cover decoded.
            assert!(
                !before.pictures.is_empty(),
                "compressed ID3 art was not decoded"
            );
        } else if name != "empty1s.aac" {
            assert!(before.sample_rate > 0, "{name}: no sample rate");
        }
        write(
            &fixture.path,
            &edits(&[
                ("TITLE", Some(&["标题 🎵"])),
                ("ALBUM", Some(&["保留的专辑"])),
            ]),
            Some(&[cover(3, "front"), cover(4, "back")]),
            false,
            4,
        )
        .unwrap_or_else(|e| panic!("{name} first save: {e}"));
        let first = read(&fixture.path).unwrap();
        assert_eq!(first.tags["TITLE"], ["标题 🎵"], "{name}");
        assert_eq!(first.pictures.len(), 2, "{name}");
        for (key, values) in &before.tags {
            if key != "TITLE" && key != "ALBUM" {
                assert_eq!(first.tags.get(key), Some(values), "{name}: unedited {key}");
            }
        }
        write(
            &fixture.path,
            &edits(&[("TITLE", Some(&["changed"]))]),
            None,
            false,
            4,
        )
        .unwrap_or_else(|e| panic!("{name} second save: {e}"));
        let after = read(&fixture.path).unwrap();
        assert_eq!(after.tags["TITLE"], ["changed"], "{name}");
        assert_eq!(after.tags["ALBUM"], ["保留的专辑"], "{name}");
        assert_eq!(after.pictures.len(), first.pictures.len(), "{name}");
        for (left, right) in after.pictures.iter().zip(first.pictures.iter()) {
            assert_eq!(left.data, right.data, "{name}");
        }
        assert_eq!(after.sample_rate, before.sample_rate, "{name}");
        assert_eq!(after.channels, before.channels, "{name}");
        assert_eq!(after.duration_ms, before.duration_ms, "{name}");
        write(&fixture.path, &BTreeMap::new(), None, true, 4)
            .unwrap_or_else(|e| panic!("{name} clear: {e}"));
        let cleared = read(&fixture.path).unwrap();
        assert!(cleared.tags.is_empty(), "{name}: {:?}", cleared.tags);
        assert!(cleared.pictures.is_empty(), "{name}");
    }
}
