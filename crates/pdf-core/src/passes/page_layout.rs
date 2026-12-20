//! Page size and orientation transformation pass.

use image::{Rgba, RgbaImage};
use image::imageops::{FilterType, overlay, resize, rotate90};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, ObjectId};

use crate::config::{OptimizationConfig, PageOrientation, PageSizePreset};
use crate::error::PdfError;
use crate::passes::obj_to_f64;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};
use crate::render::RenderedPage;

/// Changes page dimensions (`/MediaBox`) and/or orientation (Portrait/Landscape),
/// proportionally scaling and centering existing page content to fit.
pub struct PageLayoutPass;

impl OptimizationPass for PageLayoutPass {
    fn name(&self) -> &'static str {
        "Page Size & Orientation"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        config.page_size != PageSizePreset::Original
            || config.page_orientation != PageOrientation::Original
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        let total = page_ids.len();
        let mut modified = 0u32;

        for (idx, page_id) in page_ids.into_iter().enumerate() {
            ctx.check_cancelled()?;
            let (orig_x0, orig_y0, orig_w, orig_h) = read_page_box(doc, page_id);
            let (target_w, target_h) = compute_target_dimensions(
                orig_w,
                orig_h,
                config.page_size,
                config.page_orientation,
            );

            if (target_w - orig_w).abs() >= 0.5 || (target_h - orig_h).abs() >= 0.5 {
                let rotate_cw_90 = (orig_w > orig_h) != (target_w > target_h);
                let (eff_w, eff_h) = if rotate_cw_90 {
                    (orig_h, orig_w)
                } else {
                    (orig_w, orig_h)
                };

                let scale = (target_w / eff_w.max(1.0)).min(target_h / eff_h.max(1.0));
                let dx = (target_w - eff_w * scale) * 0.5;
                let dy = (target_h - eff_h * scale) * 0.5;

                let raw = doc.get_page_content(page_id);
                if let Ok(mut content) = Content::decode(&raw) {
                    let mut wrapped = Vec::with_capacity(content.operations.len() + 4);
                    wrapped.push(Operation::new("q", vec![]));
                    wrapped.push(Operation::new(
                        "cm",
                        vec![
                            Object::Real(scale),
                            Object::Real(0.0),
                            Object::Real(0.0),
                            Object::Real(scale),
                            Object::Real(dx),
                            Object::Real(dy),
                        ],
                    ));
                    if rotate_cw_90 {
                        wrapped.push(Operation::new(
                            "cm",
                            vec![
                                Object::Real(0.0),
                                Object::Real(-1.0),
                                Object::Real(1.0),
                                Object::Real(0.0),
                                Object::Real(-orig_y0),
                                Object::Real(orig_w + orig_x0),
                            ],
                        ));
                    } else if orig_x0.abs() > 1e-3 || orig_y0.abs() > 1e-3 {
                        wrapped.push(Operation::new(
                            "cm",
                            vec![
                                Object::Real(1.0),
                                Object::Real(0.0),
                                Object::Real(0.0),
                                Object::Real(1.0),
                                Object::Real(-orig_x0),
                                Object::Real(-orig_y0),
                            ],
                        ));
                    }
                    wrapped.append(&mut content.operations);
                    wrapped.push(Operation::new("Q", vec![]));
                    content.operations = wrapped;
                    if let Ok(encoded) = content.encode() {
                        doc.change_page_content(page_id, encoded)?;
                    }
                }

                if let Ok(dict) = doc.get_object_mut(page_id).and_then(Object::as_dict_mut) {
                    let media_box = Object::Array(vec![
                        Object::Real(0.0),
                        Object::Real(0.0),
                        Object::Real(target_w),
                        Object::Real(target_h),
                    ]);
                    dict.set("MediaBox", media_box);
                    dict.remove(b"CropBox");
                    modified += 1;
                }
            }

            if total > 0 {
                ctx.report_pass_progress((idx + 1) as f32 / total as f32);
            }
        }

        Ok(PassStats {
            pages_processed: total as u32,
            objects_modified: modified,
            note: format!("resized/reoriented {modified} pages"),
        })
    }
}

/// Reads `(x0, y0, width, height)` from a page's `/MediaBox` (with `/Pages` inheritance fallback).
pub(crate) fn read_page_box(doc: &Document, page_id: ObjectId) -> (f64, f64, f64, f64) {
    let mut current = Some(page_id);
    while let Some(id) = current {
        if let Ok(dict) = doc.get_object(id).and_then(Object::as_dict) {
            if let Ok(Object::Array(arr)) = dict.get(b"MediaBox")
                && arr.len() == 4
                && let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                    obj_to_f64(&arr[0]),
                    obj_to_f64(&arr[1]),
                    obj_to_f64(&arr[2]),
                    obj_to_f64(&arr[3]),
                )
            {
                let min_x = x0.min(x1);
                let min_y = y0.min(y1);
                let w = (x1 - x0).abs().max(1.0);
                let h = (y1 - y0).abs().max(1.0);
                return (min_x, min_y, w, h);
            }
            current = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        } else {
            break;
        }
    }
    (0.0, 0.0, 595.28, 841.89)
}

/// Computes `(target_w, target_h)` for a page given its original dimensions,
/// target [`PageSizePreset`], and target [`PageOrientation`].
#[must_use]
pub fn compute_target_dimensions(
    orig_w: f64,
    orig_h: f64,
    page_size: PageSizePreset,
    page_orientation: PageOrientation,
) -> (f64, f64) {
    let was_landscape = orig_w > orig_h;
    let (mut target_w, mut target_h) = match page_size.portrait_points() {
        Some((pw, ph)) => {
            if page_orientation == PageOrientation::Original && was_landscape {
                (ph, pw)
            } else {
                (pw, ph)
            }
        }
        None => (orig_w, orig_h),
    };

    match page_orientation {
        PageOrientation::Original => {}
        PageOrientation::Portrait => {
            if target_w > target_h {
                std::mem::swap(&mut target_w, &mut target_h);
            }
        }
        PageOrientation::Landscape => {
            if target_h > target_w {
                std::mem::swap(&mut target_w, &mut target_h);
            }
        }
    }

    (target_w, target_h)
}

/// Simulates [`PageLayoutPass`] on a rendered RGBA page bitmap for live preview.
#[must_use]
pub fn apply_page_layout_to_rgba(
    src: &RenderedPage,
    page_size: PageSizePreset,
    page_orientation: PageOrientation,
) -> RenderedPage {
    if page_size == PageSizePreset::Original
        && page_orientation == PageOrientation::Original
    {
        return src.clone();
    }
    if src.width == 0 || src.height == 0 {
        return src.clone();
    }

    let orig_w = f64::from(src.width);
    let orig_h = f64::from(src.height);
    let (target_w_pt, target_h_pt) =
        compute_target_dimensions(orig_w, orig_h, page_size, page_orientation);

    let max_edge = f64::from(src.width.max(src.height)).max(1.0);
    let pt_max = target_w_pt.max(target_h_pt).max(1.0);
    let canvas_w = ((target_w_pt / pt_max) * max_edge).round().max(1.0) as u32;
    let canvas_h = ((target_h_pt / pt_max) * max_edge).round().max(1.0) as u32;

    let Some(mut src_img) = RgbaImage::from_raw(src.width, src.height, src.rgba.clone()) else {
        return src.clone();
    };

    let rotate_cw_90 = (orig_w > orig_h) != (target_w_pt > target_h_pt);
    if rotate_cw_90 {
        src_img = rotate90(&src_img);
    }

    let eff_w = f64::from(src_img.width());
    let eff_h = f64::from(src_img.height());
    let scale = (f64::from(canvas_w) / eff_w).min(f64::from(canvas_h) / eff_h);
    let scaled_w = (eff_w * scale).round().max(1.0) as u32;
    let scaled_h = (eff_h * scale).round().max(1.0) as u32;
    let scaled = resize(&src_img, scaled_w, scaled_h, FilterType::Triangle);

    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([255, 255, 255, 255]));
    let offset_x = i64::from(canvas_w.saturating_sub(scaled_w) / 2);
    let offset_y = i64::from(canvas_h.saturating_sub(scaled_h) / 2);
    overlay(&mut canvas, &scaled, offset_x, offset_y);

    RenderedPage {
        width: canvas_w,
        height: canvas_h,
        rgba: canvas.into_raw(),
    }
}
