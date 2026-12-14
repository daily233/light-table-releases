//! Design tokens & visual theme matching LIGHT TABLE (`src/styles.css`).

use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

pub const INK: Color32 = Color32::from_rgb(10, 10, 9); // #0a0a09
pub const DECK: Color32 = Color32::from_rgb(12, 12, 11); // #0c0c0b
pub const PANEL: Color32 = Color32::from_rgb(20, 20, 18); // #141412
pub const PANEL_HOVER: Color32 = Color32::from_rgb(30, 29, 26);
pub const PAPER: Color32 = Color32::from_rgb(241, 234, 223); // #f1eadf
pub const MUTED: Color32 = Color32::from_rgb(139, 133, 121); // #8b8579
pub const FAINT: Color32 = Color32::from_rgb(87, 83, 74); // #57534a
pub const ACCENT: Color32 = Color32::from_rgb(228, 85, 45); // #e4552d
pub const ACCENT_SOFT: Color32 = Color32::from_rgba_premultiplied(36, 14, 9, 45);

#[inline]
pub fn line_color() -> Color32 {
    Color32::from_rgba_unmultiplied(241, 234, 223, 38)
}

#[inline]
pub fn line_soft() -> Color32 {
    Color32::from_rgba_unmultiplied(241, 234, 223, 19)
}

#[inline]
pub fn line_bright() -> Color32 {
    Color32::from_rgba_unmultiplied(241, 234, 223, 92)
}

pub fn apply_theme(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.override_text_color = Some(PAPER);
    visuals.panel_fill = INK;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(6, 6, 5);
    visuals.faint_bg_color = DECK;
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.window_stroke = Stroke::new(1.0, line_color());
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, PAPER);

    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, line_soft());
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, MUTED);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::ZERO;

    visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(241, 234, 223, 6);
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, line_color());
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, PAPER);
    visuals.widgets.inactive.corner_radius = CornerRadius::ZERO;

    visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(241, 234, 223, 18);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgba_unmultiplied(241, 234, 223, 14);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, line_bright());
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, PAPER);
    visuals.widgets.hovered.corner_radius = CornerRadius::ZERO;

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.weak_bg_fill = ACCENT;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::from_rgb(20, 16, 12));
    visuals.widgets.active.corner_radius = CornerRadius::ZERO;

    visuals.widgets.open = visuals.widgets.hovered;

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(10);

    ctx.set_style_of(egui::Theme::Dark, style.clone());
    ctx.set_style_of(egui::Theme::Light, style);
}

pub fn format_tc(frame: usize, fps: f64) -> String {
    let safe_fps = fps.max(1.0);
    let total_secs = (frame as f64 / safe_fps).floor() as u64;
    let hh = total_secs / 3600;
    let mm = (total_secs % 3600) / 60;
    let ss = total_secs % 60;
    let ff = (frame as f64 % safe_fps).floor() as u64;
    format!("{hh:02}:{mm:02}:{ss:02}:{ff:02}")
}
