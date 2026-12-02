//! Translucent semantic status pills and vector-illustrated empty state cards.

use egui::{CornerRadius, Pos2, Sense, Stroke, Vec2};

use crate::{
    icons::Icon,
    theme::{body_text, bold_font, bold_text, palette},
    widgets::controls::{icon_badge, primary_btn},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipTone {
    Neutral,
    Safe,
    Hit,
    Danger,
    Accent,
}

pub fn render_chip(ui: &mut egui::Ui, text: &str, tone: ChipTone) {
    render_chip_with_dot(ui, text, tone, false);
}

pub fn render_chip_with_dot(ui: &mut egui::Ui, text: &str, tone: ChipTone, with_dot: bool) {
    let p = palette(ui.ctx());
    let (bg, border, fg) = match tone {
        ChipTone::Neutral => (p.chip_neutral_bg, p.chip_neutral_border, p.chip_neutral_fg),
        ChipTone::Safe => (p.chip_safe_bg, p.chip_safe_border, p.chip_safe_fg),
        ChipTone::Hit => (p.chip_hit_bg, p.chip_hit_border, p.chip_hit_fg),
        ChipTone::Danger => (p.chip_danger_bg, p.chip_danger_border, p.chip_danger_fg),
        ChipTone::Accent => (p.accent_soft, p.accent_soft_border, p.accent_text),
    };

    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), bold_font(11.5), fg);
    let dot_space = if with_dot { 11.0 } else { 0.0 };
    let pad_x = 10.0;
    let height = 22.0;
    let width = pad_x * 2.0 + dot_space + galley.size().x;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(11), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(11),
            Stroke::new(1.0_f32, border),
            egui::StrokeKind::Inside,
        );

        let mut x = rect.left() + pad_x;
        if with_dot {
            painter.circle_filled(Pos2::new(x + 3.0, rect.center().y), 3.0, fg);
            x += dot_space;
        }
        let text_pos = Pos2::new(x, rect.center().y - galley.size().y * 0.5);
        painter.galley(text_pos, galley, fg);
    }
}

/// Crisp empty state block with vector icon badge and centered typography.
pub fn empty_state(ui: &mut egui::Ui, icon: Icon, title: &str, subtitle: Option<&str>) {
    let _ = empty_state_with_action(ui, icon, title, subtitle, None);
}

/// Empty state block with an optional primary CTA button. Returns `true` if the CTA was clicked.
pub fn empty_state_with_action(
    ui: &mut egui::Ui,
    icon: Icon,
    title: &str,
    subtitle: Option<&str>,
    action: Option<(&str, Icon)>,
) -> bool {
    let p = palette(ui.ctx());
    let mut clicked = false;

    ui.vertical_centered(|ui| {
        ui.add_space(28.0);
        icon_badge(ui, icon, 48.0, p.accent_text, p.accent_soft);
        ui.add_space(10.0);
        ui.label(bold_text(title, 15.0, p.text_primary));
        if let Some(sub) = subtitle {
            ui.add_space(3.0);
            ui.label(body_text(sub, 13.0, p.text_muted));
        }
        if let Some((btn_label, btn_icon)) = action {
            ui.add_space(12.0);
            if primary_btn(ui, btn_label, Some(btn_icon), true).clicked() {
                clicked = true;
            }
        }
        ui.add_space(28.0);
    });

    clicked
}
