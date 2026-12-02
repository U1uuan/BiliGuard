//! View 6: Remote blacklist management (`blacklist`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    assets::AvatarCache,
    format::{format_unix_opt, video_url},
    icons::Icon,
    state::AppState,
    theme::{body_text, card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        banner::render_batch_results,
        chip::{ChipTone, empty_state, render_chip},
        controls::{link_btn, primary_btn, secondary_btn, subtle_divider, toggle_switch},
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

    let mut sync_black = false;
    let mut retained_toggled = false;
    let mut bulk_retain: Option<bool> = None;
    let mut select_all_clicked = false;
    let mut unblock_selected_clicked = false;

    // Action bar
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if secondary_btn(ui, "同步 B 站黑名单", Some(Icon::Refresh), !busy && logged).clicked()
            {
                sync_black = true;
            }
            ui.add_space(6.0);
            toggle_switch(
                ui,
                &mut state.list.protect_after_unblock,
                "取消拉黑后加入豁免",
                true,
            );
            ui.add_space(6.0);
            if toggle_switch(
                ui,
                &mut state.list.black_retained_only,
                "仅看保留拉黑",
                !busy,
            )
            .changed()
            {
                retained_toggled = true;
            }
        });

        ui.add_space(10.0);
        subtle_divider(ui);
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            let sel_count = state.list.selected_mids.len();
            if secondary_btn(ui, "全选筛选结果", None, !busy && logged).clicked() {
                select_all_clicked = true;
            }
            if secondary_btn(ui, "清空选择", None, !busy && sel_count > 0).clicked() {
                state.list.selected_mids.clear();
            }
            if secondary_btn(ui, "保留所选", Some(Icon::Shield), !busy && logged && sel_count > 0)
                .clicked()
            {
                bulk_retain = Some(true);
            }
            if secondary_btn(ui, "移出保留名单", None, !busy && logged && sel_count > 0).clicked() {
                bulk_retain = Some(false);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_btn(
                    ui,
                    &format!("取消所选拉黑（{sel_count}）"),
                    Some(Icon::CheckCircle),
                    !busy && logged && sel_count > 0,
                )
                .clicked()
                {
                    unblock_selected_clicked = true;
                }
            });
        });
    });

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);
    ui.add_space(12.0);

    let import_res = render_import_panel(
        ui,
        "black_import",
        "读取导入名单，确认后逐个核验并拉黑。",
        &mut state.list.import_text,
        !busy && logged && follow_ok,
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

    let mut toggle_retain: Option<(Mid, bool)> = None;
    let mut single_unblock: Option<Mid> = None;
    let mut new_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::Ban,
                "暂无黑名单记录",
                Some("点击「同步 B 站黑名单」拉取当前账号的远端黑名单快照。"),
            );
        } else {
            let page_mids: Vec<Mid> = state
                .list
                .rows
                .iter()
                .filter_map(|r| match r {
                    ListRow::Black(b) => Some(b.mid),
                    _ => None,
                })
                .collect();
            let mut all_page_selected = !page_mids.is_empty()
                && page_mids
                    .iter()
                    .all(|m| state.list.selected_mids.contains(m));

            let rows = state.list.rows.clone();
            TableBuilder::new(ui)
                .id_salt("blacklist_table")
                .cell_layout(egui::Layout::left_to_right(egui::Align::TOP))
                .column(Column::exact(90.0))
                .column(Column::initial(225.0).at_least(165.0))
                .column(Column::remainder().at_least(260.0))
                .column(Column::exact(225.0))
                .header(36.0, |mut header| {
                    header.col(|ui| {
                        let avail = ui.available_rect_before_wrap();
                        ui.painter().rect_filled(avail, 0.0, p.table_head_bg);
                        ui.add_space(10.0);
                        ui.centered_and_justified(|ui| {
                            if ui
                                .add_enabled(
                                    !busy && !page_mids.is_empty(),
                                    egui::Checkbox::new(&mut all_page_selected, "全选本页"),
                                )
                                .changed()
                            {
                                if all_page_selected {
                                    for m in &page_mids {
                                        state.list.selected_mids.insert(*m);
                                    }
                                } else {
                                    for m in &page_mids {
                                        state.list.selected_mids.remove(m);
                                    }
                                }
                            }
                        });
                    });
                    header.col(|ui| table_header_cell(ui, "账号"));
                    header.col(|ui| table_header_cell(ui, "时间与来源"));
                    header.col(|ui| table_header_cell(ui, "状态或操作"));
                })
                .body(|mut body| {
                    for item in &rows {
                        let ListRow::Black(r) = item else {
                            continue;
                        };
                        body.row(96.0, |mut row| {
                            row.col(|ui| {
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.add_space(10.0);
                                    let mut checked = state.list.selected_mids.contains(&r.mid);
                                    if ui
                                        .add_enabled(
                                            !busy,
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
                                    render_user_cell(
                                        ui,
                                        r.mid,
                                        &r.name,
                                        Some(&r.face),
                                        &[],
                                        state,
                                        avatars,
                                    );
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(mono_text(
                                        format_unix_opt(r.since),
                                        12.0,
                                        p.text_muted,
                                    ));
                                    if let Some(vid) = r.video.as_deref().filter(|s| !s.is_empty())
                                    {
                                        ui.horizontal(|ui| {
                                            if link_btn(ui, vid, Some(Icon::ExternalLink)).clicked()
                                            {
                                                let _ = open::that_detached(video_url(vid));
                                            }
                                            if let Some(rpid) = r.rpid {
                                                ui.label(mono_text(
                                                    format!("· RPID {rpid}"),
                                                    11.5,
                                                    p.text_subtle,
                                                ));
                                            }
                                        });
                                        if let Some(body_txt) = &r.body {
                                            ui.label(body_text(body_txt, 12.5, p.text_primary));
                                        }
                                        if let Some(reason) = &r.reason {
                                            ui.label(body_text(reason, 11.5, p.text_muted));
                                        }
                                    }
                                });
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.add_space(6.0);
                                    if r.retained {
                                        render_chip(ui, "保留拉黑", ChipTone::Safe);
                                        ui.add_space(6.0);
                                    }
                                    ui.horizontal_wrapped(|ui| {
                                        let label = if r.retained {
                                            "移出保留"
                                        } else {
                                            "保留拉黑"
                                        };
                                        if secondary_btn(ui, label, None, !busy && logged).clicked()
                                        {
                                            toggle_retain = Some((r.mid, !r.retained));
                                        }
                                        if secondary_btn(ui, "取消拉黑", None, !busy && logged)
                                            .clicked()
                                        {
                                            single_unblock = Some(r.mid);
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

    if sync_black {
        state.sync_account_list(SyncKind::Black);
    }
    if retained_toggled {
        state.list.page = 0;
        state.list.page_entry = "1".to_string();
        state.list.selected_mids.clear();
        state.load_current_list();
    }
    if let Some(retain) = bulk_retain
        && let Some(owner_ref) = owner
    {
        let mids: Vec<Mid> = state.list.selected_mids.iter().copied().collect();
        state.set_blacklist_retention(owner_ref, mids, retain);
    }
    if select_all_clicked {
        state.select_all_eligible();
    }
    if unblock_selected_clicked {
        let mids: Vec<Mid> = state.list.selected_mids.iter().copied().collect();
        state.prompt_relation_confirm(RelationshipOp::Unblock, mids);
    }
    if let Some((mid, retain)) = toggle_retain
        && let Some(owner_ref) = owner
    {
        state.set_blacklist_retention(owner_ref, vec![mid], retain);
    }
    if let Some(mid) = single_unblock {
        state.prompt_relation_confirm(RelationshipOp::Unblock, vec![mid]);
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}
