//! Bottom status bar showing file metrics, progress, and savings.

use egui::{Panel, ProgressBar, RichText, Ui};

use crate::app::PdfOptimizerApp;
use crate::theme::ThemePalette;
use crate::ui::format_bytes;

/// Renders the bottom status bar.
pub fn show_status_bar(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    Panel::bottom("status_bar")
        .exact_size(34.0)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if let Some((pass_name, progress)) = app.optimize_progress() {
                    ui.add(
                        ProgressBar::new(progress)
                            .desired_width(220.0)
                            .text(format!("{pass_name} ({:.0}%)", progress * 100.0)),
                    );
                    if ui.small_button("Cancel").clicked() {
                        app.cancel_optimization();
                    }
                    ui.separator();
                }

                if app.has_document() {
                    let orig = app.original_size_bytes() as u64;
                    ui.label(format!(
                        "Pages: {} / {} kept",
                        app.kept_page_count(),
                        app.total_page_count()
                    ));
                    ui.separator();
                    ui.label(format!("Original: {}", format_bytes(orig)));

                    if let Some(out_bytes) = app.last_output_bytes() {
                        ui.separator();
                        let saved_pct = if orig > 0 {
                            (1.0 - (out_bytes as f64 / orig as f64)) * 100.0
                        } else {
                            0.0
                        };
                        let color = if saved_pct >= 0.0 {
                            palette.success
                        } else {
                            palette.warning
                        };
                        ui.label(
                            RichText::new(format!(
                                "Output: {} ({:+.1}%)",
                                format_bytes(out_bytes),
                                -saved_pct
                            ))
                            .color(color)
                            .strong(),
                        );
                    }
                } else {
                    ui.label(RichText::new("Ready - open a PDF to begin").color(palette.muted_text));
                }

                if let Some(status) = app.status_message() {
                    ui.separator();
                    ui.label(RichText::new(status).color(palette.muted_text));
                }
            });
        });
}
