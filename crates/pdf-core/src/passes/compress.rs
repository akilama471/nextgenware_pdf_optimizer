//! Starter-level and lossless PDF compression pass.

use image::imageops::FilterType;
use lopdf::{Document, Object};

use crate::config::OptimizationConfig;
use crate::error::PdfError;
use crate::passes::collect_image_xobject_ids;
use crate::passes::image_util::{decode_pdf_image, encode_pdf_image};
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};

/// Prunes unused PDF objects, strips optional metadata, recompresses streams,
/// and optionally downsamples & JPEG-recompresses large embedded images.
pub struct CompressionPass;

impl OptimizationPass for CompressionPass {
    fn name(&self) -> &'static str {
        "PDF Compression"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        config.compression.resolve().is_some()
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        let Some(opts) = config.compression.resolve() else {
            return Ok(PassStats::default());
        };

        ctx.check_cancelled()?;
        let mut modified = 0u32;

        if opts.strip_metadata {
            doc.trailer.remove(b"Info");
            if let Ok(catalog) = doc.catalog_mut() {
                catalog.remove(b"Metadata");
            }
            let page_ids: Vec<_> = doc.get_pages().into_values().collect();
            for page_id in page_ids {
                if let Ok(dict) = doc.get_object_mut(page_id).and_then(Object::as_dict_mut) {
                    dict.remove(b"Thumb");
                }
            }
            modified += 1;
        }

        // Image downsampling & JPEG re-encoding
        if opts.max_image_dpi.is_some() || opts.jpeg_quality < 95 {
            let image_ids = collect_image_xobject_ids(doc);
            let total_imgs = image_ids.len();
            // Heuristic max pixel dimension corresponding to target DPI on a standard 11" page
            let max_dim = opts
                .max_image_dpi
                .map(|dpi| (u32::from(dpi) * 11).max(300));

            for (idx, obj_id) in image_ids.into_iter().enumerate() {
                ctx.check_cancelled()?;
                if let Some(decoded) = doc
                    .get_object(obj_id)
                    .ok()
                    .and_then(|o| o.as_stream().ok())
                    .and_then(|s| decode_pdf_image(s, &doc.objects))
                    && let Ok(stream) = doc.get_object_mut(obj_id).and_then(Object::as_stream_mut)
                {
                    let mut img = decoded.image;
                    let mut resized = false;
                    if let Some(limit) = max_dim {
                        let (w, h) = (img.width(), img.height());
                        if w > limit || h > limit {
                            img = img.resize(limit, limit, FilterType::Triangle);
                            resized = true;
                        }
                    }

                    // Re-encode large raw/flate images or resized JPEGs
                    let orig_len = stream.content.len();
                    if resized || orig_len > 16 * 1024 {
                        let prev_content = stream.content.clone();
                        let prev_dict = stream.dict.clone();
                        if encode_pdf_image(stream, &img, true, opts.jpeg_quality).is_some() {
                            // Keep new encoding only if it actually saved bytes (or was resized)
                            if !resized && stream.content.len() >= orig_len {
                                stream.set_content(prev_content);
                                stream.dict = prev_dict;
                            } else {
                                modified += 1;
                            }
                        }
                    }
                }
                if total_imgs > 0 {
                    ctx.report_pass_progress(0.6 * ((idx + 1) as f32 / total_imgs as f32));
                }
            }
        }

        ctx.check_cancelled()?;

        if opts.prune_unused_objects {
            let pruned = doc.prune_objects();
            modified += pruned.len() as u32;
            doc.renumber_objects();
        }

        ctx.report_pass_progress(0.85);

        if opts.recompress_streams {
            doc.compress();
        }

        ctx.report_pass_progress(1.0);

        Ok(PassStats {
            pages_processed: doc.get_pages().len() as u32,
            objects_modified: modified,
            note: format!("optimized {modified} objects"),
        })
    }
}
