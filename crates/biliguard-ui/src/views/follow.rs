//! View 7: Follow whitelist (`follow`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    assets::AvatarCache,
    format::{follow_status_label, format_count, format_unix, format_unix_opt},
    icons::Icon,
    state::AppState,
    theme::{body_text, bold_text, card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        chip::{ChipTone, empty_state, render_chip_with_dot},
        controls::{icon_badge, primary_btn, subtle_divider},
        pagination::render_pagination,
        user_cell::render_user_cell,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState, avatars: &mut AvatarCache) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let dash = state.dashboard.clone();
    let can_sync = dash
        .as_ref()
        .is_some_and(|d| d.account.logged || d.account.expired);
    let mut sync_clicked = false;

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let complete = dash.as_ref().is_some_and(|d| d.follow.complete);
            icon_badge(
                ui,
                Icon::UserCheck,
                34.0,
                if complete {
                    p.chip_safe_fg
                } else {
                    p.accent_text
                },
                if complete {
                    p.chip_safe_bg
                } else {
                    p.accent_soft
                },
            );
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let title = match &dash {
                    Some(d) if d.follow.complete => "关注快照完整".to_string(),
                    Some(d) => format!("关注快照 {}", follow_status_label(&d.follow.status)),
                    None => "关注快照".to_string(),
                };
                ui.label(bold_text(title, 15.0, p.text_primary));
                if let Some(d) = &dash {
                    let mut sub = format!(
                        "已保存 {} 人 · 本次报告 {} 人 · 最近完整同步 {}",
                        format_count(d.follow.count),
                        format_count(d.follow.expected),
                        format_unix_opt(d.follow.last)
                    );
                    if let Some(err) = d.follow.error.as_deref().filter(|s| !s.is_empty()) {
                        sub.push_str(" · ");
                        sub.push_str(err);
                    }
                    ui.label(body_text(sub, 12.5, p.text_muted));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_btn(ui, "立即同步", Some(Icon::Refresh), !busy && can_sync).clicked() {
                    sync_clicked = true;
                }
            });
        });
    });

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);
    ui.add_space(12.0);

    let mut new_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::UserCheck,
                "暂无关注白名单记录",
                Some("登录并同步关注后，你关注的账号会自动受到保护。"),
            );
        } else {
            let rows = state.list.rows.clone();
            TableBuilder::new(ui)
                .id_salt("follow_table")
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::remainder().at_least(260.0))
                .column(Column::exact(185.0))
                .column(Column::exact(220.0))
                .header(36.0, |mut header| {
                    header.col(|ui| table_header_cell(ui, "账号"));
                    header.col(|ui| table_header_cell(ui, "关注时间"));
                    header.col(|ui| table_header_cell(ui, "保护状态"));
                })
                .body(|mut body| {
                    for item in &rows {
                        let ListRow::Follow(r) = item else {
                            continue;
                        };
                        body.row(64.0, |mut row| {
                            row.col(|ui| {
                                ui.add_space(10.0);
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
                            row.col(|ui| {
                                ui.label(mono_text(format_unix(r.followed), 12.0, p.text_muted));
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    render_chip_with_dot(ui, "已保护", ChipTone::Safe, true);
                                    ui.label(mono_text(
                                        format!("同步于 {}", format_unix(r.synced)),
                                        11.0,
                                        p.text_subtle,
                                    ));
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

    if sync_clicked {
        state.sync_account_list(SyncKind::Follow);
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}
