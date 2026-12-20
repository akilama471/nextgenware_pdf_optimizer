//! Modular PDF optimization passes.

pub mod color_mode;
pub mod compress;
pub mod image_util;
pub mod ink_saver;
pub mod nup;
pub mod page_layout;
pub mod page_ops;
pub mod rasterize;

pub use color_mode::ColorTransformPass;
pub use compress::CompressionPass;
pub use ink_saver::InkReductionPass;
pub use nup::NUpPass;
pub use page_layout::PageLayoutPass;
pub use page_ops::PageSelectionPass;
pub use rasterize::CompositedRenderPass;

use std::collections::HashSet;

use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, ObjectId};

use crate::error::PdfError;
use crate::pipeline::PipelineContext;

/// Helper to extract an `f64` from a PDF numeric `Object`.
pub(crate) fn obj_to_f64(obj: &Object) -> Option<f64> {
    match obj {
        Object::Real(v) => Some(*v),
        Object::Integer(v) => Some(*v as f64),
        _ => None,
    }
}

/// Rewrites content stream operations across all pages and `/Subtype /Form` XObjects.
pub(crate) fn rewrite_content_streams(
    doc: &mut Document,
    ctx: &mut PipelineContext<'_>,
    mut transform_op: impl FnMut(&mut Operation) -> bool,
) -> Result<u32, PdfError> {
    let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    let form_ids: Vec<ObjectId> = doc
        .objects
        .iter()
        .filter_map(|(&id, obj)| {
            let stream = obj.as_stream().ok()?;
            let is_form = stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                == Some(b"Form");
            is_form.then_some(id)
        })
        .collect();

    let total = page_ids.len() + form_ids.len();
    let mut modified_count = 0u32;

    for (idx, page_id) in page_ids.into_iter().enumerate() {
        ctx.check_cancelled()?;
        let raw = doc.get_page_content(page_id);
        if let Ok(mut content) = Content::decode(&raw) {
            let mut changed = false;
            for op in &mut content.operations {
                if transform_op(op) {
                    changed = true;
                }
            }
            if changed && let Ok(encoded) = content.encode() {
                doc.change_page_content(page_id, encoded)?;
                modified_count += 1;
            }
        }
        if total > 0 {
            ctx.report_pass_progress((idx + 1) as f32 / total as f32);
        }
    }

    let base = total.saturating_sub(form_ids.len());
    for (idx, form_id) in form_ids.into_iter().enumerate() {
        ctx.check_cancelled()?;
        if let Ok(stream) = doc.get_object_mut(form_id).and_then(Object::as_stream_mut)
            && let Ok(raw) = stream.decompressed_content()
            && let Ok(mut content) = Content::decode(&raw)
        {
            let mut changed = false;
            for op in &mut content.operations {
                if transform_op(op) {
                    changed = true;
                }
            }
            if changed && let Ok(encoded) = content.encode() {
                stream.set_content(encoded);
                let _ = stream.compress();
                modified_count += 1;
            }
        }
        if total > 0 {
            ctx.report_pass_progress((base + idx + 1) as f32 / total as f32);
        }
    }

    Ok(modified_count)
}

/// Collects all unique `ObjectId`s of `/Subtype /Image` XObjects, excluding
/// stencil masks (`/ImageMask true`) and soft/hard mask streams (`/SMask`, `/Mask`)
/// so transparency masks are never altered.
pub(crate) fn collect_image_xobject_ids(doc: &Document) -> Vec<ObjectId> {
    let mut mask_ids: HashSet<ObjectId> = HashSet::new();
    for obj in doc.objects.values() {
        if let Ok(stream) = obj.as_stream() {
            if let Ok(Object::Reference(smask_id)) = stream.dict.get(b"SMask") {
                mask_ids.insert(*smask_id);
            }
            if let Ok(Object::Reference(mask_id)) = stream.dict.get(b"Mask") {
                mask_ids.insert(*mask_id);
            }
        }
    }

    let mut ids = Vec::new();
    for (&obj_id, obj) in &doc.objects {
        if mask_ids.contains(&obj_id) {
            continue;
        }
        if let Ok(stream) = obj.as_stream() {
            let is_image = stream
                .dict
                .get(b"Subtype")
                .ok()
                .and_then(|o| o.as_name().ok())
                == Some(b"Image");
            if is_image {
                let is_mask = stream
                    .dict
                    .get(b"ImageMask")
                    .ok()
                    .and_then(|o| o.as_bool().ok())
                    .unwrap_or(false);
                if !is_mask {
                    ids.push(obj_id);
                }
            }
        }
    }
    ids
}
