//! Before / After preview modal window for a single PDF page.

use egui::{RichText, Window};

use crate::app::PdfOptimizerApp;
use crate::theme::ThemePalette;

/// Renders the Before / After preview window when open.
pub fn show_preview_window(ctx: &egui::Context, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    let Some(preview) = app.preview_state.as_ref() else {
        return;
    };

    let page_num = preview.page_num;
    let mut open = true;

    Window::new(format!("Page {page_num} — Before / After Preview"))
        .open(&mut open)
        .resizable(true)
        .default_size([860.0, 560.0])
        .show(ctx, |ui| {
            let Some(preview) = app.preview_state.as_ref() else {
                return;
            };

            let avail = ui.available_size();
            let half_w = ((avail.x - 24.0) * 0.5).max(160.0);
            let max_h = (avail.y - 40.0).max(180.0);

            ui.columns(2, |cols| {
                cols[0].vertical_centered(|ui| {
                    ui.label(RichText::new("Original").strong());
                    let tex = &preview.before_tex;
                    let size = fit_size(tex.resolution_vec2(), half_w, max_h);
                    ui.image((tex.id(), size));
                });

                cols[1].vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Optimized Preview")
                            .strong()
                            .color(palette.accent),
                    );
                    let tex = &preview.after_tex;
                    let size = fit_size(tex.resolution_vec2(), half_w, max_h);
                    ui.image((tex.id(), size));
                });
            });
        });

    if !open {
        app.preview_state = None;
    }
}

fn fit_size(orig: egui::Vec2, max_w: f32, max_h: f32) -> egui::Vec2 {
    if orig.x <= 0.0 || orig.y <= 0.0 {
        return egui::vec2(max_w, max_h);
    }
    let scale = (max_w / orig.x).min(max_h / orig.y).min(1.0);
    orig * scale
}
