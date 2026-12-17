//! Left-aligned page thumbnail sidebar with selection, removal, and drag-and-drop reordering.

use egui::{Color32, CornerRadius, Panel, RichText, ScrollArea, Sense, Stroke, Ui, vec2};
use egui_phosphor::regular as icons;

use crate::app::PdfOptimizerApp;
use crate::theme::ThemePalette;

/// Renders the left-aligned sidebar containing scrollable page thumbnails.
pub fn show_left_thumbnail_sidebar(
    ui: &mut Ui,
    app: &mut PdfOptimizerApp,
    palette: &ThemePalette,
) {
    Panel::left("page_thumbnails_sidebar")
        .resizable(true)
        .default_size(225.0)
        .size_range(190.0..=320.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Pages").strong().size(15.0));
                ui.label(
                    RichText::new(format!(
                        "({}/{})",
                        app.kept_page_count(),
                        app.total_page_count()
                    ))
                    .small()
                    .color(palette.muted_text),
                );
            });

            // Compact selection & removal toolbar
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("All").clicked() {
                    app.set_all_selected(true);
                }
                if ui.small_button("None").clicked() {
                    app.set_all_selected(false);
                }
                if ui.small_button("Odd").clicked() {
                    app.select_parity(true);
                }
                if ui.small_button("Even").clicked() {
                    app.select_parity(false);
                }
            });

            ui.horizontal_wrapped(|ui| {
                let selected_count = app.selected_active_count();
                if ui
                    .add_enabled(
                        selected_count > 0,
                        egui::Button::new(
                            RichText::new(format!(
                                "{} Remove ({selected_count})",
                                icons::TRASH
                            ))
                            .color(if selected_count > 0 {
                                palette.danger
                            } else {
                                palette.muted_text
                            }),
                        )
                        .small(),
                    )
                    .clicked()
                {
                    app.remove_selected_pages();
                }

                let removed_count = app.removed_page_count();
                if removed_count > 0
                    && ui
                        .small_button(format!(
                            "{} Restore ({removed_count})",
                            icons::ARROW_COUNTER_CLOCKWISE
                        ))
                        .clicked()
                {
                    app.restore_removed_pages();
                }
            });

            ui.separator();

            let active_indices: Vec<usize> = app
                .pages
                .iter()
                .enumerate()
                .filter_map(|(idx, p)| (!p.removed).then_some(idx))
                .collect();

            if active_indices.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("All pages removed.\nClick Restore to bring them back.")
                            .color(palette.warning),
                    );
                });
                return;
            }

            let mut swap_request: Option<(usize, usize)> = None;
            let mut move_delta: Option<(usize, isize)> = None;
            let mut clicked_preview: Option<u32> = None;

            ScrollArea::vertical().show(ui, |ui| {
                let card_w = (ui.available_width() - 6.0).max(150.0);

                for (active_pos, &page_idx) in active_indices.iter().enumerate() {
                    let orig_num = app.pages[page_idx].orig_page_num;
                    let is_checked = app.pages[page_idx].selected;
                    let is_previewing = app.active_preview_page == Some(orig_num);

                    app.ensure_thumbnail_requested(orig_num);

                    let bg = if is_previewing {
                        palette.card_selected_bg
                    } else {
                        palette.card_bg
                    };
                    let border = if is_previewing {
                        Stroke::new(2.0, palette.accent)
                    } else if is_checked {
                        Stroke::new(1.5, palette.warning)
                    } else {
                        Stroke::new(1.0, palette.card_border)
                    };

                    egui::Frame::new()
                        .fill(bg)
                        .stroke(border)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_width(card_w - 12.0);

                            // Header row: checkbox + page number + quick move buttons
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut app.pages[page_idx].selected, "");
                                ui.label(
                                    RichText::new(format!("Page {}", active_pos + 1))
                                        .strong()
                                        .small(),
                                );
                                if orig_num as usize != active_pos + 1 {
                                    ui.label(
                                        RichText::new(format!("(#{orig_num})"))
                                            .small()
                                            .color(palette.muted_text),
                                    );
                                }

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add_enabled(
                                                active_pos + 1 < active_indices.len(),
                                                egui::Button::new(icons::CARET_DOWN).small(),
                                            )
                                            .on_hover_text("Move down")
                                            .clicked()
                                        {
                                            move_delta = Some((page_idx, 1));
                                        }
                                        if ui
                                            .add_enabled(
                                                active_pos > 0,
                                                egui::Button::new(icons::CARET_UP).small(),
                                            )
                                            .on_hover_text("Move up")
                                            .clicked()
                                        {
                                            move_delta = Some((page_idx, -1));
                                        }
                                    },
                                );
                            });

                            // Thumbnail image (click to preview, drag to reorder)
                            let thumb_area = vec2(card_w - 16.0, 150.0);
                            let (rect, resp) =
                                ui.allocate_exact_size(thumb_area, Sense::click_and_drag());

                            if resp.clicked() {
                                clicked_preview = Some(orig_num);
                            }
                            if resp.drag_started() {
                                app.dragged_page_idx = Some(page_idx);
                            }

                            if let Some(tex) = app.thumbnails.get(&orig_num) {
                                let tex_size = tex.resolution_vec2();
                                let scale = (thumb_area.x / tex_size.x.max(1.0))
                                    .min(thumb_area.y / tex_size.y.max(1.0))
                                    .min(1.0);
                                let draw_size = tex_size * scale;
                                let draw_rect =
                                    egui::Rect::from_center_size(rect.center(), draw_size);
                                ui.put(draw_rect, egui::Image::new((tex.id(), draw_size)));
                            } else {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(4),
                                    Color32::from_gray(40),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "Rendering...",
                                    egui::FontId::proportional(11.0),
                                    palette.muted_text,
                                );
                            }

                            // Drop target highlight
                            if let Some(dragged_idx) = app.dragged_page_idx
                                && dragged_idx != page_idx
                                && ui.rect_contains_pointer(rect)
                            {
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(4),
                                    Stroke::new(2.0, palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                                if ui.input(|i| i.pointer.any_released()) {
                                    swap_request = Some((dragged_idx, page_idx));
                                }
                            }
                        });

                    ui.add_space(4.0);
                }
            });

            if ui.input(|i| i.pointer.any_released()) {
                app.dragged_page_idx = None;
            }

            if let Some((from_idx, to_idx)) = swap_request {
                app.move_page(from_idx, to_idx);
                app.dragged_page_idx = None;
            } else if let Some((idx, delta)) = move_delta {
                app.nudge_active_page(idx, delta);
            }

            if let Some(p) = clicked_preview {
                app.select_preview_page(p);
            }
        });
}
