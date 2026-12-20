//! Right sidebar with color mode, ink saver, and compression controls.

use egui::{ComboBox, Panel, RichText, ScrollArea, Slider, Ui};
use egui_phosphor::regular as icons;
use pdf_core::{
    ColorMode, CompressionOptions, CompressionPreset, InkTarget, PageOrientation, PageSizePreset,
    PagesPerSheet,
};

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

                show_page_layout_section(ui, app, palette);
                ui.add_space(8.0);
                show_color_section(ui, app, palette);
                ui.add_space(8.0);
                show_ink_saver_section(ui, app, palette);
                ui.add_space(8.0);
                show_compression_section(ui, app, palette);
                ui.add_space(12.0);

                let can_export =
                    app.has_document() && !app.is_optimizing() && app.kept_page_count() > 0;

                if ui
                    .add_enabled(
                        can_export,
                        egui::Button::new(
                            RichText::new(format!("{}  Save Optimized PDF", icons::FLOPPY_DISK))
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(palette.accent)
                        .min_size(egui::vec2(ui.available_width(), 36.0)),
                    )
                    .clicked()
                {
                    app.pick_and_export_file();
                }

                ui.add_space(6.0);

                if ui
                    .add_enabled(
                        can_export,
                        egui::Button::new(
                            RichText::new(format!("{}  Direct Print", icons::PRINTER)).strong(),
                        )
                        .min_size(egui::vec2(ui.available_width(), 32.0)),
                    )
                    .clicked()
                {
                    app.print_optimized_pdf();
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

fn show_page_layout_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    let title = format!("{}  Page Size & Orientation", icons::FRAME_CORNERS);
    section_card(ui, palette, &title, |ui| {
        let size_label = |s: PageSizePreset| -> &'static str {
            match s {
                PageSizePreset::Original => "Original",
                PageSizePreset::A4 => "A4 (210 x 297 mm)",
                PageSizePreset::Letter => "Letter (8.5 x 11 in)",
                PageSizePreset::Legal => "Legal (8.5 x 14 in)",
                PageSizePreset::A3 => "A3 (297 x 420 mm)",
                PageSizePreset::A5 => "A5 (148 x 210 mm)",
            }
        };

        ComboBox::from_label("Page Size")
            .selected_text(size_label(app.page_size))
            .show_ui(ui, |ui| {
                for preset in [
                    PageSizePreset::Original,
                    PageSizePreset::A4,
                    PageSizePreset::Letter,
                    PageSizePreset::Legal,
                    PageSizePreset::A3,
                    PageSizePreset::A5,
                ] {
                    ui.selectable_value(&mut app.page_size, preset, size_label(preset));
                }
            });

        ui.add_space(4.0);
        ui.label(RichText::new("Orientation").small().color(palette.muted_text));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut app.page_orientation, PageOrientation::Original, "Original");
            ui.selectable_value(&mut app.page_orientation, PageOrientation::Portrait, "Portrait");
            ui.selectable_value(
                &mut app.page_orientation,
                PageOrientation::Landscape,
                "Landscape",
            );
        });

        ui.add_space(4.0);
        ui.label(
            RichText::new("Pages per Sheet (Quick N-up)")
                .small()
                .color(palette.muted_text),
        );
        ui.horizontal(|ui| {
            ui.selectable_value(&mut app.pages_per_sheet, PagesPerSheet::One, "1 (Normal)");
            ui.selectable_value(&mut app.pages_per_sheet, PagesPerSheet::Two, "2-up");
            ui.selectable_value(&mut app.pages_per_sheet, PagesPerSheet::Four, "4-up");
        });
    });
}

fn show_color_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    let title = format!("{}  Color Mode", icons::PALETTE);
    section_card(ui, palette, &title, |ui| {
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

        ui.add_space(4.0);
        ui.checkbox(
            &mut app.print_safe_rasterize,
            "Print-safe exact render (browser-style)",
        )
        .on_hover_text("Composites each page at print DPI so transparent diagrams & masks always match the preview");

        if app.print_safe_rasterize {
            ui.add(
                Slider::new(&mut app.rasterize_dpi, 120..=300)
                    .suffix(" DPI")
                    .text("Print DPI"),
            );
        }
    });
}

fn show_ink_saver_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    let title = format!("{}  Black Ink Saver", icons::DROP_HALF);
    section_card(ui, palette, &title, |ui| {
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

        let mut images_only = app.ink_target == InkTarget::ImagesOnly;
        if ui
            .checkbox(&mut images_only, "Images only (keep text crisp)")
            .on_hover_text("Apply ink reduction only to embedded images, leaving vector text solid black")
            .changed()
        {
            app.ink_target = if images_only {
                InkTarget::ImagesOnly
            } else {
                InkTarget::All
            };
        }
    });
}

fn show_compression_section(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    let title = format!("{}  PDF Compression", icons::ARCHIVE);
    section_card(ui, palette, &title, |ui| {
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
