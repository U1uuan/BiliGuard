//! View 4: Detection results (`detections`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    format::{
        ALL_VERDICTS, block_state_label, comment_url, detection_class_label, format_unix,
        format_unix_opt, profile_url, protection_state_label,
    },
    icons::Icon,
    state::{AppState, Route, RouteTarget},
    theme::{body_text, bold_text, card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        banner::render_batch_results,
        chip::{ChipTone, empty_state, render_chip, render_chip_with_dot},
        controls::{
            danger_btn, link_btn, secondary_btn, subtle_divider, toggle_switch,
        },
        import_panel::render_import_panel,
        pagination::render_pagination,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let logged = state.is_logged_in();
    let follow_ok = state.is_follow_complete();
    let dash = state.dashboard.clone();

    let mut filter_changed = false;
    let mut reload_reasons = false;
    let mut sync_black = false;
    let mut goto_settings = false;
    let mut goto_rules = false;
    let mut clear_mid_filter = false;
    let mut select_all_clicked = false;
    let mut block_selected_clicked = false;

    // 1. Clean, compact 2-row filter & batch action card
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Row 1: Filters + Review mode & sync
        ui.horizontal_wrapped(|ui| {
            ui.label(body_text("判定", 12.5, p.text_muted));
            let prev_verdict = state.list.detection_verdict;
            let verdict_label = state
                .list
                .detection_verdict
                .map(detection_class_label)
                .unwrap_or("全部判定");
            egui::ComboBox::from_id_salt("det_verdict")
                .selected_text(verdict_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut state.list.detection_verdict, None, "全部判定");
                    for &v in ALL_VERDICTS {
                        ui.selectable_value(
                            &mut state.list.detection_verdict,
                            Some(v),
                            detection_class_label(v),
                        );
                    }
                });
            if state.list.detection_verdict != prev_verdict {
                filter_changed = true;
            }

            ui.add_space(6.0);
            ui.label(body_text("拉黑状态", 12.5, p.text_muted));
            let prev_block_idx = block_to_idx(state.list.detection_block.as_ref());
            let mut block_idx = prev_block_idx;
            let block_label = state
                .list
                .detection_block
                .as_ref()
                .map(block_state_label)
                .unwrap_or("全部状态");
            egui::ComboBox::from_id_salt("det_block")
                .selected_text(block_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut block_idx, 0, "全部状态");
                    ui.selectable_value(&mut block_idx, 1, "已拉黑");
                    ui.selectable_value(&mut block_idx, 2, "未拉黑");
                    ui.selectable_value(&mut block_idx, 3, "未核验");
                });
            if block_idx != prev_block_idx {
                state.list.detection_block = idx_to_block(block_idx);
                filter_changed = true;
            }

            ui.add_space(6.0);
            let selected_count = state.list.selected_reasons.len();
            let reason_btn_label = if selected_count > 0 {
                format!("判定理由（已选 {selected_count}）")
            } else {
                "判定理由（全部）".to_string()
            };
            ui.menu_button(reason_btn_label, |ui| {
                ui.set_min_width(320.0);
                ui.label(body_text("显示命中任一所选理由的评论。", 12.0, p.text_muted));
                subtle_divider(ui);
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    if state.list.reason_options.is_empty() {
                        ui.label(body_text("暂无理由记录。", 12.5, p.text_muted));
                    } else {
                        for opt in &state.list.reason_options {
                            let mut checked = state.list.selected_reasons.contains(&opt.key);
                            let label = format!("{} ({})", opt.label, opt.count);
                            if ui.checkbox(&mut checked, label).changed() {
                                if checked {
                                    if state.list.selected_reasons.len() < 50 {
                                        state.list.selected_reasons.push(opt.key.clone());
                                    }
                                } else {
                                    state.list.selected_reasons.retain(|k| k != &opt.key);
                                }
                                filter_changed = true;
                            }
                        }
                    }
                });
                if !state.list.selected_reasons.is_empty() {
                    subtle_divider(ui);
                    if link_btn(ui, "清空理由筛选", None).clicked() {
                        state.list.selected_reasons.clear();
                        filter_changed = true;
                    }
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_btn(ui, "同步黑名单", Some(Icon::Refresh), !busy && logged).clicked() {
                    sync_black = true;
                }
                if link_btn(ui, "切换复核方式", Some(Icon::Settings)).clicked() {
                    goto_settings = true;
                }
                let auto_armed = dash.as_ref().is_some_and(|d| d.settings.automatic_armed);
                render_chip_with_dot(
                    ui,
                    if auto_armed { "自动拉黑" } else { "人工复核" },
                    if auto_armed {
                        ChipTone::Accent
                    } else {
                        ChipTone::Neutral
                    },
                    true,
                );
            });
        });

        ui.add_space(10.0);
        subtle_divider(ui);
        ui.add_space(10.0);

        // Row 2: Legacy toggle + Cleaner link + right-aligned Batch selection controls
        ui.horizontal_wrapped(|ui| {
            if toggle_switch(ui, &mut state.list.detection_legacy, "查看旧版判定", true).changed() {
                state.list.selected_reasons.clear();
                state.list.detection_verdict = None;
                filter_changed = true;
                reload_reasons = true;
            }
            ui.add_space(8.0);
            if link_btn(ui, "用 Cleaner 复查历史评论", Some(Icon::Sliders)).clicked() {
                goto_rules = true;
            }
            if let Some(t) = dash.as_ref().and_then(|d| d.black_synced) {
                ui.add_space(8.0);
                ui.label(mono_text(
                    format!("黑名单同步 {}", format_unix_opt(Some(t))),
                    11.5,
                    p.text_subtle,
                ));
            }

            let sel_count = state.list.selected_mids.len();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_btn(
                    ui,
                    &format!("拉黑所选（{sel_count}）"),
                    Some(Icon::Ban),
                    !busy && sel_count > 0 && follow_ok && logged,
                )
                .clicked()
                {
                    block_selected_clicked = true;
                }
                if secondary_btn(ui, "清空选择", None, !busy && sel_count > 0).clicked() {
                    state.list.selected_mids.clear();
                }
                if secondary_btn(
                    ui,
                    "全选筛选结果",
                    None,
                    !busy && logged && !state.list.detection_legacy,
                )
                .clicked()
                {
                    select_all_clicked = true;
                }
            });
        });

        // Optional MID filter bar
        if let Some(mid) = state.list.detection_mid {
            ui.add_space(10.0);
            subtle_divider(ui);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                render_chip(ui, &format!("筛选账号 MID {mid}"), ChipTone::Accent);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link_btn(ui, "查看全部账号", None).clicked() {
                        clear_mid_filter = true;
                    }
                });
            });
        }
    });

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);
    ui.add_space(12.0);

    let import_res = render_import_panel(
        ui,
        "detections_import",
        "在当前本地记录中匹配 UID，加入批量复核选择。",
        &mut state.list.import_text,
        !busy && logged,
    );
    if let Some(err) = import_res.file_error {
        state.set_error(err);
    }
    if import_res.submit {
        state.import_selection();
    }

    if !state.batch.results.is_empty() {
        ui.add_space(12.0);
        render_batch_results(ui, state);
    }

    ui.add_space(12.0);

    // Main detections table
    let mut jump_debug: Option<Rpid> = None;
    let mut single_block: Option<Mid> = None;
    let mut new_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::SparkFilter,
                "暂无检测结果",
                Some("尝试调整上方筛选条件，或在「视频搜索」中添加扫描任务。"),
            );
        } else {
            let selectable_page_mids: Vec<Mid> = state
                .list
                .rows
                .iter()
                .filter(|r| state.can_select_list_row(r))
                .filter_map(|r| match r {
                    ListRow::Detection(d) => Some(d.mid),
                    _ => None,
                })
                .collect();
            let mut all_page_selected = !selectable_page_mids.is_empty()
                && selectable_page_mids
                    .iter()
                    .all(|m| state.list.selected_mids.contains(m));

            let rows = state.list.rows.clone();
            TableBuilder::new(ui)
                .id_salt("detections_table")
                .cell_layout(egui::Layout::left_to_right(egui::Align::TOP))
                .column(Column::exact(90.0))
                .column(Column::remainder().at_least(270.0))
                .column(Column::initial(155.0).at_least(115.0))
                .column(Column::exact(115.0))
                .column(Column::initial(250.0).at_least(180.0))
                .column(Column::exact(126.0))
                .header(36.0, |mut header| {
                    header.col(|ui| {
                        let avail = ui.available_rect_before_wrap();
                        ui.painter().rect_filled(avail, 0.0, p.table_head_bg);
                        ui.add_space(10.0);
                        ui.centered_and_justified(|ui| {
                            if ui
                                .add_enabled(
                                    !busy && !selectable_page_mids.is_empty(),
                                    egui::Checkbox::new(&mut all_page_selected, "全选本页"),
                                )
                                .changed()
                            {
                                if all_page_selected {
                                    for m in &selectable_page_mids {
                                        state.list.selected_mids.insert(*m);
                                    }
                                } else {
                                    for m in &selectable_page_mids {
                                        state.list.selected_mids.remove(m);
                                    }
                                }
                            }
                        });
                    });
                    header.col(|ui| table_header_cell(ui, "视频与评论"));
                    header.col(|ui| table_header_cell(ui, "账号"));
                    header.col(|ui| table_header_cell(ui, "分类"));
                    header.col(|ui| table_header_cell(ui, "理由与证据"));
                    header.col(|ui| table_header_cell(ui, "拉黑状态"));
                })
                .body(|mut body| {
                    for item in &rows {
                        let ListRow::Detection(r) = item else {
                            continue;
                        };
                        let selectable = state.can_select_list_row(item);
                        body.row(116.0, |mut row| {
                            row.col(|ui| {
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.add_space(10.0);
                                    let mut checked =
                                        selectable && state.list.selected_mids.contains(&r.mid);
                                    if ui
                                        .add_enabled(
                                            !busy && selectable,
                                            egui::Checkbox::without_text(&mut checked),
                                        )
                                        .changed()
                                    {
                                        if checked {
                                            state.list.selected_mids.insert(r.mid);
                                        } else {
                                            state.list.selected_mids.remove(&r.mid);
                                        }
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    if link_btn(ui, &r.video, Some(Icon::ExternalLink)).clicked() {
                                        let _ = open::that_detached(comment_url(&r.video, r.rpid));
                                    }
                                    ui.label(mono_text(
                                        format!("RPID {} · {}", r.rpid, format_unix(r.posted)),
                                        11.0,
                                        p.text_subtle,
                                    ));
                                    ui.label(body_text(&r.body, 13.0, p.text_primary));
                                    if link_btn(ui, "调试或用本机模型复核", Some(Icon::Terminal))
                                        .clicked()
                                    {
                                        jump_debug = Some(r.rpid);
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    let display = if r.name.trim().is_empty() {
                                        "B 站主页"
                                    } else {
                                        &r.name
                                    };
                                    if link_btn(ui, display, Some(Icon::ExternalLink)).clicked() {
                                        let _ = open::that_detached(profile_url(r.mid));
                                    }
                                    ui.label(mono_text(format!("MID {}", r.mid), 11.5, p.text_muted));
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(8.0);
                                    let tone = match r.class {
                                        DetectionClass::AiConfirmed => ChipTone::Danger,
                                        DetectionClass::AiLikely => ChipTone::Hit,
                                        _ => ChipTone::Neutral,
                                    };
                                    render_chip_with_dot(
                                        ui,
                                        detection_class_label(r.class),
                                        tone,
                                        true,
                                    );
                                    if let Some(score) = r.score {
                                        ui.add_space(4.0);
                                        ui.label(mono_text(
                                            format!("规则分 {score}"),
                                            11.5,
                                            p.text_muted,
                                        ));
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(bold_text(&r.reason, 12.5, p.text_primary));
                                    let rules_str = if r.rules.is_empty() {
                                        "—".to_string()
                                    } else {
                                        r.rules.join("、")
                                    };
                                    let kw_str = if r.keywords.is_empty() {
                                        "—".to_string()
                                    } else {
                                        r.keywords.join("、")
                                    };
                                    ui.label(body_text(
                                        format!("规则：{rules_str}"),
                                        11.5,
                                        p.text_muted,
                                    ));
                                    ui.label(body_text(
                                        format!("关键词：{kw_str}"),
                                        11.5,
                                        p.text_muted,
                                    ));
                                    let ver = if r.stale {
                                        "旧判定 · 待复查".to_string()
                                    } else {
                                        format!(
                                            "v{} · {}",
                                            r.rule_version,
                                            format_unix(r.detected)
                                        )
                                    };
                                    ui.label(mono_text(ver, 11.0, p.text_subtle));
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(8.0);
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    render_chip(
                                        ui,
                                        block_state_label(&r.block_state),
                                        match r.block_state {
                                            BlockState::Blocked => ChipTone::Safe,
                                            _ => ChipTone::Neutral,
                                        },
                                    );
                                    if let Some(prot) = &r.protection {
                                        ui.label(body_text(
                                            protection_state_label(prot),
                                            11.5,
                                            p.text_muted,
                                        ));
                                    } else if !r.stale
                                        && !matches!(r.block_state, BlockState::Blocked)
                                        && secondary_btn(
                                            ui,
                                            "拉黑账号",
                                            Some(Icon::Ban),
                                            !busy && logged && follow_ok,
                                        )
                                        .clicked()
                                    {
                                        single_block = Some(r.mid);
                                    }
                                });
                            });
                        });
                    }
                });
        }

        subtle_divider(ui);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(20, 12))
            .show(ui, |ui| {
                new_page = render_pagination(
                    ui,
                    state.list.page,
                    state.list.total,
                    &mut state.list.page_entry,
                    busy,
                )
                .new_page;
            });
    });

    if filter_changed {
        state.list.page = 0;
        state.list.page_entry = "1".to_string();
        state.list.selected_mids.clear();
        state.load_current_list();
    }
    if reload_reasons {
        state.load_detection_reasons();
    }
    if sync_black {
        state.sync_account_list(SyncKind::Black);
    }
    if goto_settings {
        state.navigate_simple(Route::Settings);
    }
    if goto_rules {
        state.navigate_simple(Route::Rules);
    }
    if clear_mid_filter {
        state.navigate_simple(Route::Detections);
    }
    if select_all_clicked {
        state.select_all_eligible();
    }
    if block_selected_clicked {
        let mids: Vec<Mid> = state.list.selected_mids.iter().copied().collect();
        state.prompt_relation_confirm(RelationshipOp::Block, mids);
    }
    if let Some(rpid) = jump_debug {
        state.navigate(RouteTarget::debug_comment(rpid));
    }
    if let Some(mid) = single_block {
        state.prompt_relation_confirm(RelationshipOp::Block, vec![mid]);
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}

fn block_to_idx(block: Option<&BlockState>) -> usize {
    match block {
        None => 0,
        Some(BlockState::Blocked) => 1,
        Some(BlockState::Unblocked) => 2,
        Some(BlockState::Unknown) => 3,
    }
}

fn idx_to_block(idx: usize) -> Option<BlockState> {
    match idx {
        1 => Some(BlockState::Blocked),
        2 => Some(BlockState::Unblocked),
        3 => Some(BlockState::Unknown),
        _ => None,
    }
}
