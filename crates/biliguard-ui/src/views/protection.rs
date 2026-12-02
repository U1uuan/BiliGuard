//! View 9: Protection list — unfollow cooldown and unblock exemptions (`protection`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    assets::AvatarCache,
    format::{format_unix, protection_kind_label},
    icons::Icon,
    state::{AppState, ConfirmAction},
    theme::{body_text, card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        chip::{ChipTone, empty_state, render_chip},
        controls::{danger_btn, secondary_btn, subtle_divider},
        pagination::render_pagination,
        user_cell::render_user_cell,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState, avatars: &mut AvatarCache) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let logged = state.is_logged_in();
    let owner = state.current_account();

    let mut select_all_clicked = false;
    let mut batch_remove_clicked = false;

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(body_text("批量选择适用于「取消拉黑豁免」。", 13.0, p.text_muted));
            let sel_count = state.list.selected_mids.len();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_btn(
                    ui,
                    &format!("解除所选保护（{sel_count}）"),
                    Some(Icon::Trash),
                    !busy && logged && sel_count > 0,
                )
                .clicked()
                {
                    batch_remove_clicked = true;
                }
                if secondary_btn(ui, "清空选择", None, !busy && sel_count > 0).clicked() {
                    state.list.selected_mids.clear();
                }
                if secondary_btn(ui, "全选所有页的取消拉黑保护", None, !busy && logged).clicked()
                {
                    select_all_clicked = true;
                }
            });
        });
    });

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);
    ui.add_space(12.0);

    let mut remove_single: Option<(Mid, ProtectionKind)> = None;
    let mut new_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::ShieldCheck,
                "暂无保护名单记录",
                Some("取消关注冷却期与取消拉黑豁免账号会在此列出。"),
            );
        } else {
            let selectable_page_mids: Vec<Mid> = state
                .list
                .rows
                .iter()
                .filter(|r| state.can_select_list_row(r))
                .filter_map(|r| match r {
                    ListRow::Protection(pr) => Some(pr.mid),
                    _ => None,
                })
                .collect();
            let mut all_page_selected = !selectable_page_mids.is_empty()
                && selectable_page_mids
                    .iter()
                    .all(|m| state.list.selected_mids.contains(m));

            let rows = state.list.rows.clone();
            TableBuilder::new(ui)
                .id_salt("protection_table")
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::exact(90.0))
                .column(Column::initial(250.0).at_least(185.0))
                .column(Column::remainder().at_least(210.0))
                .column(Column::exact(125.0))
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
                    header.col(|ui| table_header_cell(ui, "保护来源"));
                    header.col(|ui| table_header_cell(ui, "操作"));
                })
                .body(|mut body| {
                    for item in &rows {
                        let ListRow::Protection(r) = item else {
                            continue;
                        };
                        let selectable = state.can_select_list_row(item);
                        body.row(64.0, |mut row| {
                            row.col(|ui| {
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
                            row.col(|ui| {
                                render_user_cell(ui, r.mid, &r.name, None, &[], state, avatars);
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    render_chip(
                                        ui,
                                        protection_kind_label(&r.kind),
                                        if matches!(r.kind, ProtectionKind::Unblock) {
                                            ChipTone::Safe
                                        } else {
                                            ChipTone::Accent
                                        },
                                    );
                                    let sub = if matches!(r.kind, ProtectionKind::Unblock) {
                                        "长期保护".to_string()
                                    } else {
                                        format!("到期 {}", format_unix(r.until))
                                    };
                                    ui.label(mono_text(sub, 11.5, p.text_muted));
                                });
                            });
                            row.col(|ui| {
                                if secondary_btn(ui, "解除保护", None, !busy && logged).clicked() {
                                    remove_single = Some((r.mid, r.kind.clone()));
                                }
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

    if select_all_clicked {
        state.select_all_eligible();
    }
    if batch_remove_clicked
        && let Some(owner_ref) = owner
    {
        let mids: Vec<Mid> = state.list.selected_mids.iter().copied().collect();
        if !mids.is_empty() {
            state.modal.confirm = Some(ConfirmAction::BatchRemoveUnblockProtections {
                owner: owner_ref,
                mids,
            });
        }
    }
    if let Some((mid, kind)) = remove_single
        && let Some(owner_ref) = owner
    {
        state.modal.confirm = Some(ConfirmAction::RemoveSingleProtection {
            owner: owner_ref,
            mid,
            kind,
        });
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}
