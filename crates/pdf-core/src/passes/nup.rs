//! N-up (2 pages or 4 pages per sheet) PDF imposition pass.

use image::{Rgba, RgbaImage};
use image::imageops::{FilterType, overlay, resize};
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

use crate::config::{OptimizationConfig, PagesPerSheet};
use crate::error::PdfError;
use crate::passes::page_layout::read_page_box;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};
use crate::render::RenderedPage;

/// Arranges 2 or 4 source pages onto each output sheet using Form XObjects,
/// preserving crisp vector text and graphics.
pub struct NUpPass;

impl OptimizationPass for NUpPass {
    fn name(&self) -> &'static str {
        "N-Up Page Imposition"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        config.pages_per_sheet != PagesPerSheet::One
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        let n = config.pages_per_sheet.count();
        if n <= 1 {
            return Ok(PassStats::default());
        }

        let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        if page_ids.is_empty() {
            return Ok(PassStats::default());
        }

        let (_, _, sheet_w, sheet_h) = read_page_box(doc, page_ids[0]);
        let (cols, rows) = grid_dimensions(config.pages_per_sheet, sheet_w, sheet_h);
        let catalog_pages_id = doc.catalog()?.get(b"Pages")?.as_reference()?;

        let mut new_page_ids: Vec<Object> = Vec::with_capacity(page_ids.len().div_ceil(n));
        let chunks: Vec<&[ObjectId]> = page_ids.chunks(n).collect();
        let total_chunks = chunks.len();

        for (chunk_idx, chunk) in chunks.into_iter().enumerate() {
            ctx.check_cancelled()?;

            let mut xobject_dict = Dictionary::new();
            let mut ops: Vec<Operation> = Vec::with_capacity(chunk.len() * 4);

            let margin = 12.0_f64;
            let gutter = 8.0_f64;
            let usable_w = (sheet_w - 2.0 * margin - gutter * (cols as f64 - 1.0)).max(10.0);
            let usable_h = (sheet_h - 2.0 * margin - gutter * (rows as f64 - 1.0)).max(10.0);
            let cell_w = usable_w / cols as f64;
            let cell_h = usable_h / rows as f64;

            for (slot, &src_page_id) in chunk.iter().enumerate() {
                let (x0, y0, src_w, src_h) = read_page_box(doc, src_page_id);
                let resources = read_page_resources(doc, src_page_id);
                let raw_content = doc.get_page_content(src_page_id);

                let form_dict = dictionary! {
                    "Type" => "XObject",
                    "Subtype" => "Form",
                    "FormType" => 1,
                    "BBox" => vec![
                        Object::Real(x0),
                        Object::Real(y0),
                        Object::Real(x0 + src_w),
                        Object::Real(y0 + src_h),
                    ],
                    "Resources" => resources,
                };
                let mut form_stream = Stream::new(form_dict, raw_content);
                let _ = form_stream.compress();
                let form_id = doc.add_object(form_stream);

                let form_name = format!("P{slot}");
                xobject_dict.set(form_name.as_bytes(), Object::Reference(form_id));

                let col = slot % cols;
                let row = slot / cols;
                let cell_x = margin + col as f64 * (cell_w + gutter);
                // PDF Y=0 is at the bottom, so row 0 is at the top of the sheet.
                let cell_y = sheet_h - margin - (row + 1) as f64 * cell_h - row as f64 * gutter;

                let scale = (cell_w / src_w.max(1.0)).min(cell_h / src_h.max(1.0));
                let dx = cell_x + (cell_w - src_w * scale) * 0.5 - x0 * scale;
                let dy = cell_y + (cell_h - src_h * scale) * 0.5 - y0 * scale;

                ops.push(Operation::new("q", vec![]));
                ops.push(Operation::new(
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
                ops.push(Operation::new("Do", vec![Object::Name(form_name.into_bytes())]));
                ops.push(Operation::new("Q", vec![]));
            }

            let content = Content { operations: ops };
            let encoded = content.encode().unwrap_or_default();
            let mut content_stream = Stream::new(dictionary! {}, encoded);
            let _ = content_stream.compress();
            let content_id = doc.add_object(content_stream);

            let new_page_dict = dictionary! {
                "Type" => "Page",
                "Parent" => catalog_pages_id,
                "MediaBox" => vec![
                    Object::Real(0.0),
                    Object::Real(0.0),
                    Object::Real(sheet_w),
                    Object::Real(sheet_h),
                ],
                "Resources" => dictionary! {
                    "XObject" => xobject_dict,
                },
                "Contents" => content_id,
            };
            let new_page_id = doc.add_object(new_page_dict);
            new_page_ids.push(Object::Reference(new_page_id));

            if total_chunks > 0 {
                ctx.report_pass_progress((chunk_idx + 1) as f32 / total_chunks as f32);
            }
        }

        if let Ok(pages_dict) = doc
            .get_object_mut(catalog_pages_id)
            .and_then(Object::as_dict_mut)
        {
            pages_dict.set("Kids", Object::Array(new_page_ids.clone()));
            pages_dict.set("Count", Object::Integer(new_page_ids.len() as i64));
        }

        Ok(PassStats {
            pages_processed: page_ids.len() as u32,
            objects_modified: new_page_ids.len() as u32,
            note: format!(
                "imposed {} pages into {} sheets ({n}-up)",
                page_ids.len(),
                new_page_ids.len()
            ),
        })
    }
}

/// Returns `(cols, rows)` for a sheet of `(sheet_w, sheet_h)`.
#[must_use]
pub fn grid_dimensions(pages_per_sheet: PagesPerSheet, sheet_w: f64, sheet_h: f64) -> (usize, usize) {
    match pages_per_sheet {
        PagesPerSheet::One => (1, 1),
        PagesPerSheet::Two => {
            if sheet_w > sheet_h {
                (2, 1)
            } else {
                (1, 2)
            }
        }
        PagesPerSheet::Four => (2, 2),
    }
}

fn read_page_resources(doc: &Document, page_id: ObjectId) -> Object {
    let mut current = Some(page_id);
    while let Some(id) = current {
        if let Ok(dict) = doc.get_object(id).and_then(Object::as_dict) {
            if let Ok(res) = dict.get(b"Resources") {
                return res.clone();
            }
            current = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
        } else {
            break;
        }
    }
    Object::Dictionary(Dictionary::new())
}

/// Composites `pages` (1..=4 rendered bitmaps) into a single N-up preview sheet.
#[must_use]
pub fn apply_nup_to_rgba(
    pages: &[RenderedPage],
    pages_per_sheet: PagesPerSheet,
    sheet_w_px: u32,
    sheet_h_px: u32,
) -> RenderedPage {
    if pages_per_sheet == PagesPerSheet::One || pages.is_empty() {
        return pages.first().cloned().unwrap_or(RenderedPage {
            width: sheet_w_px.max(1),
            height: sheet_h_px.max(1),
            rgba: vec![255; (sheet_w_px.max(1) * sheet_h_px.max(1) * 4) as usize],
        });
    }

    let cw = sheet_w_px.max(1);
    let ch = sheet_h_px.max(1);
    let (cols, rows) = grid_dimensions(pages_per_sheet, f64::from(cw), f64::from(ch));

    let margin = (f64::from(cw.max(ch)) * 0.02).round();
    let gutter = (f64::from(cw.max(ch)) * 0.015).round();
    let usable_w = (f64::from(cw) - 2.0 * margin - gutter * (cols as f64 - 1.0)).max(8.0);
    let usable_h = (f64::from(ch) - 2.0 * margin - gutter * (rows as f64 - 1.0)).max(8.0);
    let cell_w = usable_w / cols as f64;
    let cell_h = usable_h / rows as f64;

    let mut canvas = RgbaImage::from_pixel(cw, ch, Rgba([255, 255, 255, 255]));

    for (slot, page) in pages.iter().take(pages_per_sheet.count()).enumerate() {
        let Some(src_img) = RgbaImage::from_raw(page.width, page.height, page.rgba.clone()) else {
            continue;
        };
        let col = slot % cols;
        let row = slot / cols;
        let cell_x = margin + col as f64 * (cell_w + gutter);
        // Image coordinates have Y=0 at the top.
        let cell_y = margin + row as f64 * (cell_h + gutter);

        let scale = (cell_w / f64::from(page.width.max(1)))
            .min(cell_h / f64::from(page.height.max(1)));
        let scaled_w = (f64::from(page.width) * scale).round().max(1.0) as u32;
        let scaled_h = (f64::from(page.height) * scale).round().max(1.0) as u32;
        let scaled = resize(&src_img, scaled_w, scaled_h, FilterType::Triangle);

        let dx = (cell_x + (cell_w - f64::from(scaled_w)) * 0.5).round() as i64;
        let dy = (cell_y + (cell_h - f64::from(scaled_h)) * 0.5).round() as i64;
        overlay(&mut canvas, &scaled, dx, dy);
    }

    RenderedPage {
        width: cw,
        height: ch,
        rgba: canvas.into_raw(),
    }
}
