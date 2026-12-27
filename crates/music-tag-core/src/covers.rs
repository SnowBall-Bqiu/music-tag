use crate::error::{Error, Result};
use image::{DynamicImage, GenericImageView, ImageFormat};
use music_tag_taglib::Picture;
use std::{fs, io::Cursor, path::Path};

pub fn import(path: &Path) -> Result<Picture> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > 100 * 1024 * 1024 {
        return Err(Error::new("cover", "封面文件超过100 MiB"));
    }
    picture(fs::read(path)?)
}

pub(crate) async fn download(url: &str) -> Result<Picture> {
    let response = music_tag_providers::download_cover_for_decode(url)
        .await
        .map_err(|message| Error::new("download", message))?;
    response.decode(picture)
}

pub fn picture(data: Vec<u8>) -> Result<Picture> {
    if data.len() > 100 * 1024 * 1024 {
        return Err(Error::new("cover", "封面文件超过100 MiB"));
    }
    let format = image::guess_format(&data).map_err(|e| Error::new("image", e.to_string()))?;
    let mut reader = image::ImageReader::with_format(Cursor::new(&data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| Error::new("image", e.to_string()))?;
    let mime = match format {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::Gif => "image/gif",
        ImageFormat::WebP => "image/webp",
        ImageFormat::Bmp => "image/bmp",
        _ => return Err(Error::new("image", "封面图片格式不受支持")),
    };
    Ok(Picture {
        mime_type: mime.into(),
        picture_type: 3,
        description: String::new(),
        data,
    })
}
pub(crate) fn actual_mime(data: &[u8]) -> Result<&'static str> {
    Ok(match crate::exports::image_extension(data)? {
        "jpg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => return Err(Error::new("image", "封面图片格式不受支持")),
    })
}

#[derive(serde::Deserialize)]
pub(crate) struct ResizeRequest {
    pub max_dimension: Option<u32>,
    pub quality: Option<u8>,
    pub format: Option<String>,
    pub max_bytes: Option<usize>,
}
impl ResizeRequest {
    pub(crate) fn parse(args: &serde_json::Value) -> Result<Self> {
        // Type-check before any integer narrowing or defaulting. The picture
        // itself is decoded by the caller, never cloned for option parsing.
        let parse = |key: &str, lo: u64, hi: u64| -> Result<Option<u64>> {
            args.get(key)
                .map(|v| {
                    v.as_u64().filter(|n| (lo..=hi).contains(n)).ok_or_else(|| {
                        Error::new("argument", format!("{key} 应为 {lo}–{hi} 的整数"))
                    })
                })
                .transpose()
        };
        let format = args
            .get("format")
            .map(|v| {
                v.as_str()
                    .filter(|v| matches!(*v, "auto" | "jpeg" | "jpg" | "png"))
                    .map(str::to_owned)
                    .ok_or_else(|| Error::new("argument", "封面格式必须为 auto、jpeg 或 png"))
            })
            .transpose()?;
        Ok(Self {
            max_dimension: parse("max_dimension", 1, 16384)?.map(|v| v as u32),
            quality: parse("quality", 1, 100)?.map(|v| v as u8),
            max_bytes: parse("max_bytes", 0, 104857600)?.map(|v| v as usize),
            format,
        })
    }
}

pub fn details(picture: &Picture, index: usize) -> Result<serde_json::Value> {
    use sha2::{Digest, Sha256};
    let (width, height) = reader(&picture.data)?
        .into_dimensions()
        .map_err(|e| Error::new("image", e.to_string()))?;
    Ok(
        serde_json::json!({"index":index,"mime_type":actual_mime(&picture.data)?,"width":width,"height":height,"bytes":picture.data.len(),"sha256":format!("{:x}",Sha256::digest(&picture.data))}),
    )
}

pub fn resize_with_limit(
    picture: &Picture,
    max_dimension: u32,
    format: &str,
    quality: u8,
    max_bytes: usize,
) -> Result<Picture> {
    if !(1..=16384).contains(&max_dimension) {
        return Err(Error::new("cover", "封面尺寸应为1–16384像素"));
    }
    if !(1..=100).contains(&quality) || max_bytes > 104857600 {
        return Err(Error::new("argument", "封面质量或大小上限无效"));
    }
    let mime = actual_mime(&picture.data)?;
    let decoded = decode(picture)?;
    let bounded = bound_dimensions(decoded, max_dimension);
    let format = match format {
        "auto" if bounded.color().has_alpha() || mime == "image/png" => "png",
        "auto" => "jpeg",
        format => format,
    };
    fit_byte_limit(picture, bounded, format, quality.clamp(1, 100), max_bytes)
}

fn reader(data: &[u8]) -> Result<image::ImageReader<Cursor<&[u8]>>> {
    if data.len() > 104857600 {
        return Err(Error::new("cover", "封面文件超过100 MiB"));
    }
    let format = image::guess_format(data).map_err(|e| Error::new("image", e.to_string()))?;
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader)
}

fn decode(source: &Picture) -> Result<DynamicImage> {
    reader(&source.data)?
        .decode()
        .map_err(|e| Error::new("image", e.to_string()))
}

fn bound_dimensions(decoded: DynamicImage, max_dimension: u32) -> DynamicImage {
    let (width, height) = decoded.dimensions();
    if width.max(height) <= max_dimension {
        return decoded;
    }
    decoded.resize(
        max_dimension,
        max_dimension,
        image::imageops::FilterType::Lanczos3,
    )
}

fn encode(picture: &Picture, decoded: &DynamicImage, format: &str, quality: u8) -> Result<Picture> {
    let mut output = Cursor::new(Vec::new());
    let mime = match format {
        "jpeg" | "jpg" => {
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality.clamp(1, 100))
                .encode_image(&decoded.to_rgb8())
                .map_err(|e| Error::new("image", e.to_string()))?;
            "image/jpeg"
        }
        "png" => {
            decoded
                .write_to(&mut output, ImageFormat::Png)
                .map_err(|e| Error::new("image", e.to_string()))?;
            "image/png"
        }
        _ => return Err(Error::new("cover", "导出格式必须为 JPEG 或 PNG")),
    };
    Ok(Picture {
        mime_type: mime.into(),
        data: output.into_inner(),
        ..picture.clone()
    })
}

/// Apply the cover preferences only to newly submitted artwork. Existing
/// pictures that were not edited are never recompressed.
pub fn prepare_for_write(root: &Path, source: &Picture) -> Result<Picture> {
    let settings = crate::settings::read(root)?;
    let max_dimension = settings["cover_max_dimension"].as_u64().unwrap_or(1600) as u32;
    let max_bytes = settings["max_cover_bytes"].as_u64().unwrap_or(20971520) as usize;
    let format = settings["cover_write_format"].as_str().unwrap_or("auto");
    let quality = settings["cover_write_quality"].as_u64().unwrap_or(90) as u8;
    if source.data.len() > 100 * 1024 * 1024 {
        return Err(Error::new("cover", "封面图片超过100 MiB"));
    }
    let input = reader(&source.data)?;
    let original_format = input.format();
    let dimensions = input
        .into_dimensions()
        .map_err(|e| Error::new("image", e.to_string()))?;
    let matches_format = match format {
        "auto" => true,
        "jpeg" => original_format == Some(ImageFormat::Jpeg),
        "png" => original_format == Some(ImageFormat::Png),
        _ => return Err(Error::new("cover", "未知的封面保存格式")),
    };
    if matches_format
        && dimensions.0.max(dimensions.1) <= max_dimension
        && (max_bytes == 0 || source.data.len() <= max_bytes)
    {
        let mime_type = actual_mime(&source.data)?.to_owned();
        decode(source)?;
        return Ok(Picture {
            mime_type,
            ..source.clone()
        });
    }
    let decoded = bound_dimensions(decode(source)?, max_dimension);
    let format = match format {
        "auto" if decoded.color().has_alpha() || original_format == Some(ImageFormat::Png) => "png",
        "auto" => "jpeg",
        format => format,
    };
    fit_byte_limit(source, decoded, format, quality, max_bytes)
}

fn fit_byte_limit(
    source: &Picture,
    mut image: DynamicImage,
    format: &str,
    quality: u8,
    max_bytes: usize,
) -> Result<Picture> {
    loop {
        let encoded = encode(source, &image, format, quality)?;
        if max_bytes == 0 || encoded.data.len() <= max_bytes {
            return Ok(encoded);
        }
        if format == "jpeg" {
            for lower in [75, 55, 35]
                .into_iter()
                .filter(|candidate| *candidate < quality)
            {
                let encoded = encode(source, &image, format, lower)?;
                if encoded.data.len() <= max_bytes {
                    return Ok(encoded);
                }
            }
        }
        let largest = image.width().max(image.height());
        if largest == 1 {
            return Err(Error::new("cover", "无法在设置的大小上限内保存封面"));
        }
        image = bound_dimensions(image, (largest * 3 / 4).max(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_image_decoder_rejects_signature_only_gif_but_accepts_the_complete_file() {
        let mut file = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(1, 1)
            .write_to(&mut file, ImageFormat::Gif)
            .unwrap();
        let gif = file.into_inner();
        let truncated = picture(gif[..6].to_vec()).unwrap_err();
        assert_eq!(truncated.code, "image");
        let decoded = picture(gif.clone()).unwrap();
        assert_eq!(decoded.mime_type, "image/gif");
        assert_eq!(decoded.data, gif);
    }

    #[test]
    fn artwork_byte_limit_reduces_jpeg_and_preserves_picture_metadata() {
        let image = DynamicImage::ImageRgb8(image::RgbImage::from_fn(180, 140, |x, y| {
            image::Rgb([
                (x * 17 % 253) as u8,
                (y * 13 % 241) as u8,
                ((x + y) * 19 % 251) as u8,
            ])
        }));
        let mut original = Cursor::new(Vec::new());
        image.write_to(&mut original, ImageFormat::Png).unwrap();
        let picture = Picture {
            data: original.into_inner(),
            mime_type: "image/png".into(),
            picture_type: 4,
            description: "back".into(),
        };
        let limited = resize_with_limit(&picture, 180, "jpeg", 90, 1400).unwrap();
        assert!(limited.data.len() <= 1400);
        assert_eq!(limited.mime_type, "image/jpeg");
        assert_eq!(limited.picture_type, picture.picture_type);
        assert_eq!(limited.description, picture.description);
        assert!(decode(&limited).is_ok());
    }
}
