//! View 8: Manual whitelist (`manual_whitelist`).

use biliguard_contract::*;
use egui_extras::{Column, TableBuilder};

use crate::{
    assets::AvatarCache,
    format::format_unix,
    icons::Icon,
    state::AppState,
    theme::{body_text, bold_text, card_frame, mono_text, palette, table_card_frame},
    views::{render_list_search_toolbar, table_header_cell},
    widgets::{
        chip::empty_state,
        controls::{primary_btn, secondary_btn, subtle_divider},
        import_panel::{LIST_IMPORT_MAX_BYTES, pick_text_file},
        pagination::render_pagination,
        user_cell::render_user_cell,
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState, avatars: &mut AvatarCache) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let logged = state.is_logged_in();
    let owner = state.current_account();

    let mut import_clicked = false;
    let mut file_error: Option<String> = None;

    // Import manual whitelist card
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(bold_text("添加受保护账号", 14.5, p.text_primary));
        ui.add_space(6.0);
        ui.add(
            egui::TextEdit::multiline(&mut state.list.import_text)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("粘贴 UID、主页链接、CSV 或 JSON（单批最多 2000 个）"),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.list.manual_note)
                    .desired_width(260.0)
                    .hint_text("备注（可选，≤1000 字节）"),
            );
            if secondary_btn(ui, "读取名单文件", Some(Icon::Folder), !busy).clicked()
                && let Some(res) = pick_text_file(
                    &["csv", "json", "txt"],
                    LIST_IMPORT_MAX_BYTES,
                    "名单文件超过 32 KB，请拆成多份导入。",
                )
            {
                match res {
                    Ok((_, content)) => state.list.import_text = content,
                    Err(err) => file_error = Some(err),
                }
            }
            if primary_btn(
                ui,
                "导入白名单",
                Some(Icon::UserPlus),
                !busy && logged && !state.list.import_text.trim().is_empty(),
            )
            .clicked()
            {
                import_clicked = true;
            }
        });
    });

    if let Some(err) = file_error {
        state.set_error(err);
    }

    ui.add_space(12.0);
    render_list_search_toolbar(ui, state);
    ui.add_space(12.0);

    let mut remove_mid: Option<Mid> = None;
    let mut new_page: Option<PageIndex> = None;

    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if state.list.rows.is_empty() {
            empty_state(
                ui,
                Icon::UserPlus,
                "暂无手动白名单记录",
                Some("可在上方粘贴 UID 或导入 CSV/JSON 列表，避免误拉黑特定账号。"),
            );
        } else {
            let rows = state.list.rows.clone();
            TableBuilder::new(ui)
                .id_salt("manual_whitelist_table")
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(250.0).at_least(185.0))
                .column(Column::remainder().at_least(220.0))
                .column(Column::exact(115.0))
                .header(36.0, |mut header| {
                    header.col(|ui| table_header_cell(ui, "账号"));
                    header.col(|ui| table_header_cell(ui, "备注与时间"));
                    header.col(|ui| table_header_cell(ui, "操作"));
                })
                .body(|mut body| {
                    for item in &rows {
                        let ListRow::Manual(r) = item else {
                            continue;
                        };
                        body.row(64.0, |mut row| {
                            row.col(|ui| {
                                ui.add_space(10.0);
                                render_user_cell(ui, r.mid, &r.name, None, &[], state, avatars);
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    ui.label(body_text(
                                        if r.note.trim().is_empty() {
                                            "—"
                                        } else {
                                            &r.note
                                        },
                                        13.0,
                                        p.text_primary,
                                    ));
                                    ui.label(mono_text(
                                        format_unix(r.created),
                                        11.5,
                                        p.text_subtle,
                                    ));
                                });
                            });
                            row.col(|ui| {
                                if secondary_btn(ui, "移除", Some(Icon::Trash), !busy && logged)
                                    .clicked()
                                {
                                    remove_mid = Some(r.mid);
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

    if import_clicked {
        state.import_manual_whitelist();
    }
    if let Some(mid) = remove_mid
        && let Some(owner_ref) = owner
    {
        state.change_protection(
            owner_ref,
            mid,
            ProtectionChange::Remove(ProtectionKind::Manual),
        );
    }
    if let Some(p_num) = new_page {
        state.list.page = p_num;
        state.load_current_list();
    }
}
