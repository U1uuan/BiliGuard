//! View 14: System settings, database backups, licenses, and graceful shutdown (`settings`).

use crate::{
    format::{backup_kind_label, format_mib, format_unix},
    icons::Icon,
    state::{AppState, ConfirmAction, Route},
    theme::{body_text, bold_text, card_frame, mono_text, palette},
    widgets::{
        banner::render_notice_box,
        chip::{ChipTone, render_chip},
        controls::{
            danger_btn, icon_badge, link_btn, primary_btn, secondary_btn, subtle_divider,
            toggle_switch,
        },
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let logged = state.is_logged_in();

    let mut goto_rules = false;
    let mut save_clicked = false;
    let mut backup_now = false;
    let mut export_backup_name: Option<String> = None;
    let mut open_licenses = false;
    let mut stop_service = false;

    ui.columns(2, |cols| {
        // Left: Sync, scan & block settings
        card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Settings, 32.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold_text("同步、扫描与拉黑策略", 15.5, p.text_primary));
                    ui.label(body_text(
                        "控制后台抓取频率、并发度与拉黑安全边界。",
                        12.0,
                        p.text_muted,
                    ));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link_btn(ui, "检测规则", Some(Icon::Sliders)).clicked() {
                        goto_rules = true;
                    }
                });
            });

            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(12.0);

            setting_drag_row(
                ui,
                "关注同步间隔",
                "1 ~ 1440 分钟",
                &mut state.settings.sync_minutes,
                1..=1440,
                1.0,
                " 分钟",
            );
            ui.add_space(8.0);
            setting_drag_row(
                ui,
                "B 站请求间隔",
                "500 ~ 10000 毫秒",
                &mut state.settings.interval_ms,
                500..=10000,
                50.0,
                " ms",
            );
            ui.add_space(8.0);
            setting_drag_row(
                ui,
                "扫描任务并发",
                "1 ~ 4 个并发任务",
                &mut state.settings.workers,
                1..=4,
                1.0,
                " 任务",
            );
            ui.add_space(8.0);
            setting_drag_row(
                ui,
                "取消关注冷却",
                "1 ~ 720 小时",
                &mut state.settings.unfollow_hours,
                1..=720,
                1.0,
                " 小时",
            );

            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(12.0);

            ui.horizontal(|ui| {
                ui.label(bold_text("拉黑复核方式", 13.5, p.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("settings_automatic_mode")
                        .selected_text(if state.settings.automatic {
                            "自动拉黑 · 候选无需人工确认"
                        } else {
                            "人工复核 · 确认后拉黑"
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.settings.automatic,
                                false,
                                "人工复核 · 确认后拉黑",
                            );
                            ui.selectable_value(
                                &mut state.settings.automatic,
                                true,
                                "自动拉黑 · 候选无需人工确认",
                            );
                        });
                });
            });

            if state.settings.automatic {
                ui.add_space(8.0);
                render_notice_box(
                    ui,
                    "B 站的实时核验和拉黑是两次请求。若关注状态在两次请求之间变化，仍可能误拉黑。程序重启或重新登录后，自动模式会关闭。",
                    true,
                );
                ui.add_space(6.0);
                toggle_switch(
                    ui,
                    &mut state.settings.risk_accepted,
                    "我了解并接受上述风险",
                    true,
                );
            }

            ui.add_space(12.0);
            toggle_switch(
                ui,
                &mut state.settings.rotate_blacklist,
                "黑名单满后自动腾位",
                logged,
            );
            ui.add_space(4.0);
            ui.label(body_text(
                "新拉黑遇到 B 站黑名单上限时，取消拉黑时间最早的一项并重试。保留拉黑名单中的账号会被跳过。",
                12.0,
                p.text_muted,
            ));

            ui.add_space(16.0);
            let can_save = !busy && (!state.settings.automatic || state.settings.risk_accepted);
            if primary_btn(ui, "保存设置", Some(Icon::CheckCircle), can_save).clicked() {
                save_clicked = true;
            }
        });

        // Right: Database backups, licenses & safe shutdown
        cols[1].vertical(|ui| {
            card_frame(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icon_badge(ui, Icon::Database, 32.0, p.accent_text, p.accent_soft);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(bold_text("数据库自动与手动备份", 15.5, p.text_primary));
                        ui.label(body_text(
                            "每 24 小时自动快照，保留最近 7 份自动备份；手动备份永久保留。",
                            12.0,
                            p.text_muted,
                        ));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_btn(ui, "立即备份", Some(Icon::Database), !busy).clicked() {
                            backup_now = true;
                        }
                    });
                });

                ui.add_space(12.0);
                subtle_divider(ui);
                ui.add_space(8.0);

                if state.settings.backups.is_empty() {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(body_text("暂无本地备份记录。", 13.0, p.text_muted));
                    });
                    ui.add_space(16.0);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("settings_backups_scroll")
                        .max_height(240.0)
                        .show(ui, |ui| {
                            for (idx, file) in state.settings.backups.iter().enumerate() {
                                if idx > 0 {
                                    subtle_divider(ui);
                                }
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.horizontal(|ui| {
                                            render_chip(
                                                ui,
                                                backup_kind_label(&file.kind),
                                                ChipTone::Neutral,
                                            );
                                            ui.label(mono_text(
                                                format_unix(file.modified),
                                                12.5,
                                                p.text_primary,
                                            ));
                                        });
                                        ui.label(mono_text(
                                            format_mib(file.size_bytes),
                                            11.5,
                                            p.text_muted,
                                        ));
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if link_btn(ui, "另存为", Some(Icon::Download))
                                                .clicked()
                                            {
                                                export_backup_name = Some(file.name.clone());
                                            }
                                        },
                                    );
                                });
                                ui.add_space(6.0);
                            }
                        });
                }
            });

            ui.add_space(14.0);

            card_frame(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    icon_badge(ui, Icon::Power, 32.0, p.danger, p.danger_soft);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(bold_text("服务生命周期与开源许可", 15.0, p.text_primary));
                        ui.label(body_text(
                            "安全停机会持久化所有扫描断点并释放本地数据目录锁。",
                            12.0,
                            p.text_muted,
                        ));
                    });
                });
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    if danger_btn(ui, "安全停止服务", Some(Icon::Power), !busy).clicked() {
                        stop_service = true;
                    }
                    if secondary_btn(ui, "第三方开源许可", Some(Icon::FileLog), true).clicked() {
                        open_licenses = true;
                    }
                });
            });
        });
    });

    if goto_rules {
        state.navigate_simple(Route::Rules);
    }
    if save_clicked {
        state.save_settings();
    }
    if backup_now {
        state.create_backup_now();
    }
    if let Some(name) = export_backup_name {
        state.export_backup(name);
    }
    if open_licenses {
        state.modal.license_viewer_open = true;
    }
    if stop_service {
        state.modal.confirm = Some(ConfirmAction::StopService);
    }
}

fn setting_drag_row<Num: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    label: &str,
    hint: &str,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    speed: f64,
    suffix: &str,
) {
    let p = palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(bold_text(label, 13.5, p.text_primary));
            ui.label(body_text(hint, 11.5, p.text_muted));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(
                egui::DragValue::new(value)
                    .range(range)
                    .speed(speed)
                    .suffix(suffix),
            );
        });
    });
}
