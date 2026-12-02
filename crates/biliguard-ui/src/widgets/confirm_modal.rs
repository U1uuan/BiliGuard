//! Modern elevated modals with dark translucent backdrop and soft shadows:
//! 6 confirm actions, close-window choice dialog, license viewer, and shutdown overlay.

use egui::{Align2, CornerRadius, Frame, Margin, Stroke, ViewportCommand};

use crate::{
    icons::Icon,
    state::AppState,
    theme::{body_text, bold_text, palette},
    widgets::controls::{danger_btn, icon_badge, primary_btn, secondary_btn, subtle_divider},
};

pub fn render_modals(ctx: &egui::Context, state: &mut AppState) {
    render_shutdown_overlay(ctx, state);
    if state.modal.shutdown.active {
        return;
    }
    render_confirm_modal(ctx, state);
    render_close_prompt(ctx, state);
    render_license_modal(ctx, state);
}

fn render_backdrop(ctx: &egui::Context, id: &str) {
    let p = palette(ctx);
    egui::Area::new(egui::Id::new(id))
        .fixed_pos(egui::Pos2::ZERO)
        .order(egui::Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let screen = ctx.screen_rect();
            ui.allocate_rect(screen, egui::Sense::click());
            ui.painter().rect_filled(screen, 0.0, p.backdrop);
        });
}

fn modal_frame(ctx: &egui::Context) -> Frame {
    let p = palette(ctx);
    Frame::window(&ctx.style())
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(14))
        .shadow(p.modal_shadow)
        .inner_margin(Margin::same(24))
}

fn render_confirm_modal(ctx: &egui::Context, state: &mut AppState) {
    let Some(action) = state.modal.confirm.clone() else {
        return;
    };
    let p = palette(ctx);
    render_backdrop(ctx, "confirm_backdrop");

    let mut confirmed = false;
    let mut cancelled = ctx.input(|i| i.key_pressed(egui::Key::Escape));

    egui::Window::new(action.title())
        .id(egui::Id::new("confirm_modal"))
        .title_bar(false)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(false)
        .fixed_size(egui::vec2(440.0, 0.0))
        .order(egui::Order::Foreground)
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if action.is_danger() {
                    icon_badge(ui, Icon::AlertTriangle, 38.0, p.danger, p.danger_soft);
                } else {
                    icon_badge(ui, Icon::Info, 38.0, p.accent_text, p.accent_soft);
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(bold_text(action.title(), 16.5, p.text_primary));
                    ui.add_space(4.0);
                    ui.label(body_text(action.message(), 13.5, p.text_secondary));
                });
            });

            ui.add_space(18.0);
            subtle_divider(ui);
            ui.add_space(14.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let confirm_resp = if action.is_danger() {
                        danger_btn(ui, action.confirm_label(), None, true)
                    } else {
                        primary_btn(ui, action.confirm_label(), None, true)
                    };
                    if confirm_resp.clicked() {
                        confirmed = true;
                    }
                    if secondary_btn(ui, "取消", None, true).clicked() {
                        cancelled = true;
                    }
                });
            });
        });

    if confirmed {
        state.modal.confirm = None;
        state.execute_confirmed_action(action);
    } else if cancelled {
        state.modal.confirm = None;
    }
}

fn render_close_prompt(ctx: &egui::Context, state: &mut AppState) {
    if !state.modal.close_prompt_open {
        return;
    }
    let p = palette(ctx);
    render_backdrop(ctx, "close_prompt_backdrop");

    let mut minimize = false;
    let mut shutdown = false;
    let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));

    egui::Window::new("关闭 BiliGuard")
        .id(egui::Id::new("close_prompt_modal"))
        .title_bar(false)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(false)
        .fixed_size(egui::vec2(460.0, 0.0))
        .order(egui::Order::Foreground)
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Power, 38.0, p.accent_text, p.accent_soft);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(bold_text("关闭 BiliGuard", 16.5, p.text_primary));
                    ui.add_space(4.0);
                    ui.label(body_text(
                        "当前仍有扫描任务、历史复查或批量操作在后台运行。请选择关闭方式：",
                        13.5,
                        p.text_secondary,
                    ));
                });
            });

            ui.add_space(18.0);
            subtle_divider(ui);
            ui.add_space(14.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_btn(ui, "安全保存并退出", Some(Icon::Power), true).clicked() {
                        shutdown = true;
                    }
                    if primary_btn(ui, "最小化到托盘", None, true).clicked() {
                        minimize = true;
                    }
                    if secondary_btn(ui, "取消", None, true).clicked() {
                        cancel = true;
                    }
                });
            });
        });

    if minimize {
        state.modal.close_prompt_open = false;
        state.minimized_to_tray = true;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    } else if shutdown {
        state.initiate_shutdown();
    } else if cancel {
        state.modal.close_prompt_open = false;
    }
}

fn render_license_modal(ctx: &egui::Context, state: &mut AppState) {
    if !state.modal.license_viewer_open {
        return;
    }
    let p = palette(ctx);
    render_backdrop(ctx, "license_backdrop");

    let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let licenses = state.handle.licenses();

    egui::Window::new("第三方开源许可声明")
        .id(egui::Id::new("license_viewer_modal"))
        .title_bar(false)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(true)
        .default_size(egui::vec2(660.0, 500.0))
        .order(egui::Order::Foreground)
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::FileLog, 34.0, p.accent_text, p.accent_soft);
                ui.add_space(6.0);
                ui.label(bold_text("第三方开源许可声明", 16.5, p.text_primary));
            });
            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(10.0);

            egui::ScrollArea::vertical()
                .max_height(370.0)
                .show(ui, |ui| {
                    if licenses.is_empty() {
                        ui.label(body_text("暂无内嵌许可证文本。", 13.0, p.text_muted));
                    } else {
                        for entry in licenses {
                            ui.collapsing(bold_text(entry.name, 13.5, p.text_primary), |ui| {
                                let mut text = entry.text.to_string();
                                ui.add(
                                    egui::TextEdit::multiline(&mut text)
                                        .font(egui::TextStyle::Monospace)
                                        .desired_width(f32::INFINITY)
                                        .interactive(false),
                                );
                            });
                            ui.add_space(6.0);
                        }
                    }
                });

            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_btn(ui, "关闭", None, true).clicked() {
                        close = true;
                    }
                });
            });
        });

    if close {
        state.modal.license_viewer_open = false;
    }
}

fn render_shutdown_overlay(ctx: &egui::Context, state: &AppState) {
    if !state.modal.shutdown.active {
        return;
    }
    let p = palette(ctx);
    render_backdrop(ctx, "shutdown_backdrop");

    egui::Window::new("正在安全退出 BiliGuard")
        .id(egui::Id::new("shutdown_overlay"))
        .title_bar(false)
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(false)
        .fixed_size(egui::vec2(400.0, 0.0))
        .order(egui::Order::Foreground)
        .frame(modal_frame(ctx))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(bold_text("正在安全退出 BiliGuard", 15.5, p.text_primary));
                    let text = if state.modal.shutdown.stage.is_empty() {
                        "正在保存扫描断点并关闭数据库…"
                    } else {
                        &state.modal.shutdown.stage
                    };
                    ui.label(body_text(text, 13.0, p.text_muted));
                });
            });
        });
}
