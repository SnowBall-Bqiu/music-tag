//! TagLib 2.x audio metadata through a dynamically loaded C ABI bridge.
//!
//! No native SDK is required to compile this crate. Deploy `music_tag_native.dll`
//! (Windows) or `libmusic_tag_native.so` (Linux) beside the executable, or set
//! `MUSIC_TAG_NATIVE_PATH` to the absolute library or directory path. Property names
//! use TagLib's uppercase portable property map, e.g. TITLE and ALBUMARTIST.
//! The bitrate is expressed in kb/s, sample rate in Hz, and unknown audio
//! properties are zero. Writes modify the supplied file; the application owns
//! backup, temporary-file replacement and recovery policy.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

mod picture_bytes;
pub use picture_bytes::with_compact_pictures;
mod raw_id3;
pub use raw_id3::{read_original_id3_text, OriginalId3Source, OriginalId3Text};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AudioFile {
    pub path: String,
    pub format: String,
    pub duration_ms: u64,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits_per_sample: u32,
    #[serde(default)]
    pub tag_formats: Vec<String>,
    /// Per-family text maps for mixed MPEG tags. Only present on full reads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tag_layers: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub tags: BTreeMap<String, Vec<String>>,
    pub pictures: Vec<Picture>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Picture {
    pub mime_type: String,
    pub picture_type: u32,
    pub description: String,
    #[serde(with = "picture_bytes")]
    pub data: Vec<u8>,
}

/// Lightweight list view. `audio.pictures` is empty; use `has_picture` for
/// presence and call `read` when the user opens the editor or requests a cover.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AudioSummary {
    pub audio: AudioFile,
    pub has_picture: bool,
    pub is_video: Option<bool>,
}

pub fn read_summary(path: &Path) -> Result<AudioSummary, String> {
    check_file(path)?;
    native::read_summary(path)
}

pub fn read(path: &Path) -> Result<AudioFile, String> {
    check_file(path)?;
    native::read(path)
}

/// Apply edits while preserving fields that are absent from `updates`.
/// `None` or an empty value vector deletes a property. `pictures: None`
/// preserves existing pictures; `Some(&[])` removes them. With `clear`, all
/// metadata exposed by TagLib is cleared before applying the supplied edits.
/// ID3v2 output version must be 3 or 4, including for non-ID3 formats.
pub fn write(
    path: &Path,
    updates: &BTreeMap<String, Option<Vec<String>>>,
    pictures: Option<&[Picture]>,
    clear: bool,
    id3v2_version: u32,
) -> Result<(), String> {
    write_with_layers(
        path,
        updates,
        pictures,
        clear,
        id3v2_version,
        LayerPolicy::Sync,
    )
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum LayerPolicy {
    #[default]
    Sync = 0,
    Primary = 1,
    RemoveLegacy = 2,
}

pub fn write_with_layers(
    path: &Path,
    updates: &BTreeMap<String, Option<Vec<String>>>,
    pictures: Option<&[Picture]>,
    clear: bool,
    id3v2_version: u32,
    layers: LayerPolicy,
) -> Result<(), String> {
    validate(updates, pictures, id3v2_version)?;
    check_file(path)?;
    native::write(path, updates, pictures, clear, id3v2_version, layers)
}

fn check_file(path: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| format!("Cannot access audio file {}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("Audio path is not a file: {}", path.display()));
    }
    Ok(())
}

fn validate(
    updates: &BTreeMap<String, Option<Vec<String>>>,
    pictures: Option<&[Picture]>,
    version: u32,
) -> Result<(), String> {
    if version != 3 && version != 4 {
        return Err("ID3v2 version must be 3 or 4".into());
    }
    for (key, values) in updates {
        if key.is_empty()
            || key != &key.to_uppercase()
            || key.chars().any(|c| c == '\0' || c.is_control())
        {
            return Err(format!("Invalid uppercase TagLib property name: {key:?}"));
        }
        if values
            .as_ref()
            .is_some_and(|values| values.iter().any(|value| value.contains('\0')))
        {
            return Err(format!("Metadata value for {key} contains a NUL character"));
        }
    }
    for picture in pictures.unwrap_or_default() {
        if picture.picture_type > 20 {
            return Err("Picture type must be an ID3 picture type from 0 to 20".into());
        }
        if picture.data.is_empty() || picture.data.len() > u32::MAX as usize {
            return Err("Cover art must contain 1 to 4294967295 image bytes".into());
        }
        if picture.mime_type.is_empty()
            || picture.mime_type.contains('\0')
            || picture.description.contains('\0')
        {
            return Err(
                "Cover MIME type must be nonempty and cover strings cannot contain NUL".into(),
            );
        }
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "linux")))]
mod native {
    use super::*;
    const UNSUPPORTED: &str = "The TagLib native bridge requires Windows or Linux";
    pub fn read(_: &Path) -> Result<AudioFile, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn read_summary(_: &Path) -> Result<AudioSummary, String> {
        Err(UNSUPPORTED.into())
    }
    pub fn write(
        _: &Path,
        _: &BTreeMap<String, Option<Vec<String>>>,
        _: Option<&[Picture]>,
        _: bool,
        _: u32,
        _: LayerPolicy,
    ) -> Result<(), String> {
        Err(UNSUPPORTED.into())
    }
}

#[cfg(any(windows, target_os = "linux"))]
mod native;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_edit_before_accessing_files() {
        let path = Path::new("does-not-exist.wav");
        let error = write(path, &BTreeMap::new(), None, false, 2).unwrap_err();
        assert!(error.contains("3 or 4"));
        let updates = BTreeMap::from([("title".into(), Some(vec!["song".into()]))]);
        assert!(write(path, &updates, None, false, 3)
            .unwrap_err()
            .contains("uppercase"));
        let updates = BTreeMap::from([("TITLE".into(), Some(vec!["bad\0text".into()]))]);
        assert!(write(path, &updates, None, false, 3)
            .unwrap_err()
            .contains("NUL"));
    }

    #[test]
    fn missing_files_are_explicit_errors() {
        assert!(read(Path::new("missing-music-tag-fixture.wav"))
            .unwrap_err()
            .contains("Cannot access audio file"));
    }

    #[test]
    fn cover_constraints_are_checked_before_native_calls() {
        let mut picture = Picture {
            mime_type: "image/png".into(),
            picture_type: 21,
            description: "cover".into(),
            data: vec![1],
        };
        assert!(validate(&BTreeMap::new(), Some(&[picture.clone()]), 4).is_err());
        picture.picture_type = 3;
        picture.data.clear();
        assert!(validate(&BTreeMap::new(), Some(&[picture]), 4).is_err());
    }
}
