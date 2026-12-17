//! Shared utilities for decoding, transforming, and re-encoding PDF image XObjects.

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::{DynamicImage, GrayImage, ImageFormat, Luma, RgbImage};
use lopdf::{Object, Stream};

/// Decoded PDF image XObject ready for pixel-level processing.
pub(crate) struct DecodedPdfImage {
    pub image: DynamicImage,
    pub was_jpeg: bool,
}

/// Attempts to decode a PDF `/Subtype /Image` stream into a [`DynamicImage`].
///
/// Returns `None` for unsupported filters (e.g., JBIG2, JPEG2000, CCITT) or
/// non-standard color spaces (e.g., Indexed, Separation, Lab), leaving them
/// untouched rather than corrupting them.
pub(crate) fn decode_pdf_image(stream: &Stream) -> Option<DecodedPdfImage> {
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

    // Only handle uncompressed or FlateDecode raw pixel buffers here
    let raw_pixels = match filter {
        None => stream.content.clone(),
        Some(b"FlateDecode") => {
            // Skip streams with Predictor (TIFF/PNG predictors) for safety
            if stream.dict.has(b"DecodeParms") {
                return None;
            }
            stream.decompressed_content().ok()?
        }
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

    let cs = stream
        .dict
        .get(b"ColorSpace")
        .ok()
        .and_then(|o| o.as_name().ok())?;

    let expected_len = |channels: usize| -> Option<usize> {
        (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(channels)
    };

    match cs {
        b"DeviceRGB" => {
            let need = expected_len(3)?;
            if raw_pixels.len() < need {
                return None;
            }
            let buf = RgbImage::from_raw(width, height, raw_pixels[..need].to_vec())?;
            Some(DecodedPdfImage {
                image: DynamicImage::ImageRgb8(buf),
                was_jpeg: false,
            })
        }
        b"DeviceGray" => {
            let need = expected_len(1)?;
            if raw_pixels.len() < need {
                return None;
            }
            let buf = GrayImage::from_raw(width, height, raw_pixels[..need].to_vec())?;
            Some(DecodedPdfImage {
                image: DynamicImage::ImageLuma8(buf),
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
    stream.dict.set("ColorSpace", Object::Name(color_space));
    stream.dict.set("Filter", Object::Name(filter_name));
    stream.dict.remove(b"DecodeParms");
    stream.dict.remove(b"Decode");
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
