//! All 14 native desktop views for BiliGuard v2, rebuilt with 100% functional parity.

pub mod blacklist;
pub mod candidates;
pub mod debug;
pub mod detections;
pub mod follow;
pub mod home;
pub mod login;
pub mod logs;
pub mod manual_whitelist;
pub mod protection;
pub mod rules;
pub mod scans;
pub mod settings;
pub mod videos;

use biliguard_contract::ExportFormat;

use crate::{
    icons::Icon,
    state::{AppState, Route},
    theme::{body_text, card_frame, palette},
    widgets::controls::{link_btn, secondary_btn},
};

pub use crate::widgets::controls::table_header_cell;

/// Shared search + sort + export toolbar used across list views.
pub fn render_list_search_toolbar(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let route = state.route();
    let busy = state.is_busy();
    let mut trigger_search = false;
    let mut export_fmt: Option<ExportFormat> = None;

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let hint = if route == Route::Logs && !state.list.logs_show_actions {
                "搜索操作或关键词"
            } else {
                "搜索 UID、用户名或关键词"
            };
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.list.keyword_input)
                    .desired_width(290.0)
                    .hint_text(hint),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                trigger_search = true;
            }
            if secondary_btn(ui, "搜索", Some(Icon::Search), !busy).clicked() {
                trigger_search = true;
            }

            if matches!(route, Route::Blacklist | Route::Candidates | Route::Detections) {
                ui.add_space(6.0);
                ui.label(body_text("排序", 12.5, p.text_muted));
                let is_black = route == Route::Blacklist;
                let current_alt = if is_black {
                    state.list.oldest_first
                } else {
                    state.list.sort_by_score
                };
                let alt_label = if is_black {
                    "最早拉黑优先"
                } else {
                    "规则分从高到低"
                };
                let selected_text = if current_alt { alt_label } else { "最近优先" };
                let mut next_alt = current_alt;
                egui::ComboBox::from_id_salt(("list_sort", route))
                    .selected_text(selected_text)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut next_alt, false, "最近优先");
                        ui.selectable_value(&mut next_alt, true, alt_label);
                    });
                if next_alt != current_alt {
                    if is_black {
                        state.list.oldest_first = next_alt;
                    } else {
                        state.list.sort_by_score = next_alt;
                    }
                    state.list.page = 0;
                    state.list.page_entry = "1".to_string();
                    state.list.selected_mids.clear();
                    state.load_current_list();
                }
            }

            if matches!(
                route,
                Route::Blacklist | Route::Candidates | Route::ManualWhitelist | Route::Detections
            ) {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if link_btn(ui, "UID", Some(Icon::Download)).clicked() {
                        export_fmt = Some(ExportFormat::Uid);
                    }
                    if link_btn(ui, "JSON", Some(Icon::Download)).clicked() {
                        export_fmt = Some(ExportFormat::Json);
                    }
                    if link_btn(ui, "CSV", Some(Icon::Download)).clicked() {
                        export_fmt = Some(ExportFormat::Csv);
                    }
                    ui.label(body_text("导出：", 12.5, p.text_muted));
                });
            }
        });
    });

    if trigger_search && !busy {
        state.list.active_keyword = state.list.keyword_input.trim().to_string();
        state.list.page = 0;
        state.list.page_entry = "1".to_string();
        state.list.selected_mids.clear();
        state.load_current_list();
    }
    if let Some(fmt) = export_fmt {
        state.export_current_list(fmt);
    }
}
