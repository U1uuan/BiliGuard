//! Clean 50-row pagination bar with jump-to-page input and vector arrows.

use biliguard_contract::{Count, PageIndex};

use crate::{
    format::format_count,
    icons::Icon,
    theme::{body_text, mono_text, palette},
    widgets::controls::secondary_btn,
};

pub struct PaginationOutput {
    pub new_page: Option<PageIndex>,
}

pub fn render_pagination(
    ui: &mut egui::Ui,
    page: PageIndex,
    total: Count,
    page_entry: &mut String,
    busy: bool,
) -> PaginationOutput {
    let p = palette(ui.ctx());
    let total_pages = ((total.saturating_add(49)) / 50).max(1) as u32;
    let mut new_page = None;

    ui.horizontal(|ui| {
        ui.label(body_text("共 ", 12.5, p.text_muted));
        ui.label(mono_text(format_count(total), 12.5, p.text_primary));
        ui.label(body_text(" 条记录 · 第 ", 12.5, p.text_muted));
        ui.label(mono_text(
            format!("{} / {}", page + 1, total_pages),
            12.5,
            p.text_primary,
        ));
        ui.label(body_text(" 页", 12.5, p.text_muted));

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let jump_clicked = secondary_btn(ui, "跳转", None, !busy).clicked();
            let entry_resp = ui.add(
                egui::TextEdit::singleline(page_entry)
                    .desired_width(56.0)
                    .hint_text("页码"),
            );
            let enter_pressed =
                entry_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if (jump_clicked || enter_pressed)
                && !busy
                && let Ok(parsed) = page_entry.trim().parse::<u32>()
            {
                let clamped = parsed.clamp(1, total_pages) - 1;
                *page_entry = (clamped + 1).to_string();
                if clamped != page {
                    new_page = Some(clamped);
                }
            }

            if secondary_btn(
                ui,
                "下一页",
                Some(Icon::ArrowRight),
                !busy && page + 1 < total_pages,
            )
            .clicked()
            {
                let next = (page + 1).min(total_pages - 1);
                *page_entry = (next + 1).to_string();
                new_page = Some(next);
            }

            if secondary_btn(ui, "上一页", Some(Icon::ArrowLeft), !busy && page > 0).clicked() {
                let prev = page.saturating_sub(1);
                *page_entry = (prev + 1).to_string();
                new_page = Some(prev);
            }
        });
    });

    PaginationOutput { new_page }
}
