//! Browser-style composited page rendering pass for exact visual output.

use std::sync::Arc;

use image::{DynamicImage, GrayImage, RgbImage};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, ObjectId, Stream, dictionary};

use crate::config::{ColorMode, InkTarget, OptimizationConfig};
use crate::error::PdfError;
use crate::passes::color_mode::apply_color_mode_to_rgba;
use crate::passes::image_util::{encode_pdf_image, floyd_steinberg_bw};
use crate::passes::ink_saver::apply_ink_reduction_to_rgba;
use crate::passes::page_layout::read_page_box;
use crate::pipeline::{OptimizationPass, PassStats, PipelineContext};
use crate::render::HayroRenderer;

/// Returns `true` when the browser-style composited raster pipeline should
/// handle Color Mode and Ink Saver instead of raw stream rewriting.
#[must_use]
pub(crate) fn is_composited_active(config: &OptimizationConfig) -> bool {
    config.print_safe_rasterize
        && config.ink_target == InkTarget::All
        && (!matches!(config.color_mode, ColorMode::Original)
            || config.black_ink_reduction_percent > 0)
}

/// Renders each page via [`HayroRenderer`] (resolving all `/SMask`, `/Mask`,
/// `/ICCBased`, and transparency groups identically to the preview), applies
/// Color Mode & Ink Saver to the composited bitmap, and embeds the clean page.
pub struct CompositedRenderPass;

impl OptimizationPass for CompositedRenderPass {
    fn name(&self) -> &'static str {
        "Print-Safe Page Compositing"
    }

    fn is_enabled(&self, config: &OptimizationConfig) -> bool {
        is_composited_active(config)
    }

    fn apply(
        &self,
        doc: &mut Document,
        config: &OptimizationConfig,
        ctx: &mut PipelineContext<'_>,
    ) -> Result<PassStats, PdfError> {
        ctx.check_cancelled()?;

        let mut raw_pdf = Vec::new();
        doc.save_to(&mut raw_pdf).map_err(|source| PdfError::Io {
            path: std::path::PathBuf::from("<memory>"),
            source,
        })?;
        let renderer = HayroRenderer::new(Arc::from(raw_pdf))?;

        let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        let total = page_ids.len();
        let jpeg_quality = config
            .compression
            .resolve()
            .map_or(85, |o| o.jpeg_quality.max(75));

        for (idx, page_id) in page_ids.into_iter().enumerate() {
            ctx.check_cancelled()?;
            let (_, _, w_pt, h_pt) = read_page_box(doc, page_id);
            let mut rendered = renderer.render_page_at_dpi((idx + 1) as u32, config.rasterize_dpi)?;

            let mut img = match config.color_mode {
                ColorMode::BlackAndWhite { threshold, dither: true } => {
                    apply_color_mode_to_rgba(&mut rendered.rgba, ColorMode::Grayscale);
                    let mut gray = rgba_to_luma(&rendered.rgba, rendered.width, rendered.height);
                    floyd_steinberg_bw(&mut gray, threshold);
                    let mut rgba_bw = luma_to_rgba(&gray);
                    apply_ink_reduction_to_rgba(&mut rgba_bw, config.black_ink_reduction_percent);
                    DynamicImage::ImageLuma8(rgba_to_luma(
                        &rgba_bw,
                        rendered.width,
                        rendered.height,
                    ))
                }
                ColorMode::Grayscale | ColorMode::BlackAndWhite { dither: false, .. } => {
                    apply_color_mode_to_rgba(&mut rendered.rgba, config.color_mode);
                    apply_ink_reduction_to_rgba(
                        &mut rendered.rgba,
                        config.black_ink_reduction_percent,
                    );
                    DynamicImage::ImageLuma8(rgba_to_luma(
                        &rendered.rgba,
                        rendered.width,
                        rendered.height,
                    ))
                }
                ColorMode::Original => {
                    apply_ink_reduction_to_rgba(
                        &mut rendered.rgba,
                        config.black_ink_reduction_percent,
                    );
                    DynamicImage::ImageRgb8(rgba_to_rgb(
                        &rendered.rgba,
                        rendered.width,
                        rendered.height,
                    ))
                }
            };

            let use_jpeg = !matches!(config.color_mode, ColorMode::BlackAndWhite { .. });
            let mut img_stream = Stream::new(dictionary! {}, Vec::new());
            if encode_pdf_image(&mut img_stream, &img, use_jpeg, jpeg_quality).is_none() {
                // Fallback to FlateDecode if JPEG encoding fails
                let _ = encode_pdf_image(&mut img_stream, &img, false, jpeg_quality);
            }
            let _ = &mut img;
            let img_id = doc.add_object(img_stream);

            let content = Content {
                operations: vec![
                    Operation::new("q", vec![]),
                    Operation::new(
                        "cm",
                        vec![
                            Object::Real(w_pt),
                            Object::Real(0.0),
                            Object::Real(0.0),
                            Object::Real(h_pt),
                            Object::Real(0.0),
                            Object::Real(0.0),
                        ],
                    ),
                    Operation::new("Do", vec!["Im0".into()]),
                    Operation::new("Q", vec![]),
                ],
            };
            let encoded = content.encode().unwrap_or_default();
            doc.change_page_content(page_id, encoded)?;

            if let Ok(dict) = doc.get_object_mut(page_id).and_then(Object::as_dict_mut) {
                dict.set(
                    "Resources",
                    dictionary! {
                        "XObject" => dictionary! {
                            "Im0" => img_id,
                        },
                    },
                );
                dict.set(
                    "MediaBox",
                    vec![
                        Object::Real(0.0),
                        Object::Real(0.0),
                        Object::Real(w_pt),
                        Object::Real(h_pt),
                    ],
                );
                dict.remove(b"CropBox");
            }

            if total > 0 {
                ctx.report_pass_progress((idx + 1) as f32 / total as f32);
            }
        }

        doc.prune_objects();

        Ok(PassStats {
            pages_processed: total as u32,
            objects_modified: total as u32,
            note: format!("composited {total} pages at {} DPI", config.rasterize_dpi),
        })
    }
}

fn rgba_to_luma(rgba: &[u8], width: u32, height: u32) -> GrayImage {
    let mut out = Vec::with_capacity((width as usize) * (height as usize));
    for px in rgba.as_chunks::<4>().0 {
        out.push(px[0]);
    }
    GrayImage::from_raw(width, height, out).unwrap_or_else(|| GrayImage::new(width, height))
}

fn luma_to_rgba(gray: &GrayImage) -> Vec<u8> {
    let mut out = Vec::with_capacity(gray.as_raw().len() * 4);
    for &g in gray.as_raw() {
        out.extend_from_slice(&[g, g, g, 255]);
    }
    out
}

fn rgba_to_rgb(rgba: &[u8], width: u32, height: u32) -> RgbImage {
    let mut out = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[0], px[1], px[2]]);
    }
    RgbImage::from_raw(width, height, out).unwrap_or_else(|| RgbImage::new(width, height))
}
