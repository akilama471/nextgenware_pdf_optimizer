//! Nextgenware PDFOptimizer GUI entry point.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod theme;
mod ui;
mod worker;

use app::PdfOptimizerApp;

fn main() -> eframe::Result {
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Nextgenware PDFOptimizer")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([820.0, 540.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "Nextgenware PDFOptimizer",
        native_options,
        Box::new(|cc| Ok(Box::new(PdfOptimizerApp::new(cc)))),
    )
}
