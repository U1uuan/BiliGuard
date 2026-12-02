//! View 3: Scan queue, completed history, speed presets, ranking auto-scan, and uploader tracking (`scans`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    format::{
        RANKING_REGIONS, coverage_label, format_unix, region_label, scan_status_label,
        tracking_mode_label,
    },
    icons::Icon,
    state::{AppState, ConfirmAction, Route},
    theme::{body_text, bold_text, card_frame, mono_text, palette, table_card_frame},
    views::table_header_cell,
    widgets::{
        chip::{ChipTone, empty_state, render_chip, render_chip_with_dot},
        controls::{
            icon_badge, link_btn, secondary_btn, segmented_control, subtle_divider, toggle_switch,
        },
        pagination::render_pagination,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let dash = state.dashboard.clone();

    let mut speed_clicked: Option<SpeedPreset> = None;
    let mut goto_settings = false;
    let mut ranking_update: Option<(bool, Option<u16>, Option<String>)> = None;
    let mut tracking_submit: Option<TrackingChange> = None;

    // Top row: 2-column control strip (Speed presets + Ranking auto-scan)
    ui.columns(2, |cols| {
        // Left: Scan speed segmented control
        card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(108.0);
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Sliders, 30.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold_text("扫描速度", 14.5, p.text_primary));
                    let desc = dash
                        .as_ref()
                        .map(|d| {
                            format!(
                                "当前 {} · 并发 {} 任务 · 间隔 {} ms",
                                d.scan_speed.label, d.scan_speed.workers, d.scan_speed.interval_ms
                            )
                        })
                        .unwrap_or_else(|| "当前 —".to_string());
                    ui.label(body_text(desc, 12.0, p.text_muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link_btn(ui, "自定义", Some(Icon::Settings)).clicked() {
                        goto_settings = true;
                    }
                });
            });

            ui.add_space(12.0);
            let current_idx = match dash.as_ref().map(|d| &d.scan_speed.key) {
                Some(SpeedKey::Preset(SpeedPreset::Low)) => 0,
                Some(SpeedKey::Preset(SpeedPreset::Balanced)) => 1,
                Some(SpeedKey::Preset(SpeedPreset::Fast)) => 2,
                _ => 99,
            };
            if let Some(next) = segmented_control(
                ui,
                "scan_speed_seg",
                &["低占用", "均衡", "较快"],
                current_idx,
                !busy,
            ) {
                speed_clicked = Some(match next {
                    0 => SpeedPreset::Low,
                    1 => SpeedPreset::Balanced,
                    _ => SpeedPreset::Fast,
                });
            }
        });

        // Right: Ranking auto-scan with capsule toggle switch
        card_frame(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(108.0);

            let ranking_enabled = dash.as_ref().is_some_and(|d| d.ranking.enabled);
            let mut next_enabled = ranking_enabled;
            let mut current_region = dash.as_ref().map(|d| d.ranking.region).unwrap_or(0);
            let original_region = current_region;

            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Radar, 30.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold_text("B 站热门榜自动扫描", 14.5, p.text_primary));
                    let msg = dash
                        .as_ref()
                        .map(|d| d.ranking.message.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("按榜单顺序使用空闲并发名额自动补齐。");
                    ui.label(body_text(msg, 12.0, p.text_muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, &mut next_enabled, "", !busy && dash.is_some()).changed() {
                        let note = if next_enabled {
                            "已启用热门榜自动扫描。"
                        } else {
                            "已停止加入和启动榜单任务。正在运行的任务会继续。"
                        };
                        ranking_update = Some((next_enabled, None, Some(note.to_string())));
                    }
                });
            });

            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(body_text("榜单分区", 12.5, p.text_muted));
                egui::ComboBox::from_id_salt("ranking_region")
                    .selected_text(region_label(current_region))
                    .show_ui(ui, |ui| {
                        for &(id, name) in RANKING_REGIONS {
                            ui.selectable_value(&mut current_region, id, name);
                        }
                    });
                if ranking_enabled
                    && let Some(next) = dash.as_ref().and_then(|d| d.ranking.next)
                {
                    ui.label(mono_text(
                        format!("下次刷新 {}", format_unix(next)),
                        11.5,
                        p.text_muted,
                    ));
                }
            });

            if current_region != original_region {
                ranking_update = Some((ranking_enabled, Some(current_region), None));
            }
        });
    });

    ui.add_space(12.0);

    // Row 2: Uploader tracking bar
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let tracking_active = state
            .scans
            .tracking
            .as_ref()
            .and_then(|t| t.mode.as_ref())
            .is_some();
        let track_msg = state
            .scans
            .tracking
            .as_ref()
            .map(|t| t.message.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(if tracking_active {
                "已开启追扫"
            } else {
                "定期检查最新投稿或图文动态"
            });

        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.label(bold_text("UP 主追扫", 14.5, p.text_primary));
                    if tracking_active {
                        render_chip_with_dot(ui, "追扫中", ChipTone::Safe, true);
                    }
                });
                ui.label(body_text(track_msg, 12.0, p.text_muted));
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if tracking_active
                    && secondary_btn(ui, "停止追扫", Some(Icon::Pause), !busy).clicked()
                {
                    tracking_submit = Some(TrackingChange::Off);
                }
                let uploader_ok = !state.scans.tracked_uploader_input.trim().is_empty();
                if secondary_btn(ui, "保存追扫", Some(Icon::CheckCircle), !busy && uploader_ok)
                    .clicked()
                {
                    tracking_submit = Some(TrackingChange::Track {
                        uploader: state.scans.tracked_uploader_input.trim().to_string(),
                        mode: state.scans.track_mode.clone(),
                    });
                }

                let mut mode_idx = match state.scans.track_mode {
                    TrackingMode::Both => 0,
                    TrackingMode::Videos => 1,
                    TrackingMode::Dynamic => 2,
                };
                egui::ComboBox::from_id_salt("tracking_mode")
                    .selected_text(tracking_mode_label(&state.scans.track_mode))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut mode_idx, 0, "投稿和动态");
                        ui.selectable_value(&mut mode_idx, 1, "仅投稿");
                        ui.selectable_value(&mut mode_idx, 2, "仅动态");
                    });
                state.scans.track_mode = match mode_idx {
                    1 => TrackingMode::Videos,
                    2 => TrackingMode::Dynamic,
                    _ => TrackingMode::Both,
                };

                ui.add(
                    egui::TextEdit::singleline(&mut state.scans.tracked_uploader_input)
                        .desired_width(220.0)
                        .hint_text("UP 主 UID 或主页链接"),
                );
            });
        });
    });

    ui.add_space(14.0);

    // Main Table Card: Segmented Queue / Completed + Bulk Controls + Table
    let mut switch_completed: Option<bool> = None;
    let mut bulk_op: Option<BulkScanOp> = None;
    let mut clean_confirm = false;
    let mut task_action: Option<(TaskId, ScanOp, bool)> = None;
    let mut remove_confirm: Option<(TaskId, String)> = None;
    let mut new_completed_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(20, 14))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let selected_tab = if state.scans.show_completed { 1 } else { 0 };
                    if let Some(next_tab) = segmented_control(
                        ui,
                        "scans_tab_seg",
                        &["扫描队列", "已完成"],
                        selected_tab,
                        true,
                    ) {
                        switch_completed = Some(next_tab == 1);
                    }

                    if !state.scans.show_completed {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_btn(ui, "清理队列", Some(Icon::Trash), !busy).clicked() {
                                clean_confirm = true;
                            }
                            if secondary_btn(ui, "全部继续", Some(Icon::Play), !busy).clicked() {
                                bulk_op = Some(BulkScanOp::Resume);
                            }
                            if secondary_btn(ui, "全部暂停", Some(Icon::Pause), !busy).clicked() {
                                bulk_op = Some(BulkScanOp::Pause);
                            }
                        });
                    }
                });
            });

        let rows: Vec<ScanRow> = if state.scans.show_completed {
            state.scans.completed_rows.clone()
        } else {
            state.active_scans.as_ref().clone()
        };

        if rows.is_empty() {
            let msg = if state.scans.show_completed {
                "暂无已完成记录"
            } else {
                "暂无待处理的扫描任务"
            };
            empty_state(
                ui,
                Icon::Radar,
                msg,
                Some("可在「视频搜索」中添加目标视频，或开启热门榜自动扫描。"),
            );
        } else {
            TableBuilder::new(ui)
                .id_salt(("scans_table", state.scans.show_completed))
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::remainder().at_least(250.0))
                .column(Column::initial(155.0).at_least(115.0))
                .column(Column::exact(110.0))
                .column(Column::exact(110.0))
                .column(Column::initial(160.0).at_least(115.0))
                .column(Column::exact(160.0))
                .header(36.0, |mut header| {
                    header.col(|ui| table_header_cell(ui, "视频"));
                    header.col(|ui| table_header_cell(ui, "状态"));
                    header.col(|ui| table_header_cell(ui, "一级 / 二级"));
                    header.col(|ui| table_header_cell(ui, "已完成楼层"));
                    header.col(|ui| table_header_cell(ui, "覆盖率估计"));
                    header.col(|ui| table_header_cell(ui, "操作"));
                })
                .body(|mut body| {
                    for r in &rows {
                        body.row(64.0, |mut row| {
                            row.col(|ui| {
                                ui.add_space(8.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(bold_text(&r.title, 13.5, p.text_primary));
                                    ui.horizontal(|ui| {
                                        ui.label(mono_text(
                                            &r.bvid_or_dynamic_label,
                                            11.5,
                                            p.text_muted,
                                        ));
                                        if matches!(r.origin, ScanOrigin::Ranking) {
                                            render_chip(ui, "热门榜", ChipTone::Accent);
                                        } else if matches!(r.origin, ScanOrigin::Tracking) {
                                            render_chip(ui, "追扫", ChipTone::Neutral);
                                        }
                                    });
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    let tone = match r.status {
                                        ScanStatus::Done => ChipTone::Safe,
                                        ScanStatus::Running => ChipTone::Accent,
                                        ScanStatus::Failed => ChipTone::Danger,
                                        _ => ChipTone::Neutral,
                                    };
                                    render_chip_with_dot(
                                        ui,
                                        scan_status_label(r.status),
                                        tone,
                                        r.status == ScanStatus::Running,
                                    );
                                    if r.status == ScanStatus::Done {
                                        ui.label(mono_text(
                                            format_unix(r.updated),
                                            11.0,
                                            p.text_muted,
                                        ));
                                    }
                                    if let Some(err) = r.error.as_deref().filter(|s| !s.is_empty())
                                    {
                                        ui.label(body_text(err, 11.5, p.notice_bad_fg));
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.label(mono_text(
                                    format!("{} / {}", r.primary_count, r.secondary_count),
                                    12.5,
                                    p.text_primary,
                                ));
                            });
                            row.col(|ui| {
                                ui.label(mono_text(
                                    format!("{} / {}", r.threads_done, r.threads),
                                    12.5,
                                    p.text_primary,
                                ));
                            });
                            row.col(|ui| {
                                if r.missing_replies > 0 {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        ui.label(mono_text(coverage_label(r), 12.5, p.text_primary));
                                        ui.label(body_text(
                                            format!("二级少于参考 {} 条", r.missing_replies),
                                            11.0,
                                            p.text_muted,
                                        ));
                                    });
                                } else {
                                    ui.label(mono_text(coverage_label(r), 12.5, p.text_primary));
                                }
                            });
                            row.col(|ui| {
                                ui.horizontal(|ui| {
                                    if r.status != ScanStatus::Done {
                                        let is_active = matches!(
                                            r.status,
                                            ScanStatus::Queued | ScanStatus::Running
                                        );
                                        let op = if is_active {
                                            ScanOp::Pause
                                        } else {
                                            ScanOp::Resume
                                        };
                                        if secondary_btn(
                                            ui,
                                            if is_active { "暂停" } else { "继续" },
                                            Some(if is_active { Icon::Pause } else { Icon::Play }),
                                            !busy,
                                        )
                                        .clicked()
                                        {
                                            task_action = Some((r.id, op, false));
                                        }
                                    } else if secondary_btn(
                                        ui,
                                        "重扫",
                                        Some(Icon::Refresh),
                                        !busy,
                                    )
                                    .clicked()
                                    {
                                        task_action = Some((r.id, ScanOp::Rescan, true));
                                    }
                                    if link_btn(ui, "移除", None).clicked() && !busy {
                                        remove_confirm = Some((r.id, r.title.clone()));
                                    }
                                });
                            });
                        });
                    }
                });
        }

        if state.scans.show_completed {
            subtle_divider(ui);
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(20, 12))
                .show(ui, |ui| {
                    let out = render_pagination(
                        ui,
                        state.scans.completed_page,
                        state.scans.completed_total,
                        &mut state.scans.completed_page_entry,
                        busy,
                    );
                    new_completed_page = out.new_page;
                });
        }

        subtle_divider(ui);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(20, 10))
            .show(ui, |ui| {
                ui.label(body_text(
                    "覆盖率按实际取得的唯一评论数与 B 站参考总数估算。已到末页的楼层会保留实际取得的评论和计数差额。",
                    12.0,
                    p.text_subtle,
                ));
            });
    });

    if goto_settings {
        state.navigate_simple(Route::Settings);
    }
    if let Some(preset) = speed_clicked {
        state.set_scan_speed(preset);
    }
    if let Some((enabled, region, note)) = ranking_update {
        state.set_ranking(enabled, region, note);
    }
    if let Some(change) = tracking_submit {
        state.save_tracking(change);
    }
    if let Some(completed) = switch_completed {
        state.scans.show_completed = completed;
        state.scans.completed_page = 0;
        state.scans.completed_page_entry = "1".to_string();
        if completed {
            state.load_completed_scans();
        } else {
            state.load_tracking();
        }
    }
    if let Some(op) = bulk_op {
        state.bulk_scans(op);
    }
    if clean_confirm {
        state.modal.confirm = Some(ConfirmAction::CleanScanQueue);
    }
    if let Some((id, op, switch_to_queue)) = task_action {
        state.update_scan_task(id, op, switch_to_queue);
    }
    if let Some((id, title)) = remove_confirm {
        state.modal.confirm = Some(ConfirmAction::RemoveScanTask { id, title });
    }
    if let Some(p_num) = new_completed_page {
        state.scans.completed_page = p_num;
        state.load_completed_scans();
    }
}
