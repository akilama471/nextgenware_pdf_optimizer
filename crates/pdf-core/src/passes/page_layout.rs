//! Page size and orientation transformation pass.

use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, ObjectId};

use crate::config::{OptimizationConfig, PageOrientation, PageSizePreset};
use crate::error::PdfError;
use crate::passes::obj_to_f64;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};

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
            let was_landscape = orig_w > orig_h;

            let (mut target_w, mut target_h) = match config.page_size.portrait_points() {
                Some((pw, ph)) => {
                    if config.page_orientation == PageOrientation::Original && was_landscape {
                        (ph, pw)
                    } else {
                        (pw, ph)
                    }
                }
                None => (orig_w, orig_h),
            };

            match config.page_orientation {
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

            if (target_w - orig_w).abs() >= 0.5 || (target_h - orig_h).abs() >= 0.5 {
                let scale = (target_w / orig_w.max(1.0)).min(target_h / orig_h.max(1.0));
                let dx = (target_w - orig_w * scale) * 0.5 - orig_x0 * scale;
                let dy = (target_h - orig_h * scale) * 0.5 - orig_y0 * scale;

                let raw = doc.get_page_content(page_id);
                if let Ok(mut content) = Content::decode(&raw) {
                    let mut wrapped = Vec::with_capacity(content.operations.len() + 3);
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
fn read_page_box(doc: &Document, page_id: ObjectId) -> (f64, f64, f64, f64) {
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
