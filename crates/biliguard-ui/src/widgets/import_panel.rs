//! Collapsible bulk account import panel with native file picker (<=32KB) and paste area.

use crate::{
    icons::Icon,
    theme::{body_text, bold_text, card_frame, palette},
    widgets::controls::secondary_btn,
};

pub const LIST_IMPORT_MAX_BYTES: usize = 32_000;
pub const DEBUG_IMPORT_MAX_BYTES: usize = 110_000;

/// Opens a native file dialog, reads UTF-8 text if within `max_bytes`, and returns `(file_name, content)`.
pub fn pick_text_file(
    extensions: &[&str],
    max_bytes: usize,
    size_error: &str,
) -> Option<Result<(String, String), String>> {
    let path = rfd::FileDialog::new()
        .add_filter("支持的文本文件", extensions)
        .pick_file()?;
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) => return Some(Err(format!("无法读取文件信息：{e}"))),
    };
    if meta.len() as usize > max_bytes {
        return Some(Err(size_error.to_string()));
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => return Some(Err(format!("无法读取 UTF-8 文件内容：{e}"))),
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string();
    Some(Ok((name, content)))
}

pub struct ImportPanelResult {
    pub submit: bool,
    pub file_error: Option<String>,
}

pub fn render_import_panel(
    ui: &mut egui::Ui,
    id_salt: &str,
    hint: &str,
    text: &mut String,
    submit_enabled: bool,
) -> ImportPanelResult {
    let p = palette(ui.ctx());
    let mut submit = false;
    let mut file_error = None;

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::CollapsingHeader::new(bold_text("批量导入账号", 14.0, p.text_primary))
            .id_salt(id_salt)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.label(body_text(hint, 12.5, p.text_muted));
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(text)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY)
                        .hint_text("粘贴 UID、主页链接、CSV 或 JSON"),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if secondary_btn(ui, "读取名单文件", Some(Icon::Folder), true).clicked()
                        && let Some(res) = pick_text_file(
                            &["csv", "json", "txt"],
                            LIST_IMPORT_MAX_BYTES,
                            "名单文件超过 32 KB，请拆成多份导入。",
                        )
                    {
                        match res {
                            Ok((_, content)) => *text = content,
                            Err(err) => file_error = Some(err),
                        }
                    }
                    if secondary_btn(
                        ui,
                        "读取导入名单",
                        Some(Icon::Upload),
                        submit_enabled && !text.trim().is_empty(),
                    )
                    .clicked()
                    {
                        submit = true;
                    }
                });
            });
    });

    ImportPanelResult { submit, file_error }
}
