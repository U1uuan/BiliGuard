//! View 1: Overview dashboard (`home`).

use biliguard_contract::{ScanStatus, SyncKind};

use crate::{
    format::{format_count, format_mib, format_unix_opt, scan_status_label},
    icons::{Icon, draw_icon},
    state::{AppState, Route, RouteTarget},
    theme::{
        body_text, bold_text, card_frame, hero_card_frame, inset_frame, mono_text, palette,
    },
    widgets::{
        banner::render_notice_box,
        chip::{ChipTone, empty_state_with_action, render_chip_with_dot},
        controls::{
            icon_badge, key_value_row, kpi_card, link_btn, primary_btn, progress_bar,
            secondary_btn, subtle_divider,
        },
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let dash = state.dashboard.clone();
    let busy = state.is_busy();

    // Top row: Account & Protection Hero Card + 2x2 KPI Stat Cards
    ui.columns(2, |cols| {
        // Left: Hero Account & Follow Protection Card
        hero_card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(216.0);

            let logged = dash
                .as_ref()
                .is_some_and(|d| d.account.logged && !d.account.expired);
            let expired = dash.as_ref().is_some_and(|d| d.account.expired);
            let follow_ok = dash.as_ref().is_some_and(|d| d.follow.complete);

            ui.horizontal(|ui| {
                draw_icon(ui, Icon::ShieldCheck, 16.0, p.accent_text);
                ui.label(bold_text("账号与关注保护", 13.5, p.hero_text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    render_chip_with_dot(
                        ui,
                        if follow_ok {
                            "关注快照有效"
                        } else {
                            "拉黑保护已生效"
                        },
                        if follow_ok {
                            ChipTone::Safe
                        } else {
                            ChipTone::Neutral
                        },
                        true,
                    );
                });
            });

            ui.add_space(10.0);
            let title = if logged {
                dash.as_ref()
                    .map(|d| d.account.name.as_str())
                    .unwrap_or("已登录")
            } else if expired {
                "登录已失效"
            } else {
                "尚未登录 B 站"
            };
            ui.label(bold_text(title, 22.0, p.hero_text));

            if logged {
                let mid = dash
                    .as_ref()
                    .and_then(|d| d.account.current)
                    .map(|a| a.mid.to_string())
                    .unwrap_or_default();
                ui.label(mono_text(format!("UID {mid}"), 13.0, p.hero_muted));
            } else {
                ui.label(body_text(
                    "登录后同步你的关注名单，防止误拉黑关注对象。",
                    13.0,
                    p.hero_muted,
                ));
            }

            ui.add_space(12.0);
            ui.columns(2, |meta| {
                let auto_on = dash.as_ref().is_some_and(|d| {
                    d.settings.automatic_armed && d.follow.complete && d.account.logged
                });
                inset_frame(p).show(&mut meta[0], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(body_text("自动拉黑模式", 11.5, p.text_muted));
                    ui.add_space(2.0);
                    ui.label(bold_text(
                        if auto_on { "已启用" } else { "已停用（人工复核）" },
                        13.5,
                        if auto_on { p.accent_text } else { p.text_primary },
                    ));
                });

                inset_frame(p).show(&mut meta[1], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(body_text("最近完整同步", 11.5, p.text_muted));
                    ui.add_space(2.0);
                    let last = dash.as_ref().and_then(|d| d.follow.last);
                    ui.label(mono_text(format_unix_opt(last), 12.5, p.text_primary));
                });
            });

            ui.add_space(14.0);
            ui.horizontal_wrapped(|ui| {
                if logged {
                    if primary_btn(ui, "同步关注名单", Some(Icon::Refresh), !busy).clicked() {
                        state.sync_account_list(SyncKind::Follow);
                    }
                    if secondary_btn(ui, "查看白名单", Some(Icon::UserCheck), true).clicked() {
                        state.navigate_simple(Route::Follow);
                    }
                } else if primary_btn(ui, "扫码登录", Some(Icon::QrCode), !busy).clicked() {
                    state.navigate_simple(Route::Login);
                }
            });

            if let Some(err) = dash
                .as_ref()
                .and_then(|d| d.follow.error.as_deref())
                .filter(|s| !s.is_empty())
            {
                ui.add_space(10.0);
                render_notice_box(ui, err, true);
            }
        });

        // Right: 2x2 KPI Stat Cards
        cols[1].vertical(|ui| {
            let (wl, manual, detected, candidates, blocked, failures, has_failures) = match &dash {
                Some(d) => (
                    format_count(d.whitelist),
                    format_count(d.manual),
                    format_count(d.detected_users),
                    format_count(d.candidates),
                    format_count(d.blocked),
                    format_count(d.action_failures),
                    d.action_failures > 0,
                ),
                None => (
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    "—".into(),
                    false,
                ),
            };

            ui.columns(2, |row1| {
                kpi_card(
                    &mut row1[0],
                    "关注白名单",
                    &wl,
                    &format!("手动白名单 {manual} 人"),
                    Icon::UserCheck,
                    p.chip_safe_fg,
                    p.chip_safe_bg,
                );
                kpi_card(
                    &mut row1[1],
                    "已检测账号",
                    &detected,
                    &format!("待处理候选 {candidates} 人"),
                    Icon::SparkFilter,
                    p.chip_hit_fg,
                    p.chip_hit_bg,
                );
            });

            ui.add_space(12.0);

            ui.columns(2, |row2| {
                kpi_card(
                    &mut row2[0],
                    "已拉黑账号",
                    &blocked,
                    "B 站黑名单本地快照",
                    Icon::Ban,
                    p.accent_text,
                    p.accent_soft,
                );

                card_frame(p).show(&mut row2[1], |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(98.0);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(body_text("失败或待核验", 12.5, p.text_muted));
                            ui.label(bold_text(
                                &failures,
                                28.0,
                                if has_failures {
                                    p.danger
                                } else {
                                    p.text_primary
                                },
                            ));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            icon_badge(
                                ui,
                                Icon::AlertTriangle,
                                36.0,
                                if has_failures { p.danger } else { p.text_muted },
                                if has_failures {
                                    p.danger_soft
                                } else {
                                    p.chip_neutral_bg
                                },
                            );
                        });
                    });
                    ui.add_space(2.0);
                    if link_btn(ui, "查看关系操作记录", Some(Icon::ChevronRight)).clicked() {
                        state.navigate(RouteTarget::logs_actions());
                    }
                });
            });
        });
    });

    ui.add_space(14.0);

    // Lower row: Active Scan Queue Preview + Runtime Resources
    ui.columns(2, |cols| {
        // Left: Scan queue preview (top 4)
        card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(240.0);
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Radar, 30.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.label(bold_text("扫描队列", 15.5, p.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link_btn(ui, "全部任务", Some(Icon::ChevronRight)).clicked() {
                        state.navigate_simple(Route::Scans);
                    }
                });
            });

            ui.add_space(10.0);
            subtle_divider(ui);
            ui.add_space(8.0);

            if state.active_scans.is_empty() {
                if empty_state_with_action(
                    ui,
                    Icon::Radar,
                    "还没有进行中的扫描任务",
                    Some("从热门视频或搜索结果中选择视频加入队列。"),
                    Some(("前往视频搜索", Icon::Search)),
                ) {
                    state.navigate_simple(Route::Videos);
                }
            } else {
                let tasks: Vec<_> = state.active_scans.iter().take(4).cloned().collect();
                for (idx, task) in tasks.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(6.0);
                        subtle_divider(ui);
                        ui.add_space(6.0);
                    }
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(bold_text(&task.title, 13.5, p.text_primary));
                            ui.label(mono_text(
                                format!(
                                    "{} · 一级 {} / 二级 {}",
                                    task.bvid_or_dynamic_label,
                                    task.primary_count,
                                    task.secondary_count
                                ),
                                11.5,
                                p.text_muted,
                            ));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let tone = match task.status {
                                ScanStatus::Done => ChipTone::Safe,
                                ScanStatus::Running => ChipTone::Accent,
                                ScanStatus::Failed => ChipTone::Danger,
                                _ => ChipTone::Neutral,
                            };
                            render_chip_with_dot(
                                ui,
                                scan_status_label(task.status),
                                tone,
                                task.status == ScanStatus::Running,
                            );
                        });
                    });
                    if task.threads > 0 {
                        ui.add_space(4.0);
                        let frac = task.threads_done as f32 / task.threads as f32;
                        progress_bar(ui, frac, ui.available_width(), 5.0, p.accent);
                    }
                }
            }
        });

        // Right: Runtime resources
        card_frame(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(240.0);
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Cpu, 30.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.label(bold_text("运行资源与数据库", 15.5, p.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link_btn(ui, "系统设置", Some(Icon::ChevronRight)).clicked() {
                        state.navigate_simple(Route::Settings);
                    }
                });
            });

            ui.add_space(10.0);
            subtle_divider(ui);
            ui.add_space(10.0);

            let cpu_pct = dash.as_ref().map(|d| d.cpu_percent).unwrap_or(0.0);
            let cpu = dash
                .as_ref()
                .map(|d| format!("{:.1}%", d.cpu_percent))
                .unwrap_or_else(|| "—".to_string());
            let mem = dash
                .as_ref()
                .map(|d| format_mib(d.resident_memory_bytes))
                .unwrap_or_else(|| "—".to_string());
            let db = dash
                .as_ref()
                .map(|d| format_mib(d.db_bytes))
                .unwrap_or_else(|| "—".to_string());
            let tasks = dash
                .as_ref()
                .map(|d| format!("{} / {}", format_count(d.running), format_count(d.queued)))
                .unwrap_or_else(|| "— / —".to_string());

            key_value_row(ui, "进程 CPU（单核为 100%）", &cpu, true);
            ui.add_space(4.0);
            progress_bar(ui, (cpu_pct / 100.0) as f32, ui.available_width(), 5.0, p.accent);

            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(10.0);

            key_value_row(ui, "进程内存（RSS）", &mem, true);
            ui.add_space(10.0);
            subtle_divider(ui);
            ui.add_space(10.0);

            key_value_row(ui, "本地数据库体积", &db, true);
            ui.add_space(10.0);
            subtle_divider(ui);
            ui.add_space(10.0);

            key_value_row(ui, "运行中 / 排队任务", &tasks, true);
        });
    });
}
