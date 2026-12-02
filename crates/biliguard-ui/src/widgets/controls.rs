//! High-craft desktop controls:
//! - Styled primary / secondary / danger / ghost / link buttons with vector icons
//! - Modern segmented control (pill tabs)
//! - Animated capsule toggle switch
//! - Elevated KPI stat cards with vector icon badges
//! - Crisp section headers & table header cells

use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
};

use crate::{
    icons::{Icon, paint_icon},
    theme::{ThemePalette, body_text, bold_font, bold_text, card_frame, palette, regular_font},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonTone {
    Primary,
    Secondary,
    Danger,
    Ghost,
}

/// Renders a crisp custom-painted desktop button with optional leading vector icon.
pub fn action_button(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    tone: ButtonTone,
    enabled: bool,
) -> Response {
    let p = palette(ui.ctx());
    let font = match tone {
        ButtonTone::Primary | ButtonTone::Danger => bold_font(13.0),
        ButtonTone::Secondary | ButtonTone::Ghost => regular_font(13.0),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);

    let icon_sz = 14.0;
    let icon_gap = if icon.is_some() && !label.is_empty() {
        6.0
    } else {
        0.0
    };
    let pad_x = if label.is_empty() { 9.0 } else { 14.0 };
    let height = 34.0;
    let content_w = (if icon.is_some() { icon_sz } else { 0.0 }) + icon_gap + galley.size().x;
    let width = (content_w + pad_x * 2.0).max(height);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    if enabled && response.hovered() {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let pressed = enabled && response.is_pointer_button_down_on();

        let (bg, border, fg) = match tone {
            ButtonTone::Primary => {
                let bg = if !enabled {
                    p.accent.linear_multiply(0.42)
                } else if pressed {
                    p.accent_active
                } else if hovered {
                    p.accent_hover
                } else {
                    p.accent
                };
                (bg, Color32::TRANSPARENT, Color32::WHITE)
            }
            ButtonTone::Danger => {
                let bg = if !enabled {
                    p.danger.linear_multiply(0.42)
                } else if pressed || hovered {
                    p.danger_hover
                } else {
                    p.danger
                };
                (bg, Color32::TRANSPARENT, Color32::WHITE)
            }
            ButtonTone::Secondary => {
                let bg = if !enabled {
                    p.surface_subtle
                } else if pressed {
                    p.accent_soft
                } else if hovered {
                    p.surface_hover
                } else {
                    p.surface
                };
                let bdr = if !enabled {
                    p.divider
                } else if hovered || pressed {
                    p.accent
                } else {
                    p.border_strong
                };
                let fg = if !enabled {
                    p.text_subtle
                } else {
                    p.text_primary
                };
                (bg, bdr, fg)
            }
            ButtonTone::Ghost => {
                let bg = if !enabled {
                    Color32::TRANSPARENT
                } else if pressed {
                    p.accent_soft
                } else if hovered {
                    p.surface_hover
                } else {
                    Color32::TRANSPARENT
                };
                let fg = if !enabled {
                    p.text_subtle
                } else if hovered {
                    p.text_primary
                } else {
                    p.text_secondary
                };
                (bg, Color32::TRANSPARENT, fg)
            }
        };

        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), bg);
        if border != Color32::TRANSPARENT {
            painter.rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0_f32, border),
                egui::StrokeKind::Inside,
            );
        }

        let mut x = rect.center().x - content_w * 0.5;
        if let Some(ic) = icon {
            let ic_rect = Rect::from_center_size(
                Pos2::new(x + icon_sz * 0.5, rect.center().y),
                Vec2::splat(icon_sz),
            );
            paint_icon(painter, ic_rect, ic, fg, 1.55);
            x += icon_sz + icon_gap;
        }
        if !label.is_empty() {
            let text_pos = Pos2::new(x, rect.center().y - galley.size().y * 0.5);
            painter.galley(text_pos, galley, fg);
        }
    }

    response
}

pub fn primary_btn(ui: &mut Ui, label: &str, icon: Option<Icon>, enabled: bool) -> Response {
    action_button(ui, label, icon, ButtonTone::Primary, enabled)
}

pub fn secondary_btn(ui: &mut Ui, label: &str, icon: Option<Icon>, enabled: bool) -> Response {
    action_button(ui, label, icon, ButtonTone::Secondary, enabled)
}

pub fn danger_btn(ui: &mut Ui, label: &str, icon: Option<Icon>, enabled: bool) -> Response {
    action_button(ui, label, icon, ButtonTone::Danger, enabled)
}

pub fn ghost_btn(ui: &mut Ui, label: &str, icon: Option<Icon>, enabled: bool) -> Response {
    action_button(ui, label, icon, ButtonTone::Ghost, enabled)
}

/// Compact inline text link with optional leading or trailing icon.
pub fn link_btn(ui: &mut Ui, label: &str, icon: Option<Icon>) -> Response {
    let p = palette(ui.ctx());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), regular_font(13.0), Color32::PLACEHOLDER);
    let icon_sz = 13.0;
    let gap = if icon.is_some() { 4.0 } else { 0.0 };
    let total_w = galley.size().x + if icon.is_some() { icon_sz + gap } else { 0.0 };
    let height = 24.0;

    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(total_w + 4.0, height), Sense::click());
    if resp.hovered() {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let fg = if resp.hovered() {
            p.accent_hover
        } else {
            p.accent_text
        };
        let painter = ui.painter();
        let mut x = rect.left() + 2.0;
        if let Some(ic) = icon {
            let ic_rect = Rect::from_center_size(
                Pos2::new(x + icon_sz * 0.5, rect.center().y),
                Vec2::splat(icon_sz),
            );
            paint_icon(painter, ic_rect, ic, fg, 1.4);
            x += icon_sz + gap;
        }
        let text_pos = Pos2::new(x, rect.center().y - galley.size().y * 0.5);
        let text_w = galley.size().x;
        let text_bottom = text_pos.y + galley.size().y;
        painter.galley(text_pos, galley, fg);
        if resp.hovered() {
            painter.line_segment(
                [
                    Pos2::new(x, text_bottom + 0.5),
                    Pos2::new(x + text_w, text_bottom + 0.5),
                ],
                Stroke::new(1.0_f32, fg),
            );
        }
    }
    resp
}

/// Compact square icon-only button (used in topbar, dismiss, copy, etc.).
pub fn icon_only_btn(
    ui: &mut Ui,
    icon: Icon,
    size: f32,
    enabled: bool,
    tooltip: &str,
) -> Response {
    let p = palette(ui.ctx());
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(size), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let hovered = enabled && resp.hovered();
        let bg = if hovered {
            p.surface_hover
        } else {
            Color32::TRANSPARENT
        };
        let fg = if !enabled {
            p.text_subtle
        } else if hovered {
            p.text_primary
        } else {
            p.text_muted
        };
        let painter = ui.painter();
        if bg != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(7), bg);
        }
        let ic_rect = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.52));
        paint_icon(painter, ic_rect, icon, fg, 1.55);
    }
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }
    resp
}

/// Modern segmented pill control (replaces flat button rows for tab/mode switching).
/// Returns `Some(new_index)` when the user selects a different option.
pub fn segmented_control(
    ui: &mut Ui,
    id_salt: &str,
    options: &[&str],
    selected: usize,
    enabled: bool,
) -> Option<usize> {
    let p = palette(ui.ctx());
    let mut changed = None;

    Frame::new()
        .fill(p.segmented_track)
        .stroke(Stroke::new(1.0_f32, p.divider))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.push_id(id_salt, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for (idx, &label) in options.iter().enumerate() {
                        let active = idx == selected;
                        let font = if active {
                            bold_font(12.5)
                        } else {
                            regular_font(12.5)
                        };
                        let galley = ui
                            .painter()
                            .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
                        let w = (galley.size().x + 24.0).max(66.0);
                        let h = 28.0;

                        let sense = if enabled {
                            Sense::click()
                        } else {
                            Sense::hover()
                        };
                        let (rect, mut resp) =
                            ui.allocate_exact_size(Vec2::new(w, h), sense);
                        if enabled && resp.hovered() {
                            resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        }

                        if ui.is_rect_visible(rect) {
                            let painter = ui.painter();
                            if active {
                                painter.add(p.pill_shadow.as_shape(rect, CornerRadius::same(6)));
                                painter.rect_filled(rect, CornerRadius::same(6), p.segmented_pill);
                                painter.rect_stroke(
                                    rect,
                                    CornerRadius::same(6),
                                    Stroke::new(1.0_f32, p.border),
                                    egui::StrokeKind::Inside,
                                );
                            } else if enabled && resp.hovered() {
                                painter.rect_filled(
                                    rect,
                                    CornerRadius::same(6),
                                    p.surface_hover,
                                );
                            }
                            let fg = if active {
                                p.accent_text
                            } else if !enabled {
                                p.text_subtle
                            } else if resp.hovered() {
                                p.text_primary
                            } else {
                                p.text_muted
                            };
                            let text_pos = Pos2::new(
                                rect.center().x - galley.size().x * 0.5,
                                rect.center().y - galley.size().y * 0.5,
                            );
                            painter.galley(text_pos, galley, fg);
                        }

                        if enabled && resp.clicked() && !active {
                            changed = Some(idx);
                        }
                    }
                });
            });
        });

    changed
}

/// Modern animated capsule toggle switch with optional label.
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, label: &str, enabled: bool) -> Response {
    let p = palette(ui.ctx());
    let track_size = Vec2::new(38.0, 20.0);

    let inner = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, mut resp) = ui.allocate_exact_size(track_size, sense);
        if enabled && resp.hovered() {
            resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        if enabled && resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }

        if ui.is_rect_visible(rect) {
            let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
            let radius = rect.height() * 0.5;
            let track_fill = if !enabled {
                p.border
            } else {
                lerp_color(p.toggle_off, p.accent, how_on)
            };
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(radius as u8), track_fill);
            if !enabled {
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(radius as u8),
                    Stroke::new(1.0_f32, p.border_strong),
                    egui::StrokeKind::Inside,
                );
            }

            let knob_r = radius - 2.5;
            let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
            let knob_center = Pos2::new(knob_x, rect.center().y);
            painter.circle_filled(
                knob_center + Vec2::new(0.0, 0.8),
                knob_r,
                Color32::from_black_alpha(28),
            );
            painter.circle_filled(knob_center, knob_r, Color32::WHITE);
        }

        if !label.is_empty() {
            let text_color = if enabled {
                p.text_primary
            } else {
                p.text_subtle
            };
            let lbl_resp = ui.add(
                egui::Label::new(body_text(label, 13.5, text_color))
                    .sense(if enabled { Sense::click() } else { Sense::hover() }),
            );
            if enabled && lbl_resp.clicked() {
                *on = !*on;
                resp.mark_changed();
            }
        }
        resp
    });
    inner.inner
}

/// High-craft KPI statistic card with top-right tinted vector icon badge and 28px Bold number.
pub fn kpi_card(
    ui: &mut Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    icon: Icon,
    accent_color: Color32,
    badge_bg: Color32,
) {
    let p = palette(ui.ctx());
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(98.0);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(body_text(title, 12.5, p.text_muted));
                ui.label(bold_text(value, 28.0, p.text_primary));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                icon_badge(ui, icon, 36.0, accent_color, badge_bg);
            });
        });
        ui.add_space(4.0);
        ui.label(body_text(subtitle, 12.0, p.text_subtle));
    });
}

/// Soft rounded-square icon badge (used in KPI cards, section headers, and modals).
pub fn icon_badge(ui: &mut Ui, icon: Icon, size: f32, fg: Color32, bg: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same((size * 0.28) as u8), bg);
        let ic_rect = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.50));
        paint_icon(painter, ic_rect, icon, fg, 1.65);
    }
}

/// Crisp table header cell with subtle background and bold label.
pub fn table_header_cell(ui: &mut Ui, label: &str) {
    let p = palette(ui.ctx());
    let avail = ui.available_rect_before_wrap();
    ui.painter().rect_filled(avail, 0.0, p.table_head_bg);
    ui.painter().line_segment(
        [
            Pos2::new(avail.left(), avail.bottom()),
            Pos2::new(avail.right(), avail.bottom()),
        ],
        Stroke::new(1.0_f32, p.border),
    );
    ui.add_space(8.0);
    ui.label(bold_text(label, 12.0, p.table_head_fg));
}

/// Paints a crisp horizontal divider line matching the active theme.
pub fn subtle_divider(ui: &mut Ui) {
    let p = palette(ui.ctx());
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, p.divider),
    );
}

/// Clean progress bar with rounded capsule fill.
pub fn progress_bar(ui: &mut Ui, fraction: f32, width: f32, height: f32, fill: Color32) {
    let p = palette(ui.ctx());
    let frac = fraction.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let r = CornerRadius::same((height * 0.5) as u8);
        let painter = ui.painter();
        painter.rect_filled(rect, r, p.segmented_track);
        if frac > 0.0 {
            let fill_w = (rect.width() * frac).max(height);
            let fill_rect =
                Rect::from_min_size(rect.min, Vec2::new(fill_w.min(rect.width()), rect.height()));
            painter.rect_filled(fill_rect, r, fill);
        }
    }
}

/// Small aligned label + value row for runtime resource / metadata lists.
pub fn key_value_row(ui: &mut Ui, label: &str, value: &str, mono: bool) {
    let p = palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(body_text(label, 13.0, p.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if mono {
                ui.label(crate::theme::mono_text(value, 13.0, p.text_primary));
            } else {
                ui.label(bold_text(value, 13.0, p.text_primary));
            }
        });
    });
}

/// Renders a tiny pill counter badge (e.g. rule count or selection count).
pub fn count_pill(ui: &mut Ui, text: &str, p: &ThemePalette) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), bold_font(11.5), p.accent_text);
    let size = Vec2::new(galley.size().x + 14.0, 20.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), p.accent_soft);
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, p.accent_soft_border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            bold_font(11.5),
            p.accent_text,
        );
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { (x as f32 + (y as f32 - x as f32) * t).round() as u8 };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}
