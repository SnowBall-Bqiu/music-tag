//! Explicit text encoding repair. This never guesses an encoding or writes a file.
//! The old editor's conversion was Encode(from) followed by Decode(to); previews
//! use the same operation, with errors in place of silently replaced characters.

use crate::error::{Error, Result};
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub fn original_tag_preview(
    paths: &[String],
    fields: &[String],
    encoding: &str,
    cancelled: &AtomicBool,
) -> Result<Value> {
    codec(encoding)?;
    if fields.is_empty()
        || fields.iter().any(|key| {
            key.is_empty() || key != &key.to_uppercase() || key.chars().any(char::is_control)
        })
    {
        return Err(Error::new("field", "请选择大写标签字段"));
    }
    let progress = crate::progress::Scope::new("tags_redecode_preview", Some(paths.len()));
    let mut rows = Vec::new();
    for raw in paths {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::new("cancelled", "任务已取消"));
        }
        let _item = progress.item(raw);
        let row = (|| -> Result<Value> {
            let path = crate::files::normalized(Path::new(raw))?;
            let version = crate::files::preview_version(&path)?;
            let original = music_tag_taglib::read_original_id3_text(&path)
                .map_err(|error| Error::new("tag_bytes", error))?;
            let current = crate::files::read_summary(&path)?;
            let mut updates = BTreeMap::<&str, Vec<String>>::new();
            let mut before = BTreeMap::<&str, Vec<String>>::new();
            let mut skipped = Vec::new();
            for field in fields {
                let Some(raw_values) = original.fields.get(field) else {
                    let reason = if original.skipped.contains(field) {
                        "该帧含 UTF-16、复杂描述或无法安全恢复的重复项"
                    } else if current.tags.contains_key(field) {
                        "当前标签层不支持此字段的原始字节恢复"
                    } else {
                        "文件中没有此字段"
                    };
                    skipped.push(json!({"field":field,"reason":reason}));
                    continue;
                };
                let values = raw_values
                    .iter()
                    .map(|bytes| decode(bytes, encoding))
                    .collect::<Result<Vec<_>>>()?;
                if values.iter().any(|value| value.contains('\0')) {
                    return Err(Error::new("encoding", "原始字节解码后包含空字符"));
                }
                let existing = current
                    .tags
                    .get(field)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if existing != values.as_slice() {
                    before.insert(field, existing.to_vec());
                    updates.insert(field, values);
                }
            }
            if crate::files::preview_version(&path)? != version {
                return Err(Error::new("stale_preview", "文件已变化，请重新生成预览"));
            }
            Ok(
                json!({"path":current.path,"updates":updates,"before":before,"source_version":version,"tag_source":original.source,"skipped_fields":skipped}),
            )
        })();
        rows.push(
            row.unwrap_or_else(|error| json!({"path":raw,"updates":{},"error":error.message})),
        );
    }
    Ok(json!(rows))
}

const MAX_BYTES: usize = 16 * 1024 * 1024;

enum Codec {
    Latin1,
    Web(&'static Encoding),
    #[cfg(windows)]
    Windows(u32),
}

/// Only entries which this build can actually resolve are advertised. Regional
/// codepages unsupported by encoding_rs use Windows NLS, without another runtime.
pub fn available_encodings() -> Value {
    let names = [
        "UTF-8",
        "UTF-16LE",
        "UTF-16BE",
        "ISO-8859-1",
        "GB18030",
        "BIG5",
        "Shift_JIS",
        "EUC-JP",
        "EUC-KR",
        "ASMO-708",
        "ISO-8859-6",
        "WINDOWS-1256",
        "ISO-8859-4",
        "WINDOWS-1257",
        "IBM852",
        "ISO-8859-2",
        "WINDOWS-1250",
        "CP866",
        "ISO-8859-5",
        "KOI8-R",
        "KOI8-U",
        "WINDOWS-1251",
        "ISO-8859-7",
        "WINDOWS-1253",
        "ISO-8859-8",
        "WINDOWS-1255",
        "WINDOWS-874",
        "ISO-8859-9",
        "WINDOWS-1254",
        "WINDOWS-1258",
        "WINDOWS-1252",
    ];
    json!({
        "encodings": names.into_iter().filter(|name| codec(name).is_ok()).collect::<Vec<_>>(),
        "presets": [
            {"name":"GB=>BIG5","from":"GB18030","to":"BIG5"},
            {"name":"GB=>Shift_JIS","from":"GB18030","to":"Shift_JIS"},
            {"name":"GB=>EUC-KR","from":"GB18030","to":"EUC-KR"},
            {"name":"BIG5=>GB","from":"BIG5","to":"GB18030"},
            {"name":"BIG5=>Shift_JIS","from":"BIG5","to":"Shift_JIS"},
            {"name":"BIG5=>EUC-KR","from":"BIG5","to":"EUC-KR"},
            {"name":"ISO-8859-1=>GB","from":"ISO-8859-1","to":"GB18030"},
            {"name":"ISO-8859-1=>BIG5","from":"ISO-8859-1","to":"BIG5"},
            {"name":"ISO-8859-1=>Shift_JIS","from":"ISO-8859-1","to":"Shift_JIS"},
            {"name":"ISO-8859-1=>EUC-KR","from":"ISO-8859-1","to":"EUC-KR"}
        ]
    })
}

/// Reinterprets a previously misdecoded string using an explicit source and
/// destination codec. Any unrepresentable character aborts this value's preview.
pub fn redecode(text: &str, from: &str, to: &str) -> Result<String> {
    decode(&encode(text, from)?, to)
}

pub fn encode(text: &str, encoding: &str) -> Result<Vec<u8>> {
    if text.len() > MAX_BYTES {
        return Err(Error::new("encoding", "文本超过 16 MiB 限制"));
    }
    let bytes = match codec(encoding)? {
        Codec::Latin1 => text
            .chars()
            .map(|character| {
                u8::try_from(character as u32).map_err(|_| {
                    Error::new(
                        "encoding",
                        "文本包含 ISO-8859-1 无法表示的字符，未使用替换字符",
                    )
                })
            })
            .collect::<Result<Vec<_>>>()?,
        Codec::Web(codec) if codec == UTF_16LE || codec == UTF_16BE => text
            .encode_utf16()
            .flat_map(|unit| {
                if codec == UTF_16LE {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                }
            })
            .collect(),
        Codec::Web(codec) => {
            let (bytes, _, errors) = codec.encode(text);
            if errors {
                return Err(Error::new(
                    "encoding",
                    format!("文本包含 {} 无法表示的字符，未执行有损重解码", codec.name()),
                ));
            }
            let (round_trip, decode_errors) = codec.decode_without_bom_handling(&bytes);
            if decode_errors || round_trip != text {
                return Err(Error::new(
                    "encoding",
                    format!("{} 编码无法无损还原原文，已停止转换", codec.name()),
                ));
            }
            bytes.into_owned()
        }
        #[cfg(windows)]
        Codec::Windows(codepage) => windows_encode(text, codepage)?,
    };
    if bytes.len() > MAX_BYTES {
        return Err(Error::new("encoding", "转换后的数据超过 16 MiB 限制"));
    }
    Ok(bytes)
}

pub fn decode(bytes: &[u8], encoding: &str) -> Result<String> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::new("encoding", "编码数据超过 16 MiB 限制"));
    }
    let text = match codec(encoding)? {
        Codec::Latin1 => bytes.iter().map(|byte| char::from(*byte)).collect(),
        Codec::Web(codec) if codec == UTF_16LE || codec == UTF_16BE => {
            if !bytes.len().is_multiple_of(2) {
                return Err(Error::new("encoding", "UTF-16 数据包含不完整代码单元"));
            }
            let units = bytes
                .chunks_exact(2)
                .map(|pair| {
                    if codec == UTF_16LE {
                        u16::from_le_bytes([pair[0], pair[1]])
                    } else {
                        u16::from_be_bytes([pair[0], pair[1]])
                    }
                })
                .collect::<Vec<_>>();
            String::from_utf16(&units)
                .map_err(|_| Error::new("encoding", "UTF-16 数据包含无效代理字符"))?
        }
        Codec::Web(codec) => {
            let (text, errors) = codec.decode_without_bom_handling(bytes);
            if errors {
                return Err(Error::new(
                    "encoding",
                    format!("字节不是有效的 {} 数据，未使用替换字符", codec.name()),
                ));
            }
            text.into_owned()
        }
        #[cfg(windows)]
        Codec::Windows(codepage) => windows_decode(bytes, codepage)?,
    };
    if text.len() > MAX_BYTES {
        return Err(Error::new("encoding", "重解码后的文本超过 16 MiB 限制"));
    }
    Ok(text)
}

fn codec(name: &str) -> Result<Codec> {
    let normalized = name.trim().to_ascii_lowercase().replace('_', "-");
    let alias = match normalized.as_str() {
        // WHATWG maps ISO-8859-1 to Windows-1252. Legacy .NET Latin1 did not.
        "latin1" | "latin-1" | "iso-8859-1" | "iso8859-1" | "28591" => return Ok(Codec::Latin1),
        "utf8" => "utf-8",
        "utf16" | "utf-16" | "unicode" | "utf16le" => "utf-16le",
        "utf16be" | "unicodefffe" => "utf-16be",
        "gb" | "gb2312" | "gbk" | "cp936" => "gb18030",
        "shift-jis" | "sjis" | "cp932" => "shift_jis",
        "windows-874" => "windows-874",
        #[cfg(windows)]
        "asmo-708" | "708" => return windows_codec(708),
        #[cfg(windows)]
        "ibm852" | "cp852" | "852" => return windows_codec(852),
        other => other,
    };
    let codec = Encoding::for_label_no_replacement(alias.as_bytes())
        .ok_or_else(|| Error::new("encoding", format!("不支持的文本编码：{name}")))?;
    // These labels have intentionally distinct .NET behavior. Use the actual
    // Windows ISO codepage instead of WHATWG's Windows-1254 alias when available.
    #[cfg(windows)]
    if matches!(normalized.as_str(), "iso-8859-9" | "iso8859-9") {
        return windows_codec(28599);
    }
    Ok(Codec::Web(codec))
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn IsValidCodePage(codepage: u32) -> i32;
    fn WideCharToMultiByte(
        codepage: u32,
        flags: u32,
        wide: *const u16,
        wide_count: i32,
        bytes: *mut u8,
        byte_count: i32,
        default_character: *const u8,
        used_default: *mut i32,
    ) -> i32;
    fn MultiByteToWideChar(
        codepage: u32,
        flags: u32,
        bytes: *const u8,
        byte_count: i32,
        wide: *mut u16,
        wide_count: i32,
    ) -> i32;
}

#[cfg(windows)]
fn windows_codec(codepage: u32) -> Result<Codec> {
    if unsafe { IsValidCodePage(codepage) } != 0 {
        Ok(Codec::Windows(codepage))
    } else {
        Err(Error::new(
            "encoding",
            format!("此 Windows 未安装代码页 {codepage}"),
        ))
    }
}

#[cfg(windows)]
fn windows_encode(text: &str, codepage: u32) -> Result<Vec<u8>> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let source = text.encode_utf16().collect::<Vec<_>>();
    let mut used_default = 0;
    let call = |target: *mut u8, length: i32, used: *mut i32| unsafe {
        WideCharToMultiByte(
            codepage,
            0x00000400,
            source.as_ptr(),
            source.len() as i32,
            target,
            length,
            std::ptr::null(),
            used,
        )
    };
    let required = call(std::ptr::null_mut(), 0, &mut used_default);
    if required == 0 || used_default != 0 {
        return Err(Error::new(
            "encoding",
            format!("文本无法无损编码到 Windows 代码页 {codepage}"),
        ));
    }
    let mut output = vec![0; required as usize];
    if call(output.as_mut_ptr(), required, &mut used_default) != required || used_default != 0 {
        return Err(Error::new(
            "encoding",
            format!("Windows 代码页 {codepage} 编码失败"),
        ));
    }
    Ok(output)
}

#[cfg(windows)]
fn windows_decode(bytes: &[u8], codepage: u32) -> Result<String> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    let call = |target: *mut u16, length: i32| unsafe {
        MultiByteToWideChar(
            codepage,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            target,
            length,
        )
    };
    let required = call(std::ptr::null_mut(), 0);
    if required == 0 {
        return Err(Error::new(
            "encoding",
            format!("Windows 代码页 {codepage} 解码失败"),
        ));
    }
    let mut output = vec![0; required as usize];
    if call(output.as_mut_ptr(), required) != required {
        return Err(Error::new("encoding", "Windows 文本解码失败"));
    }
    let text =
        String::from_utf16(&output).map_err(|_| Error::new("encoding", "代码页返回无效 UTF-16"))?;
    // NLS single-byte decoders can silently substitute undefined bytes. Only a
    // byte-exact round trip is accepted, so the preview cannot hide that loss.
    if windows_encode(&text, codepage)? != bytes {
        return Err(Error::new("encoding", "代码页数据无法无损重解码"));
    }
    Ok(text)
}
