//! Top toolbar with file actions, branding, and theme toggle.

use egui::{Align, Layout, Panel, RichText, Ui};
use egui_phosphor::regular as icons;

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

                if ui.button(format!("{} Open PDF", icons::FOLDER_OPEN)).clicked() {
                    app.pick_and_open_file();
                }

                let has_doc = app.has_document();
                let is_busy = app.is_optimizing();
                let can_export = has_doc && !is_busy && app.kept_page_count() > 0;

                if ui
                    .add_enabled(
                        can_export,
                        egui::Button::new(
                            RichText::new(format!("{} Save PDF", icons::FLOPPY_DISK))
                                .color(egui::Color32::WHITE)
                                .strong(),
                        )
                        .fill(palette.accent),
                    )
                    .on_hover_text("Optimize and save as a new PDF file")
                    .clicked()
                {
                    app.pick_and_export_file();
                }

                if ui
                    .add_enabled(
                        can_export,
                        egui::Button::new(format!("{} Print", icons::PRINTER)),
                    )
                    .on_hover_text("Optimize and send directly to printer")
                    .clicked()
                {
                    app.print_optimized_pdf();
                }

                if has_doc
                    && ui
                        .button(format!(
                            "{} Reset Pages",
                            icons::ARROW_COUNTER_CLOCKWISE
                        ))
                        .clicked()
                {
                    app.reset_pages();
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let theme_label = if app.dark_mode {
                        format!("{} Light", icons::SUN)
                    } else {
                        format!("{} Dark", icons::MOON)
                    };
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

/// Renders an improved, interactive PDF drag-and-drop zone when no file is open.
pub fn show_empty_state(
    ui: &mut Ui,
    app: &mut PdfOptimizerApp,
    palette: &ThemePalette,
    is_dragging_file: bool,
) {
    let avail = ui.available_size();
    let box_w = (avail.x * 0.72).clamp(340.0, 560.0);

    ui.centered_and_justified(|ui| {
        let fill = if is_dragging_file {
            palette.card_selected_bg
        } else {
            palette.card_bg
        };
        let border = if is_dragging_file {
            egui::Stroke::new(2.5, palette.accent)
        } else {
            egui::Stroke::new(1.5, palette.card_border)
        };

        egui::Frame::new()
            .fill(fill)
            .stroke(border)
            .corner_radius(egui::CornerRadius::same(16))
            .inner_margin(egui::Margin::symmetric(36, 40))
            .show(ui, |ui| {
                ui.set_width(box_w);
                ui.vertical_centered(|ui| {
                    let badge_bg = if is_dragging_file {
                        palette.accent
                    } else {
                        palette.card_selected_bg
                    };
                    let badge_fg = if is_dragging_file {
                        egui::Color32::WHITE
                    } else {
                        palette.accent
                    };
                    let icon = if is_dragging_file {
                        icons::UPLOAD_SIMPLE
                    } else {
                        icons::FILE_PDF
                    };
                    egui::Frame::new()
                        .fill(badge_bg)
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.label(RichText::new(icon).size(34.0).color(badge_fg));
                        });
                    ui.add_space(12.0);

                    let title = if is_dragging_file {
                        "Release to Open PDF"
                    } else {
                        "Drag & Drop Your PDF Here"
                    };
                    ui.heading(
                        RichText::new(title)
                            .size(22.0)
                            .strong()
                            .color(if is_dragging_file {
                                palette.accent
                            } else {
                                ui.visuals().text_color()
                            }),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Remove pages | Rearrange order | Grayscale & B&W | Reduce black ink | Compress",
                        )
                        .color(palette.muted_text),
                    );
                    ui.add_space(22.0);

                    let btn = egui::Button::new(
                        RichText::new(format!("{}  Browse PDF File", icons::FOLDER_OPEN))
                            .color(egui::Color32::WHITE)
                            .size(15.0)
                            .strong(),
                    )
                    .fill(palette.accent)
                    .corner_radius(egui::CornerRadius::same(8))
                    .min_size(egui::vec2(200.0, 40.0));

                    if ui.add(btn).clicked() {
                        app.pick_and_open_file();
                    }

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("100% local & private - processed directly on your device")
                            .small()
                            .color(palette.muted_text),
                    );
                });
            });
    });
}

/// Renders a translucent drop overlay when dragging a PDF over an already-open document.
pub fn show_drag_overlay(ctx: &egui::Context, palette: &ThemePalette) {
    let screen_rect = ctx.content_rect();
    egui::Area::new(egui::Id::NULL.with("pdf_drag_overlay"))
        .fixed_pos(screen_rect.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen_rect.size());
            ui.painter().rect_filled(
                screen_rect,
                0.0,
                egui::Color32::from_rgba_unmultiplied(15, 23, 42, 190),
            );
            ui.painter().rect_stroke(
                screen_rect.shrink(16.0),
                14.0,
                egui::Stroke::new(3.0, palette.accent),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                screen_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("{}  Drop PDF to Open", icons::UPLOAD_SIMPLE),
                egui::FontId::proportional(26.0),
                egui::Color32::WHITE,
            );
        });
}
