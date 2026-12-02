//! Global alert/notice banners with vector icons, batch progress bar, and batch results summary.

use egui::{CornerRadius, Frame, Margin, Stroke};

use crate::{
    format::action_status_label,
    icons::{Icon, draw_icon},
    state::{AppState, Route},
    theme::{body_text, bold_text, card_frame, mono_text, palette},
    widgets::controls::{icon_only_btn, link_btn, progress_bar, secondary_btn, subtle_divider},
};

pub fn render_notice_box(ui: &mut egui::Ui, text: &str, bad: bool) {
    let p = palette(ui.ctx());
    let (bg, border, fg, icon) = if bad {
        (
            p.notice_bad_bg,
            p.notice_bad_border,
            p.notice_bad_fg,
            Icon::AlertTriangle,
        )
    } else {
        (
            p.notice_good_bg,
            p.notice_good_border,
            p.notice_good_fg,
            Icon::CheckCircle,
        )
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                draw_icon(ui, icon, 16.0, fg);
                ui.label(body_text(text, 13.0, fg));
            });
        });
}

pub fn render_global_banners(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let mut rendered_any = false;

    // 1. Platform scan rate-limit alert
    if let Some(alert) = state
        .dashboard
        .as_ref()
        .and_then(|d| d.scan_alert.clone())
        .filter(|s| !s.is_empty())
    {
        rendered_any = true;
        Frame::new()
            .fill(p.notice_bad_bg)
            .stroke(Stroke::new(1.0_f32, p.notice_bad_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    draw_icon(ui, Icon::AlertTriangle, 16.0, p.notice_bad_fg);
                    ui.label(body_text(
                        format!("B 站限制请求，扫描队列已暂停。{alert}"),
                        13.0,
                        p.notice_bad_fg,
                    ));
                    if link_btn(ui, "查看任务", Some(Icon::ChevronRight)).clicked() {
                        state.navigate_simple(Route::Scans);
                    }
                });
            });
        ui.add_space(8.0);
    }

    // 2. Error banner
    if let Some(err) = state.error.clone() {
        rendered_any = true;
        Frame::new()
            .fill(p.notice_bad_bg)
            .stroke(Stroke::new(1.0_f32, p.notice_bad_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    draw_icon(ui, Icon::AlertTriangle, 16.0, p.notice_bad_fg);
                    ui.label(body_text(&err, 13.0, p.notice_bad_fg));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_only_btn(ui, Icon::Close, 24.0, true, "关闭提示").clicked() {
                            state.error = None;
                        }
                    });
                });
            });
        ui.add_space(8.0);
    }

    // 3. Notice banner (with optional "Open folder" after export)
    if let Some(notice) = state.notice.clone() {
        rendered_any = true;
        let folder = state.notice_folder.clone();
        Frame::new()
            .fill(p.notice_good_bg)
            .stroke(Stroke::new(1.0_f32, p.notice_good_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    draw_icon(ui, Icon::CheckCircle, 16.0, p.notice_good_fg);
                    ui.label(body_text(&notice, 13.0, p.notice_good_fg));
                    if let Some(dir) = folder
                        && link_btn(ui, "打开所在文件夹", Some(Icon::Folder)).clicked()
                    {
                        let _ = open::that_detached(&dir);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon_only_btn(ui, Icon::Close, 24.0, true, "关闭提示").clicked() {
                            state.notice = None;
                            state.notice_folder = None;
                        }
                    });
                });
            });
        ui.add_space(8.0);
    }

    // 4. Active batch relation progress bar
    if let Some(active) = state.batch.active.clone() {
        rendered_any = true;
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spinner();
                let status_text = if active.stop_requested {
                    format!(
                        "已核验 {} / {} 个账号 · 正在结束当前操作",
                        active.done, active.total
                    )
                } else {
                    format!("已核验 {} / {} 个账号", active.done, active.total)
                };
                ui.label(bold_text(status_text, 13.5, p.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_btn(ui, "停止后续操作", Some(Icon::Pause), !active.stop_requested)
                        .clicked()
                    {
                        state.batch.request_stop();
                    }
                });
            });
            ui.add_space(8.0);
            let frac = if active.total > 0 {
                active.done as f32 / active.total as f32
            } else {
                0.0
            };
            progress_bar(ui, frac, ui.available_width(), 6.0, p.accent);
        });
        ui.add_space(8.0);
    }

    if rendered_any {
        ui.add_space(4.0);
    }
}

/// Renders the per-account results of the current/last relationship batch.
pub fn render_batch_results(ui: &mut egui::Ui, state: &AppState) {
    if state.batch.results.is_empty() {
        return;
    }
    let p = palette(ui.ctx());
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            draw_icon(ui, Icon::FileLog, 16.0, p.accent_text);
            ui.label(bold_text("本批操作结果", 15.0, p.text_primary));
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .id_salt("batch_results_scroll")
            .max_height(200.0)
            .show(ui, |ui| {
                for res in &state.batch.results {
                    ui.horizontal(|ui| {
                        ui.label(mono_text(res.mid.to_string(), 12.5, p.text_primary));
                        ui.label(body_text(
                            format!("· {}", action_status_label(res.status)),
                            13.0,
                            p.text_secondary,
                        ));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(body_text(&res.detail, 12.5, p.text_muted));
                        });
                    });
                    subtle_divider(ui);
                }
            });
    });
}
