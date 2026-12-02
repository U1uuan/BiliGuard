//! View 5: Blacklist candidates (`candidates`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    assets::AvatarCache,
    format::review_kind_label,
    icons::Icon,
    state::{AppState, RouteTarget},
    theme::{card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        banner::render_batch_results,
        chip::{ChipTone, empty_state, render_chip, render_chip_with_dot},
        controls::{
            danger_btn, link_btn, secondary_btn, subtle_divider, toggle_switch,
        },
        import_panel::render_import_panel,
        pagination::render_pagination,
        user_cell::render_user_cell,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState, avatars: &mut AvatarCache) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let logged = state.is_logged_in();
    let follow_ok = state.is_follow_complete();
    let owner = state.current_account();

    let mut reviewed_toggled = false;
    let mut select_all_clicked = false;
    let mut block_selected_clicked = false;

    // Action bar
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            render_chip_with_dot(
                ui,
                if follow_ok {
                    "关注快照有效"
                } else {
                    "关注快照待核验，暂停拉黑"
                },
                if follow_ok {
                    ChipTone::Safe
                } else {
                    ChipTone::Hit
                },
                true,
            );
            ui.add_space(8.0);
            if toggle_switch(ui, &mut state.list.candidates_reviewed, "查看已复核", true).changed()
            {
                reviewed_toggled = true;
            }

            let sel_count = state.list.selected_mids.len();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_btn(
                    ui,
                    &format!("拉黑所选（{sel_count}）"),
                    Some(Icon::Ban),
                    !busy && sel_count > 0 && logged && follow_ok,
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
                    !busy && logged && !state.list.candidates_reviewed,
                )
                .clicked()
                {
                    select_all_clicked = true;
                }
            });
        });
    });

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);
    ui.add_space(12.0);

    let import_res = render_import_panel(
        ui,
        "candidates_import",
        "在当前本地记录中匹配 UID，加入批量复核选择。",
        &mut state.list.import_text,
        !busy && logged && !state.list.candidates_reviewed,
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

    let mut goto_detections: Option<Mid> = None;
    let mut goto_debug: Option<Rpid> = None;
    let mut block_single: Option<Mid> = None;
    let mut review_op: Option<(Mid, ReviewOp)> = None;
    let mut add_whitelist: Option<Mid> = None;
    let mut new_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::UserAlert,
                "暂无候选账号",
                Some("扫描评论命中规则后，未受白名单保护的账号会汇总在此。"),
            );
        } else {
            let selectable_page_mids: Vec<Mid> = state
                .list
                .rows
                .iter()
                .filter(|r| state.can_select_list_row(r))
                .filter_map(|r| match r {
                    ListRow::Candidate(c) => Some(c.mid),
                    _ => None,
                })
                .collect();
            let mut all_page_selected = !selectable_page_mids.is_empty()
                && selectable_page_mids
                    .iter()
                    .all(|m| state.list.selected_mids.contains(m));

            let rows = state.list.rows.clone();
            TableBuilder::new(ui)
                .id_salt("candidates_table")
                .cell_layout(egui::Layout::left_to_right(egui::Align::TOP))
                .column(Column::exact(90.0))
                .column(Column::remainder().at_least(260.0))
                .column(Column::initial(205.0).at_least(155.0))
                .column(Column::initial(270.0).at_least(210.0))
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
                    header.col(|ui| table_header_cell(ui, "账号"));
                    header.col(|ui| table_header_cell(ui, "证据"));
                    header.col(|ui| table_header_cell(ui, "状态或操作"));
                })
                .body(|mut body| {
                    for item in &rows {
                        let ListRow::Candidate(r) = item else {
                            continue;
                        };
                        let selectable = state.can_select_list_row(item);
                        body.row(96.0, |mut row| {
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
                                    let mut extra = Vec::new();
                                    if let Some(sig) =
                                        r.signature.as_deref().filter(|s| !s.is_empty())
                                    {
                                        extra.push(sig.to_string());
                                    }
                                    let mut parts = Vec::new();
                                    if let Some(lvl) = r.level {
                                        parts.push(format!("Lv.{lvl}"));
                                    }
                                    if let Some(v) = r.verify {
                                        parts.push(if v == 0 || v == 1 {
                                            "已认证".to_string()
                                        } else {
                                            "未认证".to_string()
                                        });
                                    }
                                    if let Some(vip) = r.vip {
                                        parts.push(if vip > 0 {
                                            "大会员".to_string()
                                        } else {
                                            "普通会员".to_string()
                                        });
                                    }
                                    if !parts.is_empty() {
                                        extra.push(parts.join(" · "));
                                    }
                                    render_user_cell(
                                        ui,
                                        r.mid,
                                        &r.name,
                                        Some(&r.face),
                                        &extra,
                                        state,
                                        avatars,
                                    );
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    if link_btn(
                                        ui,
                                        &format!("{} 条评论 · {} 个视频", r.hits, r.videos),
                                        Some(Icon::SparkFilter),
                                    )
                                    .clicked()
                                    {
                                        goto_detections = Some(r.mid);
                                    }
                                    if let Some(score) = r.score {
                                        ui.label(mono_text(
                                            format!("规则分 {score}"),
                                            12.0,
                                            p.text_muted,
                                        ));
                                    }
                                    if let Some(rpid) = r.review_rpid
                                        && link_btn(ui, "本机模型复核", Some(Icon::Terminal))
                                            .clicked()
                                    {
                                        goto_debug = Some(rpid);
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    render_chip(
                                        ui,
                                        review_kind_label(r.review.as_ref()),
                                        if r.review.is_some() {
                                            ChipTone::Safe
                                        } else {
                                            ChipTone::Hit
                                        },
                                    );
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if r.review.is_some() {
                                            if secondary_btn(
                                                ui,
                                                "恢复待处理",
                                                Some(Icon::Refresh),
                                                !busy && logged,
                                            )
                                            .clicked()
                                            {
                                                review_op = Some((r.mid, ReviewOp::Restore));
                                            }
                                        } else if selectable {
                                            if danger_btn(
                                                ui,
                                                "拉黑",
                                                Some(Icon::Ban),
                                                !busy && logged && follow_ok,
                                            )
                                            .clicked()
                                            {
                                                block_single = Some(r.mid);
                                            }
                                            if link_btn(ui, "误报", None).clicked() && !busy && logged
                                            {
                                                review_op =
                                                    Some((r.mid, ReviewOp::FalsePositive));
                                            }
                                            if link_btn(ui, "忽略", None).clicked() && !busy && logged
                                            {
                                                review_op = Some((r.mid, ReviewOp::Ignore));
                                            }
                                            if link_btn(ui, "加白名单", None).clicked()
                                                && !busy
                                                && logged
                                            {
                                                add_whitelist = Some(r.mid);
                                            }
                                        }
                                    });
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

    if reviewed_toggled {
        state.list.page = 0;
        state.list.page_entry = "1".to_string();
        state.list.selected_mids.clear();
        state.load_current_list();
    }
    if select_all_clicked {
        state.select_all_eligible();
    }
    if block_selected_clicked {
        let mids: Vec<Mid> = state.list.selected_mids.iter().copied().collect();
        state.prompt_relation_confirm(RelationshipOp::Block, mids);
    }
    if let Some(mid) = goto_detections {
        state.navigate(RouteTarget::detections_for_mid(mid));
    }
    if let Some(rpid) = goto_debug {
        state.navigate(RouteTarget::debug_comment(rpid));
    }
    if let Some(mid) = block_single {
        state.prompt_relation_confirm(RelationshipOp::Block, vec![mid]);
    }
    if let Some((mid, op)) = review_op
        && let Some(owner_ref) = owner
    {
        state.review_candidate(owner_ref, mid, op);
    }
    if let Some(mid) = add_whitelist
        && let Some(owner_ref) = owner
    {
        state.change_protection(
            owner_ref,
            mid,
            ProtectionChange::AddManual {
                note: String::new(),
            },
        );
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}
