//! Right sidebar with color mode, ink saver, and compression controls.

use egui::{ComboBox, Panel, RichText, ScrollArea, Slider, Ui};
use pdf_core::{ColorMode, CompressionOptions, CompressionPreset};

use crate::app::{CompressionPresetChoice, PdfOptimizerApp};
use crate::theme::ThemePalette;

/// Renders the right-hand optimization settings sidebar.
pub fn show_sidebar(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    Panel::right("optimization_sidebar")
        .resizable(true)
        .default_size(290.0)
        .size_range(250.0..=380.0)
        .show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Optimization Settings");
                ui.add_space(6.0);

                show_color_section(ui, app, palette);
                ui.add_space(8.0);
                show_ink_saver_section(ui, app, palette);
                ui.add_space(8.0);
                show_compression_section(ui, app, palette);
                ui.add_space(10.0);

                if app.has_document()
                    && ui
                        .button("🔍 Preview Selected Page")
                        .on_hover_text("Inspect Color Mode & Ink Saver before exporting")
                        .clicked()
                {
                    app.open_preview_for_active_page();
                }
            });
        });
}

fn section_card(ui: &mut Ui, palette: &ThemePalette, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(palette.card_bg)
        .stroke(egui::Stroke::new(1.0, palette.card_border))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.label(RichText::new(title).strong().size(14.0));
            ui.add_space(4.0);
            body(ui);
        });
}

fn show_color_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    section_card(ui, palette, "🎨 Color Mode", |ui| {
        let is_orig = matches!(app.color_mode, ColorMode::Original);
        let is_gray = matches!(app.color_mode, ColorMode::Grayscale);
        let is_bw = matches!(app.color_mode, ColorMode::BlackAndWhite { .. });

        if ui.radio(is_orig, "Original Color").clicked() {
            app.color_mode = ColorMode::Original;
        }
        if ui.radio(is_gray, "Grayscale").clicked() {
            app.color_mode = ColorMode::Grayscale;
        }
        if ui.radio(is_bw, "Black & White (Monochrome)").clicked() {
            app.color_mode = ColorMode::BlackAndWhite {
                threshold: app.bw_threshold,
                dither: app.bw_dither,
            };
        }

        if let ColorMode::BlackAndWhite { threshold, dither } = &mut app.color_mode {
            ui.add_space(4.0);
            ui.add(Slider::new(threshold, 20..=235).text("Threshold"));
            ui.checkbox(dither, "Floyd-Steinberg dithering (images)");
            app.bw_threshold = *threshold;
            app.bw_dither = *dither;
        }
    });
}

fn show_ink_saver_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    section_card(ui, palette, "🖋 Black Ink Saver", |ui| {
        ui.label(
            RichText::new("Reduces dark/black ink density for economical printing.")
                .small()
                .color(palette.muted_text),
        );
        ui.add_space(4.0);
        ui.add(
            Slider::new(&mut app.black_ink_reduction_percent, 0..=70)
                .suffix("%")
                .text("Reduction"),
        );

        let density = 100u8.saturating_sub(app.black_ink_reduction_percent);
        ui.label(
            RichText::new(format!("Max black ink density: {density}%"))
                .small()
                .color(palette.muted_text),
        );
    });
}

fn show_compression_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    section_card(ui, palette, "📦 PDF Compression", |ui| {
        ComboBox::from_label("Preset")
            .selected_text(app.compression_choice.label())
            .show_ui(ui, |ui| {
                for choice in CompressionPresetChoice::ALL {
                    ui.selectable_value(&mut app.compression_choice, choice, choice.label());
                }
            });

        if app.compression_choice == CompressionPresetChoice::Custom {
            ui.add_space(4.0);
            ui.checkbox(&mut app.custom_compression.prune_unused_objects, "Prune unused objects");
            ui.checkbox(&mut app.custom_compression.recompress_streams, "Recompress streams (Flate)");
            ui.checkbox(&mut app.custom_compression.strip_metadata, "Strip metadata & thumbnails");
            ui.add(
                Slider::new(&mut app.custom_compression.jpeg_quality, 30..=95)
                    .text("JPEG Quality"),
            );

            let mut cap_dpi = app.custom_compression.max_image_dpi.is_some();
            if ui.checkbox(&mut cap_dpi, "Downsample large images").changed() {
                app.custom_compression.max_image_dpi = if cap_dpi { Some(150) } else { None };
            }
            if let Some(dpi) = &mut app.custom_compression.max_image_dpi {
                ui.add(Slider::new(dpi, 72..=300).suffix(" DPI").text("Max"));
            }
        } else {
            let desc = match app.compression_choice {
                CompressionPresetChoice::None => "No compression or pruning.",
                CompressionPresetChoice::Lossless => "Prunes unused objects and recompresses streams.",
                CompressionPresetChoice::Starter => "Balanced: lossless cleanup + 150 DPI / 80% JPEG.",
                CompressionPresetChoice::High => "Aggressive: strips metadata + 120 DPI / 65% JPEG.",
                CompressionPresetChoice::Custom => "",
            };
            ui.label(RichText::new(desc).small().color(palette.muted_text));
        }
    });
}

impl CompressionPresetChoice {
    pub const ALL: [Self; 5] = [
        Self::None,
        Self::Lossless,
        Self::Starter,
        Self::High,
        Self::Custom,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Lossless => "Lossless",
            Self::Starter => "Starter (Recommended)",
            Self::High => "High",
            Self::Custom => "Custom",
        }
    }

    #[must_use]
    pub fn into_preset(self, custom: CompressionOptions) -> CompressionPreset {
        match self {
            Self::None => CompressionPreset::None,
            Self::Lossless => CompressionPreset::Lossless,
            Self::Starter => CompressionPreset::Starter,
            Self::High => CompressionPreset::High,
            Self::Custom => CompressionPreset::Custom(custom),
        }
    }
}
