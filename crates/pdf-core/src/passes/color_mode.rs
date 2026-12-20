//! Color PDF to Grayscale and Black & White conversion pass.

use image::{DynamicImage, Luma};
use lopdf::{Document, Object};

use crate::config::{ColorMode, OptimizationConfig};
use crate::error::PdfError;
use crate::passes::image_util::{decode_pdf_image, encode_pdf_image, floyd_steinberg_bw};
use crate::passes::{collect_image_xobject_ids, obj_to_f64, rewrite_content_streams};
use crate::passes::rasterize::is_composited_active;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};

/// Converts vector color operators and embedded raster images to Grayscale or
/// 1-bit-style Black & White.
pub struct ColorTransformPass;

impl OptimizationPass for ColorTransformPass {
    fn name(&self) -> &'static str {
        "Color Mode Conversion"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        !matches!(config.color_mode, ColorMode::Original) && !is_composited_active(config)
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        let mode = config.color_mode;
        if matches!(mode, ColorMode::Original) {
            return Ok(PassStats::default());
        }

        let streams_modified = rewrite_content_streams(doc, ctx, |op| {
            transform_color_operator(op, mode)
        })?;

        let image_ids = collect_image_xobject_ids(doc);
        let mut images_modified = 0u32;

        for obj_id in image_ids {
            ctx.check_cancelled()?;
            let Some(decoded) = doc
                .get_object(obj_id)
                .ok()
                .and_then(|o| o.as_stream().ok())
                .and_then(|s| decode_pdf_image(s, &doc.objects))
            else {
                continue;
            };
            let Ok(stream) = doc.get_object_mut(obj_id).and_then(Object::as_stream_mut) else {
                continue;
            };

            let mut gray = decoded.image.to_luma8();
            if let ColorMode::BlackAndWhite { threshold, dither } = mode {
                if dither {
                    floyd_steinberg_bw(&mut gray, threshold);
                } else {
                    for px in gray.pixels_mut() {
                        px.0[0] = if px.0[0] >= threshold { 255 } else { 0 };
                    }
                }
            }

            let out_img = DynamicImage::ImageLuma8(gray);
            let use_jpeg = decoded.was_jpeg && matches!(mode, ColorMode::Grayscale);
            if encode_pdf_image(stream, &out_img, use_jpeg, 85).is_some() {
                images_modified += 1;
                // If the image has an /SMask, remove any RGB /Matte array on the mask
                // because the parent image is now 1-channel DeviceGray.
                if let Ok(Object::Reference(smask_id)) = stream.dict.get(b"SMask").cloned()
                    && let Ok(smask_stream) =
                        doc.get_object_mut(smask_id).and_then(Object::as_stream_mut)
                {
                    smask_stream.dict.remove(b"Matte");
                }
            }
        }

        ctx.report_pass_progress(1.0);

        Ok(PassStats {
            pages_processed: streams_modified,
            objects_modified: images_modified,
            note: format!(
                "converted {streams_modified} content streams and {images_modified} images"
            ),
        })
    }
}

/// Converts RGB/CMYK/Gray PDF color operators to DeviceGray (`g` / `G`).
fn transform_color_operator(op: &mut lopdf::content::Operation, mode: ColorMode) -> bool {
    let gray_val = match op.operator.as_str() {
        "rg" | "RG" | "sc" | "SC" | "scn" | "SCN" if op.operands.len() == 3 => {
            let Some(r) = obj_to_f64(&op.operands[0]) else {
                return false;
            };
            let Some(g) = obj_to_f64(&op.operands[1]) else {
                return false;
            };
            let Some(b) = obj_to_f64(&op.operands[2]) else {
                return false;
            };
            (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0)
        }
        "k" | "K" | "sc" | "SC" | "scn" | "SCN" if op.operands.len() == 4 => {
            let Some(c) = obj_to_f64(&op.operands[0]) else {
                return false;
            };
            let Some(m) = obj_to_f64(&op.operands[1]) else {
                return false;
            };
            let Some(y) = obj_to_f64(&op.operands[2]) else {
                return false;
            };
            let Some(k) = obj_to_f64(&op.operands[3]) else {
                return false;
            };
            let r = (1.0 - c) * (1.0 - k);
            let g = (1.0 - m) * (1.0 - k);
            let b = (1.0 - y) * (1.0 - k);
            (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0)
        }
        "g" | "G" | "sc" | "SC" | "scn" | "SCN" if op.operands.len() == 1 => {
            let Some(v) = obj_to_f64(&op.operands[0]) else {
                return false;
            };
            if matches!(mode, ColorMode::Grayscale) {
                return false;
            }
            v.clamp(0.0, 1.0)
        }
        _ => return false,
    };

    let final_gray = match mode {
        ColorMode::Original => gray_val,
        ColorMode::Grayscale => gray_val,
        ColorMode::BlackAndWhite { threshold, .. } => {
            let thresh = f64::from(threshold) / 255.0;
            if gray_val >= thresh { 1.0 } else { 0.0 }
        }
    };

    let is_stroke = op.operator.chars().next().is_some_and(char::is_uppercase);
    op.operator = if is_stroke { "G" } else { "g" }.to_owned();
    op.operands = vec![Object::Real(final_gray)];
    true
}

/// Applies a pure grayscale or B&W transform to an RGBA pixel buffer (for live preview).
pub fn apply_color_mode_to_rgba(rgba: &mut [u8], mode: ColorMode) {
    if matches!(mode, ColorMode::Original) {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        let luma = (0.299 * f32::from(px[0]) + 0.587 * f32::from(px[1]) + 0.114 * f32::from(px[2]))
            .round()
            .clamp(0.0, 255.0) as u8;
        let out = match mode {
            ColorMode::Original => unreachable!(),
            ColorMode::Grayscale => luma,
            ColorMode::BlackAndWhite { threshold, .. } => {
                if luma >= threshold { 255 } else { 0 }
            }
        };
        px[0] = out;
        px[1] = out;
        px[2] = out;
    }
    let _ = Luma([0u8]);
}
