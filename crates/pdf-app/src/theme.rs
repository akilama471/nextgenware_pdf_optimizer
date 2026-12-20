//! Modern light and dark UI theme configuration for Nextgenware PDFOptimizer.

use egui::{Color32, CornerRadius, Margin, Stroke, Style, Theme, Visuals};

/// Semantic color palette for UI components.
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub accent: Color32,
    pub card_bg: Color32,
    pub card_selected_bg: Color32,
    pub card_border: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub muted_text: Color32,
}

impl ThemePalette {
    /// Returns the palette matching the current `dark_mode` setting.
    #[must_use]
    pub const fn for_mode(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                accent: Color32::from_rgb(59, 130, 246),
                card_bg: Color32::from_rgb(30, 34, 42),
                card_selected_bg: Color32::from_rgb(34, 48, 72),
                card_border: Color32::from_rgb(55, 62, 75),
                success: Color32::from_rgb(34, 197, 94),
                warning: Color32::from_rgb(245, 158, 11),
                danger: Color32::from_rgb(239, 68, 68),
                muted_text: Color32::from_rgb(156, 163, 175),
            }
        } else {
            Self {
                accent: Color32::from_rgb(37, 99, 235),
                card_bg: Color32::from_rgb(255, 255, 255),
                card_selected_bg: Color32::from_rgb(239, 246, 255),
                card_border: Color32::from_rgb(220, 224, 232),
                success: Color32::from_rgb(22, 163, 74),
                warning: Color32::from_rgb(217, 119, 6),
                danger: Color32::from_rgb(220, 38, 38),
                muted_text: Color32::from_rgb(107, 114, 128),
            }
        }
    }
}

/// Applies the modern Nextgenware style to the `egui::Context`.
pub fn apply_theme(ctx: &egui::Context, dark_mode: bool) {
    let mut style = Style::default();
    let palette = ThemePalette::for_mode(dark_mode);

    let mut visuals = if dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    if dark_mode {
        visuals.panel_fill = Color32::from_rgb(20, 23, 29);
        visuals.window_fill = Color32::from_rgb(24, 27, 34);
        visuals.extreme_bg_color = Color32::from_rgb(15, 17, 22);
    } else {
        visuals.panel_fill = Color32::from_rgb(244, 246, 250);
        visuals.window_fill = Color32::from_rgb(255, 255, 255);
        visuals.extreme_bg_color = Color32::from_rgb(232, 236, 242);
    }

    visuals.selection.bg_fill = palette.accent;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    let radius = CornerRadius::same(6);
    visuals.widgets.noninteractive.corner_radius = radius;
    visuals.widgets.inactive.corner_radius = radius;
    visuals.widgets.hovered.corner_radius = radius;
    visuals.widgets.active.corner_radius = radius;
    visuals.window_corner_radius = CornerRadius::same(10);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.spacing.window_margin = Margin::same(12);

    let theme = if dark_mode { Theme::Dark } else { Theme::Light };
    ctx.set_style_of(theme, style);
    ctx.set_theme(theme);
}
