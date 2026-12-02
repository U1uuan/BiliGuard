//! View 12: Bilibili QR code login and session management (`login`).

use egui::{CornerRadius, Frame, Margin, Stroke, TextureHandle, TextureOptions, Vec2};

use crate::{
    assets::{paint_brand_shield, qr_color_image},
    format::login_status_label,
    icons::Icon,
    state::AppState,
    theme::{body_text, bold_text, card_frame, mono_text, palette},
    widgets::{
        banner::render_notice_box,
        chip::{ChipTone, render_chip_with_dot},
        controls::{primary_btn, secondary_btn, subtle_divider},
    },
};

pub fn render(
    ui: &mut egui::Ui,
    state: &mut AppState,
    qr_texture: &mut Option<TextureHandle>,
) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let dash = state.dashboard.clone();
    let logged = dash
        .as_ref()
        .is_some_and(|d| d.account.logged && !d.account.expired);
    let expired = dash.as_ref().is_some_and(|d| d.account.expired);

    // Sync QR texture when challenge changes
    if state.login.qr_dirty {
        state.login.qr_dirty = false;
        *qr_texture = None;
        if let Some(challenge) = &state.login.challenge {
            match qr_color_image(challenge) {
                Ok(img) => {
                    *qr_texture = Some(ui.ctx().load_texture(
                        format!("login_qr_{}", challenge.id),
                        img,
                        TextureOptions::NEAREST,
                    ));
                }
                Err(err) => state.set_error(err),
            }
        }
    }

    let mut start_qr = false;
    let mut logout_clicked = false;

    ui.vertical_centered(|ui| {
        ui.add_space(12.0);
        card_frame(p).show(ui, |ui| {
            let card_w = 480.0_f32.min(ui.available_width());
            ui.set_width(card_w);

            ui.vertical_centered(|ui| {
                ui.add_space(6.0);
                paint_brand_shield(ui, Vec2::new(42.0, 44.0));
                ui.add_space(10.0);

                let title = if logged {
                    dash.as_ref()
                        .map(|d| d.account.name.as_str())
                        .unwrap_or("已登录")
                } else if expired {
                    "登录凭据已失效"
                } else {
                    "使用哔哩哔哩 App 扫码登录"
                };
                ui.label(bold_text(title, 19.0, p.text_primary));
                ui.add_space(4.0);

                if logged {
                    render_chip_with_dot(ui, "本地会话已授权", ChipTone::Safe, true);
                    if let Some(acc) = dash.as_ref().and_then(|d| d.account.current) {
                        ui.add_space(4.0);
                        ui.label(mono_text(format!("UID {}", acc.mid), 13.0, p.text_muted));
                    }
                } else if expired {
                    render_chip_with_dot(ui, "需要重新扫码授权", ChipTone::Danger, true);
                } else {
                    ui.label(body_text(
                        "凭据仅加密保存在本机 data 目录，不会上传到任何第三方服务器。",
                        12.5,
                        p.text_muted,
                    ));
                }
            });

            if let Some(cookie_err) = dash
                .as_ref()
                .and_then(|d| d.account.cookie_error.as_deref())
                .filter(|s| !s.is_empty())
            {
                ui.add_space(12.0);
                render_notice_box(ui, cookie_err, true);
            }

            if let Some(tex) = qr_texture.as_ref() {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    Frame::new()
                        .fill(egui::Color32::WHITE)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(12))
                        .shadow(p.card_shadow)
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(220.0)));
                        });
                });
            }

            if let Some(status) = &state.login.status {
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    ui.label(bold_text(login_status_label(status), 13.5, p.accent_text));
                });
            }

            ui.add_space(18.0);
            subtle_divider(ui);
            ui.add_space(14.0);

            ui.horizontal(|ui| {
                let qr_btn_label = if state.login.challenge.is_some() || logged {
                    "重新生成二维码"
                } else {
                    "生成登录二维码"
                };
                if primary_btn(ui, qr_btn_label, Some(Icon::QrCode), !busy).clicked() {
                    start_qr = true;
                }
                if logged || expired {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_btn(ui, "退出本地登录", Some(Icon::Power), !busy).clicked() {
                            logout_clicked = true;
                        }
                    });
                }
            });
        });
    });

    if start_qr {
        state.start_qr_login();
    }
    if logout_clicked {
        *qr_texture = None;
        state.logout();
    }
}
