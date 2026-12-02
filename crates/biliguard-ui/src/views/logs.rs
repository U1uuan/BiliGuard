//! View 13: Operation logs and relationship action records (`logs`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    format::{action_status_label, format_unix, relationship_op_label},
    icons::Icon,
    state::AppState,
    theme::{body_text, bold_text, card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        banner::render_batch_results,
        chip::{ChipTone, empty_state, render_chip},
        controls::{secondary_btn, segmented_control, subtle_divider},
        pagination::render_pagination,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let mut switch_actions: Option<bool> = None;

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let sel = if state.list.logs_show_actions { 1 } else { 0 };
            if let Some(next) =
                segmented_control(ui, "logs_tab_seg", &["操作日志", "关系操作"], sel, true)
            {
                switch_actions = Some(next == 1);
            }
            ui.add_space(10.0);
            ui.label(body_text(
                if state.list.logs_show_actions {
                    "记录每次拉黑 / 取消拉黑远端核验结果，失败或未知状态支持原地重试。"
                } else {
                    "记录本地扫描、规则保存、白名单同步与数据库备份等关键事件。"
                },
                12.5,
                p.text_muted,
            ));
        });
    });

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);

    if !state.batch.results.is_empty() {
        ui.add_space(12.0);
        render_batch_results(ui, state);
    }

    ui.add_space(12.0);

    let mut retry_action: Option<(RelationshipOp, Mid)> = None;
    let mut new_page: Option<PageIndex> = None;
    let show_actions = state.list.logs_show_actions;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::FileLog,
                "暂无日志记录",
                Some("执行扫描、同步或关系操作后，审计记录会显示在此处。"),
            );
        } else {
            let rows = state.list.rows.clone();
            let mut builder = TableBuilder::new(ui)
                .id_salt(("logs_table", show_actions))
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::exact(175.0))
                .column(Column::initial(235.0).at_least(170.0))
                .column(Column::remainder().at_least(220.0));
            if show_actions {
                builder = builder.column(Column::exact(130.0));
            }
            builder
                .header(36.0, |mut header| {
                    header.col(|ui| table_header_cell(ui, "时间"));
                    header.col(|ui| table_header_cell(ui, "操作"));
                    header.col(|ui| table_header_cell(ui, "详情"));
                    if show_actions {
                        header.col(|ui| table_header_cell(ui, "处理"));
                    }
                })
                .body(|mut body| {
                    for item in &rows {
                        body.row(60.0, |mut row| match item {
                            ListRow::Log(log) => {
                                row.col(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(mono_text(format_unix(log.time), 12.0, p.text_muted));
                                });
                                row.col(|ui| {
                                    ui.label(bold_text(&log.action, 13.0, p.text_primary));
                                });
                                row.col(|ui| {
                                    ui.label(body_text(&log.detail, 13.0, p.text_secondary));
                                });
                            }
                            ListRow::Action(act) => {
                                row.col(|ui| {
                                    ui.add_space(8.0);
                                    ui.label(mono_text(format_unix(act.time), 12.0, p.text_muted));
                                });
                                row.col(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.horizontal(|ui| {
                                            ui.label(bold_text(
                                                relationship_op_label(&act.action),
                                                13.0,
                                                p.text_primary,
                                            ));
                                            let tone = match act.status {
                                                ActionStatus::Verified => ChipTone::Safe,
                                                ActionStatus::Failed => ChipTone::Danger,
                                                ActionStatus::Unknown | ActionStatus::Pending => {
                                                    ChipTone::Hit
                                                }
                                                _ => ChipTone::Neutral,
                                            };
                                            render_chip(ui, action_status_label(act.status), tone);
                                        });
                                        let prefix = if act.name.trim().is_empty() {
                                            String::new()
                                        } else {
                                            format!("{} · ", act.name)
                                        };
                                        ui.label(mono_text(
                                            format!("{prefix}UID {}", act.mid),
                                            11.5,
                                            p.text_muted,
                                        ));
                                    });
                                });
                                row.col(|ui| {
                                    ui.label(body_text(&act.detail, 13.0, p.text_secondary));
                                });
                                if show_actions {
                                    row.col(|ui| {
                                        if matches!(
                                            act.status,
                                            ActionStatus::Unknown
                                                | ActionStatus::Failed
                                                | ActionStatus::Pending
                                        ) && secondary_btn(
                                            ui,
                                            "核验重试",
                                            Some(Icon::Refresh),
                                            !busy,
                                        )
                                        .clicked()
                                        {
                                            retry_action = Some((act.action.clone(), act.mid));
                                        }
                                    });
                                }
                            }
                            _ => {}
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

    if let Some(actions) = switch_actions {
        state.list.logs_show_actions = actions;
        state.list.page = 0;
        state.list.page_entry = "1".to_string();
        state.load_current_list();
    }
    if let Some((op, mid)) = retry_action {
        state.prompt_relation_confirm(op, vec![mid]);
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}
