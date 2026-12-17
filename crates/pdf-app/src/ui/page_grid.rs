//! Reorderable, selectable page thumbnail grid.

use egui::{Color32, CornerRadius, RichText, ScrollArea, Sense, Stroke, Ui, vec2};

use crate::app::PdfOptimizerApp;
use crate::theme::ThemePalette;

/// Renders the page management toolbar and thumbnail grid.
pub fn show_page_grid(ui: &mut Ui, app: &mut PdfOptimizerApp, palette: &ThemePalette) {
    // Action toolbar
    ui.horizontal_wrapped(|ui| {
        if ui.button("Select All").clicked() {
            app.set_all_selected(true);
        }
        if ui.button("Deselect All").clicked() {
            app.set_all_selected(false);
        }
        if ui.button("Select Odd").clicked() {
            app.select_parity(true);
        }
        if ui.button("Select Even").clicked() {
            app.select_parity(false);
        }

        ui.separator();

        let selected_count = app.selected_active_count();
        if ui
            .add_enabled(
                selected_count > 0,
                egui::Button::new(
                    RichText::new(format!("🗑 Remove Selected ({selected_count})"))
                        .color(if selected_count > 0 {
                            palette.danger
                        } else {
                            palette.muted_text
                        }),
                ),
            )
            .clicked()
        {
            app.remove_selected_pages();
        }

        let removed_count = app.removed_page_count();
        if removed_count > 0
            && ui
                .button(format!("↺ Restore Removed ({removed_count})"))
                .clicked()
        {
            app.restore_removed_pages();
        }
    });

    ui.add_space(6.0);
    ui.label(
        RichText::new("Tip: Drag any page card to rearrange its order, or check pages to remove them.")
            .small()
            .color(palette.muted_text),
    );
    ui.add_space(6.0);

    // Collect active (non-removed) indices
    let active_indices: Vec<usize> = app
        .pages
        .iter()
        .enumerate()
        .filter_map(|(idx, p)| (!p.removed).then_some(idx))
        .collect();

    if active_indices.is_empty() {
        ui.centered_and_justified(|ui| {
            ui.label(
                RichText::new("All pages are removed. Click 'Restore Removed' to bring them back.")
                    .color(palette.warning),
            );
        });
        return;
    }

    let card_w = 164.0;
    let card_h = 236.0;
    let avail_w = ui.available_width().max(card_w);
    let cols = ((avail_w / (card_w + 12.0)).floor() as usize).max(1);

    let mut swap_request: Option<(usize, usize)> = None;
    let mut move_delta: Option<(usize, isize)> = None;
    let mut preview_page: Option<u32> = None;

    ScrollArea::vertical().show(ui, |ui| {
        for row_chunk in active_indices.chunks(cols) {
            ui.horizontal(|ui| {
                for (col_pos, &page_idx) in row_chunk.iter().enumerate() {
                    let active_pos = active_indices
                        .iter()
                        .position(|&i| i == page_idx)
                        .unwrap_or(col_pos);
                    let orig_num = app.pages[page_idx].orig_page_num;
                    let selected = app.pages[page_idx].selected;

                    // Lazy thumbnail request when visible
                    app.ensure_thumbnail_requested(orig_num);

                    let bg = if selected {
                        palette.card_selected_bg
                    } else {
                        palette.card_bg
                    };
                    let border = if selected {
                        Stroke::new(2.0, palette.accent)
                    } else {
                        Stroke::new(1.0, palette.card_border)
                    };

                    let frame_resp = egui::Frame::new()
                        .fill(bg)
                        .stroke(border)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.set_width(card_w - 16.0);
                            ui.set_height(card_h - 16.0);

                            // Header row: checkbox + page badge + preview button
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
                                            .small_button("🔍")
                                            .on_hover_text("Preview page")
                                            .clicked()
                                        {
                                            preview_page = Some(orig_num);
                                        }
                                    },
                                );
                            });

                            // Thumbnail area (draggable)
                            let thumb_area_size = vec2(card_w - 20.0, 152.0);
                            let (rect, drag_resp) =
                                ui.allocate_exact_size(thumb_area_size, Sense::click_and_drag());

                            if drag_resp.drag_started() {
                                app.dragged_page_idx = Some(page_idx);
                            }

                            if let Some(tex) = app.thumbnails.get(&orig_num) {
                                let tex_size = tex.resolution_vec2();
                                let scale = (thumb_area_size.x / tex_size.x.max(1.0))
                                    .min(thumb_area_size.y / tex_size.y.max(1.0))
                                    .min(1.0);
                                let draw_size = tex_size * scale;
                                let draw_rect = egui::Rect::from_center_size(rect.center(), draw_size);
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
                                    egui::FontId::proportional(12.0),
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

                            // Footer quick-move buttons
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(active_pos > 0, egui::Button::new("◀").small())
                                    .on_hover_text("Move left")
                                    .clicked()
                                {
                                    move_delta = Some((page_idx, -1));
                                }
                                if ui
                                    .add_enabled(
                                        active_pos + 1 < active_indices.len(),
                                        egui::Button::new("▶").small(),
                                    )
                                    .on_hover_text("Move right")
                                    .clicked()
                                {
                                    move_delta = Some((page_idx, 1));
                                }
                            });
                        });

                    let _ = frame_resp;
                }
            });
            ui.add_space(6.0);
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

    if let Some(p) = preview_page {
        app.open_preview_for_page(p);
    }
}
