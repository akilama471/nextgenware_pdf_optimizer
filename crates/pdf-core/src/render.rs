//! PDF page thumbnail and preview rendering via `hayro`.

use std::sync::Arc;

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};

use crate::error::PdfError;

/// Rendered RGBA8 bitmap for a single PDF page.
#[derive(Debug, Clone)]
pub struct RenderedPage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Straight RGBA8 pixel buffer (`width * height * 4` bytes).
    pub rgba: Vec<u8>,
}

/// Pure-Rust PDF page renderer backed by `hayro`.
pub struct HayroRenderer {
    pdf: Pdf,
    interp_settings: InterpreterSettings,
}

impl HayroRenderer {
    /// Parses `raw_bytes` into a `hayro` PDF renderer.
    ///
    /// # Errors
    /// Returns [`PdfError::Render`] if the PDF cannot be parsed for rendering.
    pub fn new(raw_bytes: Arc<[u8]>) -> Result<Self, PdfError> {
        let data = Arc::new(raw_bytes.to_vec());
        let pdf = Pdf::new(data)
            .map_err(|err| PdfError::Render(format!("failed to parse pdf for rendering: {err:?}")))?;
        Ok(Self {
            pdf,
            interp_settings: InterpreterSettings::default(),
        })
    }

    /// Returns the number of pages visible to the renderer.
    #[must_use]
    pub fn page_count(&self) -> u32 {
        u32::try_from(self.pdf.pages().len()).unwrap_or(u32::MAX)
    }

    /// Renders a 1-based page number scaled so its longest edge is at most `max_edge_px`.
    ///
    /// # Errors
    /// Returns [`PdfError::Render`] if `page_num` is out of range.
    pub fn render_page_fit(&self, page_num: u32, max_edge_px: u32) -> Result<RenderedPage, PdfError> {
        let idx = page_num
            .checked_sub(1)
            .ok_or_else(|| PdfError::Render("page numbers are 1-based".to_owned()))?
            as usize;
        let page = self
            .pdf
            .pages()
            .get(idx)
            .ok_or_else(|| PdfError::Render(format!("page {page_num} out of bounds")))?;

        let (pw, ph) = page.render_dimensions();
        let longest = pw.max(ph).max(1.0);
        let scale = (max_edge_px as f32 / longest).clamp(0.05, 6.0);
        self.render_page_scaled(page, scale)
    }

    /// Renders a 1-based page number at the requested `dpi` (e.g. `150` or `200`),
    /// clamped to a safe maximum pixel edge to keep RAM usage bounded.
    ///
    /// # Errors
    /// Returns [`PdfError::Render`] if `page_num` is out of range.
    pub fn render_page_at_dpi(&self, page_num: u32, dpi: u16) -> Result<RenderedPage, PdfError> {
        let idx = page_num
            .checked_sub(1)
            .ok_or_else(|| PdfError::Render("page numbers are 1-based".to_owned()))?
            as usize;
        let page = self
            .pdf
            .pages()
            .get(idx)
            .ok_or_else(|| PdfError::Render(format!("page {page_num} out of bounds")))?;

        let (pw, ph) = page.render_dimensions();
        let longest = pw.max(ph).max(1.0);
        let raw_scale = f32::from(dpi.clamp(72, 300)) / 72.0;
        let max_scale = 3200.0 / longest;
        let scale = raw_scale.min(max_scale).clamp(0.1, 6.0);
        self.render_page_scaled(page, scale)
    }

    fn render_page_scaled(
        &self,
        page: &hayro::hayro_syntax::page::Page<'_>,
        scale: f32,
    ) -> Result<RenderedPage, PdfError> {
        let cache = RenderCache::new();
        let render_settings = RenderSettings::default();
        let pixmap_settings = PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        };

        let pixmap = render(
            page,
            &cache,
            &self.interp_settings,
            &render_settings,
            &pixmap_settings,
        );
        let width = u32::from(pixmap.width());
        let height = u32::from(pixmap.height());
        let rgba = pixmap.data_as_u8_slice().to_vec();

        Ok(RenderedPage {
            width,
            height,
            rgba,
        })
    }
}
