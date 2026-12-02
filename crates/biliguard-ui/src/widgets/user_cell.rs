//! Circular avatar and user identity cell with external profile link and one-click UID copy.

use biliguard_contract::Mid;
use egui::{Stroke, Vec2};

use crate::{
    assets::AvatarCache,
    format::profile_url,
    icons::Icon,
    state::AppState,
    theme::{body_text, bold_font, mono_text, palette},
    widgets::controls::{icon_only_btn, link_btn},
};

pub fn render_avatar(
    ui: &mut egui::Ui,
    face_url: &str,
    fallback_label: &str,
    size: f32,
    state: &AppState,
    avatars: &mut AvatarCache,
) {
    let p = palette(ui.ctx());
    if let Some(tex) = avatars.get_or_request(face_url, &state.handle, &state.runtime, ui.ctx()) {
        let resp = ui.add(egui::Image::new(&tex).fit_to_exact_size(Vec2::splat(size)));
        ui.painter().circle_stroke(
            resp.rect.center(),
            size * 0.5,
            Stroke::new(1.0_f32, p.border),
        );
        return;
    }

    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter();
    painter.circle_filled(rect.center(), size * 0.5, p.avatar_bg);
    painter.circle_stroke(
        rect.center(),
        size * 0.5,
        Stroke::new(1.0_f32, p.accent_soft_border),
    );
    let ch = fallback_label
        .trim()
        .chars()
        .next()
        .unwrap_or('B')
        .to_string();
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        ch,
        bold_font(size * 0.44),
        p.accent_text,
    );
}

pub fn render_user_cell(
    ui: &mut egui::Ui,
    mid: Mid,
    name: &str,
    face_url: Option<&str>,
    extra_lines: &[String],
    state: &AppState,
    avatars: &mut AvatarCache,
) {
    let p = palette(ui.ctx());
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        if let Some(face) = face_url {
            render_avatar(
                ui,
                face,
                if name.is_empty() { "B" } else { name },
                34.0,
                state,
                avatars,
            );
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let display_name = if name.trim().is_empty() {
                "B 站主页"
            } else {
                name
            };
            if link_btn(ui, display_name, Some(Icon::ExternalLink)).clicked() {
                let _ = open::that_detached(profile_url(mid));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(mono_text(format!("UID {mid}"), 11.5, p.text_muted));
                if icon_only_btn(ui, Icon::Copy, 20.0, true, "复制 UID").clicked() {
                    ui.ctx().copy_text(mid.to_string());
                }
            });
            for line in extra_lines {
                if !line.trim().is_empty() {
                    ui.label(body_text(line, 12.0, p.text_muted));
                }
            }
        });
    });
}
