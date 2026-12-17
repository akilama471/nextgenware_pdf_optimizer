//! Top toolbar with file actions, branding, and theme toggle.

use egui::{Align, Layout, Panel, RichText, Ui};

use crate::app::PdfOptimizerApp;
use crate::theme::ThemePalette;

/// Renders the top application bar.
pub fn show_top_bar(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    Panel::top("top_bar")
        .exact_size(52.0)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.heading(RichText::new("Nextgenware PDFOptimizer").strong().size(18.0));

                ui.separator();

                if ui.button("📂 Open PDF").clicked() {
                    app.pick_and_open_file();
                }

                let has_doc = app.has_document();
                let is_busy = app.is_optimizing();

                if ui
                    .add_enabled(
                        has_doc && !is_busy && app.kept_page_count() > 0,
                        egui::Button::new(
                            RichText::new("⚡ Optimize & Export").color(egui::Color32::WHITE),
                        )
                        .fill(palette.accent),
                    )
                    .clicked()
                {
                    app.pick_and_export_file();
                }

                if has_doc && ui.button("↺ Reset Pages").clicked() {
                    app.reset_pages();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let theme_label = if app.dark_mode { "☀ Light" } else { "🌙 Dark" };
                    if ui.button(theme_label).clicked() {
                        app.toggle_theme(ui.ctx());
                    }

                    if let Some(name) = app.source_file_name() {
                        ui.label(
                            RichText::new(name)
                                .color(palette.muted_text)
                                .small(),
                        );
                    }
                });
            });
        });
}

/// Helper to render a subtle empty-state dropzone when no PDF is open.
pub fn show_empty_state(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    ui.centered_and_justified(|ui| {
        egui::Frame::new()
            .fill(palette.card_bg)
            .stroke(egui::Stroke::new(1.5, palette.card_border))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(32))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.heading(RichText::new("Drop a PDF file here").size(22.0));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Remove pages, rearrange order, reduce black ink, convert to grayscale/B&W, and compress.")
                            .color(palette.muted_text),
                    );
                    ui.add_space(16.0);
                    if ui
                        .button(
                            RichText::new("Browse PDF File...")
                                .color(egui::Color32::WHITE)
                                .size(15.0),
                        )
                        .clicked()
                    {
                        app.pick_and_open_file();
                    }
                });
            });
    });
}
