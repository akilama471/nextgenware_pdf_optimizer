//! Large center preview stage with live Color Mode & Ink Saver rendering.

use egui::{RichText, ScrollArea, Ui};
use egui_phosphor::regular as icons;

use crate::app::{PdfOptimizerApp, PreviewViewMode};
use crate::theme::ThemePalette;

/// Renders the large center preview of the currently selected page.
pub fn show_center_preview(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    // Top preview toolbar
    ui.horizontal_wrapped(|ui| {
        if ui.button(format!("{} Prev", icons::CARET_LEFT)).clicked() {
            app.step_active_preview_page(-1);
        }

        let page_label = app
            .active_preview_page
            .map_or_else(|| "No page".to_owned(), |p| format!("Page #{p}"));
        ui.label(RichText::new(page_label).strong());

        if ui.button(format!("Next {}", icons::CARET_RIGHT)).clicked() {
            app.step_active_preview_page(1);
        }

        ui.separator();

        ui.selectable_value(
            &mut app.preview_view_mode,
            PreviewViewMode::Optimized,
            "Optimized",
        );
        ui.selectable_value(
            &mut app.preview_view_mode,
            PreviewViewMode::SideBySide,
            "Before / After",
        );
        ui.selectable_value(
            &mut app.preview_view_mode,
            PreviewViewMode::Original,
            "Original",
        );

        ui.separator();

        if ui.small_button(icons::MINUS).on_hover_text("Zoom out").clicked() {
            app.preview_zoom = (app.preview_zoom - 0.15).max(0.4);
        }
        if ui.small_button("Fit").on_hover_text("Reset zoom").clicked() {
            app.preview_zoom = 1.0;
        }
        if ui.small_button(icons::PLUS).on_hover_text("Zoom in").clicked() {
            app.preview_zoom = (app.preview_zoom + 0.15).min(2.5);
        }
        ui.label(
            RichText::new(format!("{:.0}%", app.preview_zoom * 100.0))
                .small()
                .color(palette.muted_text),
        );
    });

    ui.separator();

    let Some(preview) = app.preview_state.as_ref() else {
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new("Rendering page preview...").color(palette.muted_text));
        });
        return;
    };

    let avail = ui.available_size();
    let zoom = app.preview_zoom;

    ScrollArea::both().show(ui, |ui| match app.preview_view_mode {
        PreviewViewMode::Optimized => {
            let tex = &preview.after_tex;
            let size = fit_size(tex.resolution_vec2(), avail.x - 16.0, avail.y - 16.0) * zoom;
            ui.centered_and_justified(|ui| {
                let resp = ui.image((tex.id(), size));
                ui.painter().rect_stroke(
                    resp.rect,
                    0.0,
                    egui::Stroke::new(1.0, palette.card_border),
                    egui::StrokeKind::Outside,
                );
            });
        }
        PreviewViewMode::Original => {
            let tex = &preview.before_tex;
            let size = fit_size(tex.resolution_vec2(), avail.x - 16.0, avail.y - 16.0) * zoom;
            ui.centered_and_justified(|ui| {
                let resp = ui.image((tex.id(), size));
                ui.painter().rect_stroke(
                    resp.rect,
                    0.0,
                    egui::Stroke::new(1.0, palette.card_border),
                    egui::StrokeKind::Outside,
                );
            });
        }
        PreviewViewMode::SideBySide => {
            let half_w = ((avail.x - 28.0) * 0.5).max(160.0);
            let max_h = (avail.y - 36.0).max(180.0);
            ui.columns(2, |cols| {
                cols[0].vertical_centered(|ui| {
                    ui.label(RichText::new("Original").strong().color(palette.muted_text));
                    let tex = &preview.before_tex;
                    let size = fit_size(tex.resolution_vec2(), half_w, max_h) * zoom;
                    let resp = ui.image((tex.id(), size));
                    ui.painter().rect_stroke(
                        resp.rect,
                        0.0,
                        egui::Stroke::new(1.0, palette.card_border),
                        egui::StrokeKind::Outside,
                    );
                });
                cols[1].vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Optimized Preview")
                            .strong()
                            .color(palette.accent),
                    );
                    let tex = &preview.after_tex;
                    let size = fit_size(tex.resolution_vec2(), half_w, max_h) * zoom;
                    let resp = ui.image((tex.id(), size));
                    ui.painter().rect_stroke(
                        resp.rect,
                        0.0,
                        egui::Stroke::new(1.0, palette.accent),
                        egui::StrokeKind::Outside,
                    );
                });
            });
        }
    });
}

fn fit_size(orig: egui::Vec2, max_w: f32, max_h: f32) -> egui::Vec2 {
    if orig.x <= 0.0 || orig.y <= 0.0 {
        return egui::vec2(max_w.max(100.0), max_h.max(100.0));
    }
    let scale = (max_w / orig.x).min(max_h / orig.y);
    orig * scale.max(0.05)
}
