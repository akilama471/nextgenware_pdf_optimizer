//! Shared utilities for decoding, transforming, and re-encoding PDF image XObjects.

use std::collections::BTreeMap;
use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::{DynamicImage, GrayImage, ImageFormat, Luma, RgbImage};
use lopdf::{Object, ObjectId, Stream};

/// Decoded PDF image XObject ready for pixel-level processing.
pub(crate) struct DecodedPdfImage {
    pub image: DynamicImage,
    pub was_jpeg: bool,
}

/// Resolves the number of color channels (`1` = Gray, `3` = RGB, `4` = CMYK)
/// from a PDF `/ColorSpace` entry (including `/ICCBased` references).
fn resolve_color_channels(
    cs_obj: &Object,
    objects: &BTreeMap<ObjectId, Object>,
) -> Option<usize> {
    let resolved = match cs_obj {
        Object::Reference(id) => objects.get(id)?,
        other => other,
    };

    match resolved {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" | b"CalGray" => Some(1),
            b"DeviceRGB" | b"CalRGB" => Some(3),
            b"DeviceCMYK" => Some(4),
            _ => None,
        },
        Object::Array(arr) if !arr.is_empty() => {
            let tag = arr[0].as_name().ok()?;
            match tag {
                b"ICCBased" => {
                    let profile_id = arr.get(1)?.as_reference().ok()?;
                    let profile_stream = objects.get(&profile_id)?.as_stream().ok()?;
                    let n = profile_stream.dict.get(b"N").ok()?.as_i64().ok()?;
                    match n {
                        1 => Some(1),
                        3 => Some(3),
                        4 => Some(4),
                        _ => None,
                    }
                }
                b"CalGray" => Some(1),
                b"CalRGB" => Some(3),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Attempts to decode a PDF `/Subtype /Image` stream into a [`DynamicImage`].
///
/// Returns `None` for unsupported filters (e.g., JBIG2, JPEG2000, CCITT) or
/// non-standard color spaces (e.g., Indexed, Separation, Lab), leaving them
/// untouched rather than corrupting them.
pub(crate) fn decode_pdf_image(
    stream: &Stream,
    objects: &BTreeMap<ObjectId, Object>,
) -> Option<DecodedPdfImage> {
    let width = stream.dict.get(b"Width").ok()?.as_i64().ok()? as u32;
    let height = stream.dict.get(b"Height").ok()?.as_i64().ok()? as u32;
    if width == 0 || height == 0 {
        return None;
    }

    let filter = stream
        .dict
        .get(b"Filter")
        .ok()
        .and_then(|f| match f {
            Object::Name(n) => Some(n.as_slice()),
            Object::Array(arr) if arr.len() == 1 => arr[0].as_name().ok(),
            _ => None,
        });

    if filter == Some(b"DCTDecode") {
        let img = image::load_from_memory_with_format(&stream.content, ImageFormat::Jpeg).ok()?;
        return Some(DecodedPdfImage {
            image: img,
            was_jpeg: true,
        });
    }

    // Handle uncompressed or FlateDecode (including predictors via lopdf)
    let mut raw_pixels = match filter {
        None => stream.content.clone(),
        Some(b"FlateDecode") => stream.decompressed_content().ok()?,
        _ => return None,
    };

    let bpc = stream
        .dict
        .get(b"BitsPerComponent")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(8);
    if bpc != 8 {
        return None;
    }

    let cs_obj = stream.dict.get(b"ColorSpace").ok()?;
    let channels = resolve_color_channels(cs_obj, objects)?;

    let need = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(channels)?;
    if raw_pixels.len() < need {
        return None;
    }

    // Respect inverted /Decode [1 0 ...] arrays if present
    if let Ok(Object::Array(decode_arr)) = stream.dict.get(b"Decode")
        && decode_arr.len() >= 2
    {
        let first = decode_arr[0]
            .as_float()
            .or_else(|_| decode_arr[0].as_i64().map(|v| v as f32))
            .unwrap_or(0.0);
        if first > 0.5 {
            for b in &mut raw_pixels[..need] {
                *b = 255 - *b;
            }
        }
    }

    match channels {
        3 => {
            let buf = RgbImage::from_raw(width, height, raw_pixels[..need].to_vec())?;
            Some(DecodedPdfImage {
                image: DynamicImage::ImageRgb8(buf),
                was_jpeg: false,
            })
        }
        1 => {
            let buf = GrayImage::from_raw(width, height, raw_pixels[..need].to_vec())?;
            Some(DecodedPdfImage {
                image: DynamicImage::ImageLuma8(buf),
                was_jpeg: false,
            })
        }
        4 => {
            // Convert DeviceCMYK (0..255) to Rgb8
            let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
            for cmyk in raw_pixels[..need].as_chunks::<4>().0 {
                let c = f32::from(cmyk[0]) / 255.0;
                let m = f32::from(cmyk[1]) / 255.0;
                let y = f32::from(cmyk[2]) / 255.0;
                let k = f32::from(cmyk[3]) / 255.0;
                let r = ((1.0 - c) * (1.0 - k) * 255.0).round().clamp(0.0, 255.0) as u8;
                let g = ((1.0 - m) * (1.0 - k) * 255.0).round().clamp(0.0, 255.0) as u8;
                let b = ((1.0 - y) * (1.0 - k) * 255.0).round().clamp(0.0, 255.0) as u8;
                rgb.extend_from_slice(&[r, g, b]);
            }
            let buf = RgbImage::from_raw(width, height, rgb)?;
            Some(DecodedPdfImage {
                image: DynamicImage::ImageRgb8(buf),
                was_jpeg: false,
            })
        }
        _ => None,
    }
}

/// Encodes a [`DynamicImage`] back into a PDF `/Subtype /Image` stream.
///
/// Uses JPEG (`DCTDecode`) when `use_jpeg` is true, or Zlib (`FlateDecode`) otherwise.
pub(crate) fn encode_pdf_image(
    stream: &mut Stream,
    img: &DynamicImage,
    use_jpeg: bool,
    jpeg_quality: u8,
) -> Option<()> {
    let width = img.width();
    let height = img.height();

    let (encoded_bytes, filter_name, color_space) = if use_jpeg {
        let mut out = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
            &mut out,
            jpeg_quality.clamp(10, 100),
        );
        let cs = match img {
            DynamicImage::ImageLuma8(gray) => {
                encoder.encode_image(gray).ok()?;
                b"DeviceGray".to_vec()
            }
            _ => {
                let rgb = img.to_rgb8();
                encoder.encode_image(&rgb).ok()?;
                b"DeviceRGB".to_vec()
            }
        };
        (out, b"DCTDecode".to_vec(), cs)
    } else {
        let (raw, cs): (Vec<u8>, Vec<u8>) = match img {
            DynamicImage::ImageLuma8(gray) => (gray.as_raw().clone(), b"DeviceGray".to_vec()),
            _ => (img.to_rgb8().into_raw(), b"DeviceRGB".to_vec()),
        };
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&raw).ok()?;
        let compressed = encoder.finish().ok()?;
        (compressed, b"FlateDecode".to_vec(), cs)
    };

    stream.set_content(encoded_bytes);
    stream.dict.set("Type", Object::Name(b"XObject".to_vec()));
    stream.dict.set("Subtype", Object::Name(b"Image".to_vec()));
    stream.dict.set("Width", Object::Integer(i64::from(width)));
    stream.dict.set("Height", Object::Integer(i64::from(height)));
    stream.dict.set("BitsPerComponent", Object::Integer(8));
    stream.dict.set("ColorSpace", Object::Name(color_space.clone()));
    stream.dict.set("Filter", Object::Name(filter_name));
    stream.dict.remove(b"DecodeParms");
    stream.dict.remove(b"Decode");

    // If converting an RGB image with a 6-element color-key /Mask to DeviceGray,
    // convert the /Mask array to 2 grayscale bounds so viewers don't reject it.
    if color_space.as_slice() == b"DeviceGray"
        && let Ok(Object::Array(mask)) = stream.dict.get(b"Mask")
        && mask.len() == 6
        && let (Ok(r0), Ok(r1), Ok(g0), Ok(g1), Ok(b0), Ok(b1)) = (
            mask[0].as_i64(),
            mask[1].as_i64(),
            mask[2].as_i64(),
            mask[3].as_i64(),
            mask[4].as_i64(),
            mask[5].as_i64(),
        )
    {
        let l0 = ((0.299 * r0 as f64 + 0.587 * g0 as f64 + 0.114 * b0 as f64).round() as i64)
            .clamp(0, 255);
        let l1 = ((0.299 * r1 as f64 + 0.587 * g1 as f64 + 0.114 * b1 as f64).round() as i64)
            .clamp(0, 255);
        stream.dict.set(
            "Mask",
            Object::Array(vec![Object::Integer(l0), Object::Integer(l1)]),
        );
    }
    Some(())
}

/// Applies Floyd-Steinberg dithering in-place on a grayscale image buffer,
/// quantizing each pixel to `0` or `255` around `threshold`.
pub(crate) fn floyd_steinberg_bw(gray: &mut GrayImage, threshold: u8) {
    let w = gray.width() as usize;
    let h = gray.height() as usize;
    if w == 0 || h == 0 {
        return;
    }

    let mut buf: Vec<f32> = gray.as_raw().iter().map(|&p| f32::from(p)).collect();
    let thresh = f32::from(threshold);

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let old = buf[idx];
            let new_val = if old >= thresh { 255.0 } else { 0.0 };
            buf[idx] = new_val;
            let err = old - new_val;

            if x + 1 < w {
                buf[idx + 1] += err * (7.0 / 16.0);
            }
            if y + 1 < h {
                if x > 0 {
                    buf[(y + 1) * w + (x - 1)] += err * (3.0 / 16.0);
                }
                buf[(y + 1) * w + x] += err * (5.0 / 16.0);
                if x + 1 < w {
                    buf[(y + 1) * w + (x + 1)] += err * (1.0 / 16.0);
                }
            }
        }
    }

    for (dst, src) in gray.pixels_mut().zip(buf) {
        *dst = Luma([src.clamp(0.0, 255.0) as u8]);
    }
}
