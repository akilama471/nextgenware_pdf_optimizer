//! Black ink / toner reduction pass.

use image::DynamicImage;
use lopdf::{Document, Object};

use crate::config::{InkTarget, OptimizationConfig};
use crate::error::PdfError;
use crate::passes::image_util::{decode_pdf_image, encode_pdf_image};
use crate::passes::{collect_image_xobject_ids, obj_to_f64, rewrite_content_streams};
use crate::passes::rasterize::is_composited_active;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};

/// Reduces black and dark ink density by a configurable percentage (`0..=70`),
/// remapping pure black (`0.0`) toward lighter gray while keeping white (`1.0`)
/// untouched.
pub struct InkReductionPass;

impl OptimizationPass for InkReductionPass {
    fn name(&self) -> &'static str {
        "Black Ink Reduction"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        config.black_ink_reduction_percent > 0 && !is_composited_active(config)
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        let percent = config.black_ink_reduction_percent.min(70);
        if percent == 0 {
            return Ok(PassStats::default());
        }
        let factor = f32::from(percent) / 100.0;

        let streams_modified = if config.ink_target == InkTarget::All {
            rewrite_content_streams(doc, ctx, |op| reduce_operator_ink(op, f64::from(factor)))?
        } else {
            0
        };

        let image_ids = collect_image_xobject_ids(doc);
        let mut images_modified = 0u32;

        for obj_id in image_ids {
            ctx.check_cancelled()?;
            let Some(mut decoded) = doc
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

            match &mut decoded.image {
                DynamicImage::ImageLuma8(gray) => {
                    for px in gray.as_mut() {
                        *px = remap_channel_u8(*px, factor);
                    }
                }
                _ => {
                    let mut rgb = decoded.image.to_rgb8();
                    for px in rgb.as_mut() {
                        *px = remap_channel_u8(*px, factor);
                    }
                    decoded.image = DynamicImage::ImageRgb8(rgb);
                }
            }

            if encode_pdf_image(stream, &decoded.image, decoded.was_jpeg, 85).is_some() {
                images_modified += 1;
            }
        }

        ctx.report_pass_progress(1.0);

        Ok(PassStats {
            pages_processed: streams_modified,
            objects_modified: images_modified,
            note: format!(
                "reduced ink by {percent}% across {streams_modified} streams and {images_modified} images"
            ),
        })
    }
}

#[inline]
fn remap_channel_f64(val: f64, factor: f64) -> f64 {
    let v = val.clamp(0.0, 1.0);
    (v + (1.0 - v) * factor).clamp(0.0, 1.0)
}

#[inline]
fn remap_channel_u8(val: u8, factor: f32) -> u8 {
    let v = f32::from(val);
    (v + (255.0 - v) * factor).round().clamp(0.0, 255.0) as u8
}

fn reduce_operator_ink(op: &mut lopdf::content::Operation, factor: f64) -> bool {
    match op.operator.as_str() {
        "g" | "G" if op.operands.len() == 1 => {
            let Some(v) = obj_to_f64(&op.operands[0]) else {
                return false;
            };
            op.operands[0] = Object::Real(remap_channel_f64(v, factor));
            true
        }
        "rg" | "RG" if op.operands.len() == 3 => {
            let (Some(r), Some(g), Some(b)) = (
                obj_to_f64(&op.operands[0]),
                obj_to_f64(&op.operands[1]),
                obj_to_f64(&op.operands[2]),
            ) else {
                return false;
            };
            op.operands[0] = Object::Real(remap_channel_f64(r, factor));
            op.operands[1] = Object::Real(remap_channel_f64(g, factor));
            op.operands[2] = Object::Real(remap_channel_f64(b, factor));
            true
        }
        "k" | "K" if op.operands.len() == 4 => {
            let scale = (1.0 - factor).clamp(0.0, 1.0);
            for operand in &mut op.operands {
                if let Some(v) = obj_to_f64(operand) {
                    *operand = Object::Real((v.clamp(0.0, 1.0) * scale).clamp(0.0, 1.0));
                }
            }
            true
        }
        _ => false,
    }
}

/// Applies ink reduction to an RGBA pixel buffer (for live preview).
pub fn apply_ink_reduction_to_rgba(rgba: &mut [u8], percent: u8) {
    let clamped = percent.min(70);
    if clamped == 0 {
        return;
    }
    let factor = f32::from(clamped) / 100.0;
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = remap_channel_u8(px[0], factor);
        px[1] = remap_channel_u8(px[1], factor);
        px[2] = remap_channel_u8(px[2], factor);
    }
}
