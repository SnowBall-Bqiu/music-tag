use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_TEXT_TAG_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OriginalId3Source {
    Id3v1,
    Id3v23,
    Id3v24,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct OriginalId3Text {
    pub source: OriginalId3Source,
    pub fields: BTreeMap<String, Vec<Vec<u8>>>,
    pub skipped: BTreeSet<String>,
}

/// Read common single-byte/UTF-8 ID3 text fields before TagLib decodes them.
/// UTF-16 fields are omitted. Newer on-disk tags take precedence over ID3v1.
pub fn read_original_id3_text(path: &Path) -> Result<OriginalId3Text, String> {
    if !path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
    {
        return Err("Original ID3 text recovery requires an MP3 file".into());
    }
    super::check_file(path)?;
    read_on_disk(path).map_err(|error| {
        format!(
            "Cannot read original ID3 text from {}: {error}",
            path.display()
        )
    })
}

fn read_on_disk(path: &Path) -> Result<OriginalId3Text, String> {
    let mut file = File::open(path).map_err(io_error)?;
    let length = file.metadata().map_err(io_error)?.len();
    let mut header = [0; 10];
    file.read_exact(&mut header).map_err(io_error)?;
    if header.starts_with(b"ID3") {
        let version = match header[3] {
            3 => OriginalId3Source::Id3v23,
            4 => OriginalId3Source::Id3v24,
            _ => return Err("ID3v2.3 and ID3v2.4 are supported for original byte recovery".into()),
        };
        let size = syncsafe(&header[6..10]).ok_or("Invalid ID3v2 tag length")?;
        if size > MAX_TEXT_TAG_BYTES || size as u64 > length - 10 {
            return Err("ID3v2 tag exceeds the file length or recovery size limit".into());
        }
        let mut bytes = vec![0; size];
        file.read_exact(&mut bytes).map_err(io_error)?;
        return parse_v2(version, header[5], bytes);
    }

    if length < 128 {
        return Err("No supported ID3 text tags found".into());
    }
    let mut tag = [0; 128];
    file.seek(SeekFrom::End(-128)).map_err(io_error)?;
    file.read_exact(&mut tag).map_err(io_error)?;
    let trailing_tag = if tag.starts_with(b"TAG") { 128 } else { 0 };
    if length >= trailing_tag + 32 {
        file.seek(SeekFrom::End(-((trailing_tag + 32) as i64)))
            .map_err(io_error)?;
        let mut footer = [0; 8];
        file.read_exact(&mut footer).map_err(io_error)?;
        if &footer == b"APETAGEX" {
            return Err("The newer APE tag takes precedence over ID3v1".into());
        }
    }
    if trailing_tag == 0 {
        return Err("No supported ID3 text tags found".into());
    }
    let comment_end = if tag[125] == 0 && tag[126] != 0 {
        125
    } else {
        127
    };
    let fields = [
        ("TITLE", &tag[3..33]),
        ("ARTIST", &tag[33..63]),
        ("ALBUM", &tag[63..93]),
        ("DATE", &tag[93..97]),
        ("COMMENT", &tag[97..comment_end]),
    ]
    .into_iter()
    .filter_map(|(key, field)| {
        let field = field.split(|byte| *byte == 0).next().unwrap_or_default();
        let last = field.iter().rposition(|byte| *byte != b' ')?;
        Some((key.into(), vec![field[..=last].to_vec()]))
    })
    .collect();
    Ok(OriginalId3Text {
        source: OriginalId3Source::Id3v1,
        fields,
        skipped: BTreeSet::new(),
    })
}

fn parse_v2(
    source: OriginalId3Source,
    flags: u8,
    mut bytes: Vec<u8>,
) -> Result<OriginalId3Text, String> {
    let version4 = source == OriginalId3Source::Id3v24;
    if flags & if version4 { 0x0f } else { 0x1f } != 0 {
        return Err("Invalid ID3v2 tag flags".into());
    }
    if !version4 && flags & 0x80 != 0 {
        bytes = deunsynchronize(&bytes);
    }
    let mut remaining = bytes.as_slice();
    if flags & 0x40 != 0 {
        let length = remaining
            .get(..4)
            .ok_or("Truncated ID3v2 extended header")?;
        let end = if version4 {
            syncsafe(length)
                .filter(|size| *size >= 6)
                .ok_or("Invalid ID3v2.4 extended header size")?
        } else {
            big_endian(length)
                .filter(|size| *size >= 6)
                .and_then(|size| size.checked_add(4))
                .ok_or("Invalid ID3v2.3 extended header size")?
        };
        remaining = remaining
            .get(end..)
            .ok_or("Truncated ID3v2 extended header")?;
    }
    let mut fields = BTreeMap::<String, Vec<Vec<u8>>>::new();
    let mut unsafe_keys = BTreeSet::new();
    while remaining.first().is_some_and(|first| *first != 0) {
        let header = remaining.get(..10).ok_or("Truncated ID3v2 frame header")?;
        let identifier = &header[..4];
        if !identifier
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return Err("Invalid ID3v2 frame identifier".into());
        }
        let length = if version4 {
            syncsafe(&header[4..8])
        } else {
            big_endian(&header[4..8])
        };
        let end = length
            .and_then(|size| size.checked_add(10))
            .ok_or("Invalid ID3v2 frame length")?;
        let frame = remaining.get(10..end).ok_or("Truncated ID3v2 frame")?;
        remaining = &remaining[end..];
        let Some(key) = field_key(identifier) else {
            continue;
        };
        if let Some(values) = text_values(identifier, frame, version4, flags, header[9]) {
            fields.entry(key.into()).or_default().extend(values);
        } else {
            // A partial read of repeated frames cannot safely replace the field.
            unsafe_keys.insert(key);
        }
    }
    fields.retain(|key, values| !unsafe_keys.contains(key.as_str()) && !values.is_empty());
    Ok(OriginalId3Text {
        source,
        fields,
        skipped: unsafe_keys.into_iter().map(str::to_owned).collect(),
    })
}

fn text_values(
    identifier: &[u8],
    bytes: &[u8],
    version4: bool,
    tag_flags: u8,
    frame_flags: u8,
) -> Option<Vec<Vec<u8>>> {
    let allowed = if version4 { 0x43 } else { 0x20 };
    if frame_flags & !allowed != 0 {
        return None;
    }
    let unsynchronized;
    let mut frame = if version4 && (frame_flags & 0x02 != 0 || tag_flags & 0x80 != 0) {
        unsynchronized = deunsynchronize(bytes);
        unsynchronized.as_slice()
    } else {
        bytes
    };
    if frame_flags & if version4 { 0x40 } else { 0x20 } != 0 {
        frame = frame.get(1..)?;
    }
    if version4 && frame_flags & 0x01 != 0 {
        let size = syncsafe(frame.get(..4)?)?;
        frame = frame.get(4..)?;
        if size != frame.len() {
            return None;
        }
    }
    let (&encoding, content) = frame.split_first()?;
    if !matches!(encoding, 0 | 3) {
        return None;
    }
    if matches!(identifier, b"COMM" | b"USLT") {
        let description = content.get(3..)?;
        let split = description.iter().position(|byte| *byte == 0)?;
        if split != 0 {
            return None;
        }
        let value = trim_nuls(&description[split + 1..]);
        return (!value.contains(&0)).then(|| vec![value.to_vec()]);
    }
    Some(
        trim_nuls(content)
            .split(|byte| *byte == 0)
            .filter(|value| !value.is_empty())
            .map(<[u8]>::to_vec)
            .collect(),
    )
}

fn field_key(identifier: &[u8]) -> Option<&'static str> {
    Some(match identifier {
        b"TIT2" => "TITLE",
        b"TPE1" => "ARTIST",
        b"TALB" => "ALBUM",
        b"TPE2" => "ALBUMARTIST",
        b"TCOM" => "COMPOSER",
        b"TPE3" => "CONDUCTOR",
        b"TPOS" => "DISCNUMBER",
        b"TRCK" => "TRACKNUMBER",
        b"TDRC" | b"TYER" => "DATE",
        b"TCON" => "GENRE",
        b"TCOP" => "COPYRIGHT",
        b"TPUB" => "LABEL",
        b"TEXT" => "LYRICIST",
        b"COMM" => "COMMENT",
        b"USLT" => "LYRICS",
        _ => return None,
    })
}

fn trim_nuls(bytes: &[u8]) -> &[u8] {
    let length = bytes
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |index| index + 1);
    &bytes[..length]
}

fn deunsynchronize(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(bytes.len());
    let mut input = bytes.iter().copied().peekable();
    while let Some(byte) = input.next() {
        output.push(byte);
        if byte == 0xff && input.peek() == Some(&0) {
            input.next();
        }
    }
    output
}

fn syncsafe(bytes: &[u8]) -> Option<usize> {
    bytes.iter().try_fold(0, |size, &byte| {
        (byte < 0x80).then_some((size << 7) | usize::from(byte))
    })
}

fn big_endian(bytes: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(identifier: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let mut bytes = identifier.to_vec();
        bytes.extend([0, 0, 0, content.len() as u8, 0, 0]);
        bytes.extend(content);
        bytes
    }

    #[test]
    fn retains_bytes_discarded_by_the_declared_utf8_decoder() {
        let encoded_title = [0xc6, 0xf4, 0xba, 0xbd]; // 启航 in GB18030.
        let mut bytes = frame(b"TIT2", &[3, 0xc6, 0xf4, 0xba, 0xbd]);
        bytes.extend(frame(b"TPE1", &[0, b'A', 0, b'B']));
        bytes.extend(frame(b"COMM", b"\0eng\0notes"));
        let tag = parse_v2(OriginalId3Source::Id3v24, 0, bytes).unwrap();
        assert!(std::str::from_utf8(&tag.fields["TITLE"][0]).is_err());
        assert_eq!(tag.fields["TITLE"], vec![encoded_title]);
        assert_eq!(tag.fields["ARTIST"], vec![b"A".to_vec(), b"B".to_vec()]);
        assert_eq!(tag.fields["COMMENT"], vec![b"notes".to_vec()]);
    }

    #[test]
    fn excludes_fields_with_an_unrecoverable_duplicate() {
        let mut bytes = frame(b"TIT2", b"\0plain");
        bytes.extend(frame(b"TIT2", &[1, 0xff, 0xfe, b'u', 0]));
        bytes.extend(frame(b"TALB", b"\0record"));
        let tag = parse_v2(OriginalId3Source::Id3v23, 0, bytes).unwrap();
        assert!(!tag.fields.contains_key("TITLE"));
        assert_eq!(tag.fields["ALBUM"], vec![b"record".to_vec()]);
    }
}
