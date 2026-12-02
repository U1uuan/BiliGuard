//! View 11: Rule debugger, manual annotation & local LLM review (`debug`, original `RuleDebug.svelte`).

use biliguard_contract::*;
use egui::{CornerRadius, Frame, Margin, Stroke};

use crate::{
    format::{annotation_label_text, detection_class_label, model_provider_label},
    icons::Icon,
    state::{AppState, BatchFormat, DebugMode},
    theme::{body_text, bold_text, card_frame, mono_text, palette},
    widgets::{
        banner::render_notice_box,
        chip::{ChipTone, render_chip},
        controls::{
            icon_badge, primary_btn, secondary_btn, segmented_control, subtle_divider,
            toggle_switch,
        },
        import_panel::{DEBUG_IMPORT_MAX_BYTES, pick_text_file},
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let mut export_annotations = false;
    let mut load_stored_rpid: Option<Rpid> = None;
    let mut run_rules = false;
    let mut refresh_models: Option<bool> = None;
    let mut run_model = false;
    let mut annotate_req: Option<(usize, DetectionSample, Label)> = None;
    let mut file_err: Option<String> = None;
    let mut persist_model_cfg = false;

    // Top bar: Segmented mode switch + load stored comment + export annotations
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let sel = if state.debug.mode == DebugMode::Single {
                0
            } else {
                1
            };
            if let Some(next) =
                segmented_control(ui, "debug_mode_seg", &["单条测试", "批量测试"], sel, true)
            {
                state.debug.mode = if next == 0 {
                    DebugMode::Single
                } else {
                    DebugMode::Batch
                };
            }

            ui.add_space(12.0);
            ui.label(body_text("本地评论 ID", 12.5, p.text_muted));
            ui.add(
                egui::TextEdit::singleline(&mut state.debug.stored_id_input)
                    .desired_width(185.0)
                    .hint_text("可从检测结果跳转"),
            );
            let can_load = !state.debug.stored_id_input.trim().is_empty();
            if secondary_btn(ui, "加载并调试", Some(Icon::Terminal), !busy && can_load).clicked() {
                match state.debug.stored_id_input.trim().parse::<Rpid>() {
                    Ok(id) if id > 0 => load_stored_rpid = Some(id),
                    _ => file_err = Some("评论 ID 须为正整数。".to_string()),
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_btn(ui, "导出人工标注 JSONL", Some(Icon::Download), !busy).clicked() {
                    export_annotations = true;
                }
            });
        });
    });

    ui.add_space(14.0);

    // Split two-column layout: Left = rule testing form, Right = optional local AI
    ui.columns(2, |cols| {
        // Left: Rule test form
        card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Terminal, 30.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.label(bold_text(
                    if state.debug.mode == DebugMode::Single {
                        "单条评论规则测试"
                    } else {
                        "批量评论样本测试"
                    },
                    15.0,
                    p.text_primary,
                ));
            });
            ui.add_space(10.0);

            if state.debug.mode == DebugMode::Single {
                ui.label(bold_text("评论正文", 13.0, p.text_secondary));
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::multiline(&mut state.debug.sample_text)
                        .desired_rows(5)
                        .desired_width(f32::INFINITY)
                        .char_limit(4096)
                        .hint_text("输入待检测的评论正文"),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(body_text("账号 MID", 12.5, p.text_muted));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.debug.sample_mid)
                            .desired_width(140.0)
                            .hint_text("可选，载入本地历史"),
                    );
                    ui.label(body_text("视频 BV/AV", 12.5, p.text_muted));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.debug.sample_video)
                            .desired_width(140.0)
                            .hint_text("可选"),
                    );
                });
                ui.add_space(8.0);
                egui::CollapsingHeader::new(body_text("提供账号资料（可选）", 13.0, p.text_secondary))
                    .id_salt("debug_profile_details")
                    .show(ui, |ui| {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(body_text("昵称", 12.5, p.text_muted));
                            ui.add(
                                egui::TextEdit::singleline(&mut state.debug.sample_nickname)
                                    .desired_width(220.0),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(body_text("签名", 12.5, p.text_muted));
                            ui.add(
                                egui::TextEdit::singleline(&mut state.debug.sample_signature)
                                    .desired_width(220.0),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(body_text("账号等级（0~6）", 12.5, p.text_muted));
                            ui.add(
                                egui::TextEdit::singleline(&mut state.debug.sample_level)
                                    .desired_width(80.0),
                            );
                        });
                        toggle_switch(
                            ui,
                            &mut state.debug.sample_is_reply,
                            "这条评论是楼中楼回复",
                            true,
                        );
                    });
            } else {
                ui.horizontal(|ui| {
                    ui.label(body_text("样本格式", 12.5, p.text_muted));
                    egui::ComboBox::from_id_salt("debug_batch_format")
                        .selected_text(match state.debug.batch_format {
                            BatchFormat::Jsonl => "JSONL",
                            BatchFormat::Csv => "CSV",
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.debug.batch_format,
                                BatchFormat::Jsonl,
                                "JSONL",
                            );
                            ui.selectable_value(
                                &mut state.debug.batch_format,
                                BatchFormat::Csv,
                                "CSV",
                            );
                        });
                    if secondary_btn(ui, "选择样本文件", Some(Icon::Folder), !busy).clicked()
                        && let Some(res) = pick_text_file(
                            &["jsonl", "csv"],
                            DEBUG_IMPORT_MAX_BYTES,
                            "请选择小于 110 KB 的样本文件。",
                        )
                    {
                        match res {
                            Ok((name, content)) => {
                                state.debug.batch_format = if name.to_lowercase().ends_with(".csv")
                                {
                                    BatchFormat::Csv
                                } else {
                                    BatchFormat::Jsonl
                                };
                                state.debug.batch_data = content;
                            }
                            Err(err) => file_err = Some(err),
                        }
                    }
                });
                ui.add_space(6.0);
                let hint = match state.debug.batch_format {
                    BatchFormat::Jsonl => r#"{"text":"评论正文","mid":"可选的数字 MID"}"#,
                    BatchFormat::Csv => "text,mid,nickname,signature,video",
                };
                ui.add(
                    egui::TextEdit::multiline(&mut state.debug.batch_data)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY)
                        .hint_text(hint),
                );
                ui.label(body_text(
                    "每批最多 100 条。必填字段为 text，可附 mid、nickname、signature、video、posted 和 history。",
                    12.0,
                    p.text_muted,
                ));
            }

            ui.add_space(12.0);
            let run_label = if busy { "处理中…" } else { "运行本地规则" };
            let can_run = match state.debug.mode {
                DebugMode::Single => !state.debug.sample_text.trim().is_empty(),
                DebugMode::Batch => !state.debug.batch_data.trim().is_empty(),
            };
            if primary_btn(ui, run_label, Some(Icon::Play), !busy && can_run).clicked() {
                run_rules = true;
            }
        });

        // Right: Optional local AI review
        card_frame(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Cpu, 30.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold_text("可选本机 AI 复核", 15.0, p.text_primary));
                    ui.label(body_text(
                        "接入本机 Ollama 或 OpenAI 兼容服务，每次仅提交当前单条评论。",
                        12.0,
                        p.text_muted,
                    ));
                });
            });

            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(10.0);

            let prev_provider_idx = match state.debug.provider {
                ModelProvider::Ollama => 0,
                ModelProvider::OpenAiCompatible => 1,
            };
            let mut provider_idx = prev_provider_idx;
            ui.horizontal(|ui| {
                ui.label(body_text("模型接口", 12.5, p.text_muted));
                egui::ComboBox::from_id_salt("debug_model_provider")
                    .selected_text(model_provider_label(&state.debug.provider))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut provider_idx, 0, "Ollama");
                        ui.selectable_value(&mut provider_idx, 1, "OpenAI 兼容接口");
                    });
            });
            if provider_idx != prev_provider_idx {
                state.debug.provider = if provider_idx == 1 {
                    ModelProvider::OpenAiCompatible
                } else {
                    ModelProvider::Ollama
                };
                state.debug.models.clear();
                state.debug.model.clear();
                refresh_models = Some(false);
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(body_text("本机地址", 12.5, p.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut state.debug.address)
                        .desired_width(230.0)
                        .hint_text("http://127.0.0.1:11434"),
                );
                if secondary_btn(ui, "刷新", Some(Icon::Refresh), !state.debug.model_loading)
                    .clicked()
                {
                    refresh_models = Some(true);
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(body_text("选择模型", 12.5, p.text_muted));
                if !state.debug.models.is_empty() {
                    let prev_model = state.debug.model.clone();
                    egui::ComboBox::from_id_salt("debug_model_select")
                        .selected_text(&state.debug.model)
                        .show_ui(ui, |ui| {
                            for name in &state.debug.models {
                                ui.selectable_value(&mut state.debug.model, name.clone(), name);
                            }
                        });
                    if state.debug.model != prev_model {
                        persist_model_cfg = true;
                    }
                } else {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.debug.model)
                            .desired_width(230.0)
                            .hint_text("已安装的模型名称"),
                    );
                }
            });

            ui.add_space(12.0);
            let can_check = !busy
                && state.debug.mode == DebugMode::Single
                && !state.debug.sample_text.trim().is_empty()
                && !state.debug.model.trim().is_empty();
            if secondary_btn(ui, "用本机模型复核", Some(Icon::Play), can_check).clicked() {
                run_model = true;
            }

            if let Some(err) = &state.debug.model_error {
                ui.add_space(10.0);
                render_notice_box(ui, err, true);
            }
            if let Some(res) = &state.debug.model_result {
                ui.add_space(10.0);
                let text = format!("{}\n{}", annotation_label_text(&res.verdict), res.reason);
                render_notice_box(ui, &text, false);
            }
        });
    });

    // Debug results list
    let results = state.debug.results.clone();
    let total_results = results.len();
    for (idx, res) in results.iter().enumerate() {
        ui.add_space(12.0);
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let default_open = total_results == 1 || idx == 0;
            let header = format!(
                "评论 {} · {}",
                idx + 1,
                detection_class_label(res.evidence.class)
            );
            egui::CollapsingHeader::new(bold_text(header, 14.5, p.text_primary))
                .id_salt(("debug_result", idx))
                .default_open(default_open)
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        code_box(&mut cols[0], "原始评论", &res.input.text);
                        code_box(&mut cols[1], "归一化文本", &res.evidence.normalized);
                    });
                    ui.add_space(8.0);
                    ui.label(bold_text(&res.evidence.reason, 13.5, p.text_primary));
                    let prot = res
                        .protection
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .unwrap_or("无本地已知保护");
                    let elig = if res.eligible {
                        "满足候选证据条件"
                    } else {
                        "未达到候选条件"
                    };
                    ui.label(mono_text(
                        format!("v{} · {prot} · {elig}", res.evidence.version),
                        12.0,
                        p.text_muted,
                    ));
                    if !res.evidence.keywords.is_empty() {
                        ui.label(body_text(
                            format!("命中内容：{}", res.evidence.keywords.join("、")),
                            12.0,
                            p.text_muted,
                        ));
                    }

                    ui.add_space(8.0);
                    egui::CollapsingHeader::new(bold_text(
                        format!(
                            "Cleaner 账号分 {} · 同页原始分 {}",
                            res.evidence.offline.score, res.evidence.offline.raw
                        ),
                        13.0,
                        p.accent_text,
                    ))
                    .id_salt(("debug_signals", idx))
                    .default_open(true)
                    .show(ui, |ui| {
                        for sig in &res.evidence.offline.signals {
                            ui.horizontal(|ui| {
                                let mut line = sig.label.clone();
                                if let Some(hit) = sig.hit.as_deref().filter(|s| !s.is_empty()) {
                                    line.push_str(" · ");
                                    line.push_str(hit);
                                }
                                ui.label(body_text(line, 13.0, p.text_primary));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let sign = if sig.weight > 0 { "+" } else { "" };
                                        render_chip(
                                            ui,
                                            &format!("{sign}{}", sig.weight),
                                            if sig.weight < 0 {
                                                ChipTone::Safe
                                            } else {
                                                ChipTone::Hit
                                            },
                                        );
                                    },
                                );
                            });
                            if let Some(pat) = sig.pattern.as_deref().filter(|s| !s.is_empty()) {
                                ui.label(mono_text(pat, 11.5, p.text_muted));
                            }
                            subtle_divider(ui);
                        }
                    });

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for label in [Label::Ai, Label::Human, Label::Unknown] {
                            if secondary_btn(ui, annotation_label_text(&label), None, !busy)
                                .clicked()
                            {
                                annotate_req = Some((idx, res.input.clone(), label));
                            }
                        }
                        if let Some(saved) = state.debug.annotations.get(&idx) {
                            render_chip(ui, saved, ChipTone::Safe);
                        }
                    });
                });
        });
    }

    if let Some(err) = file_err {
        state.set_error(err);
    }
    if export_annotations {
        state.export_annotations();
    }
    if let Some(rpid) = load_stored_rpid {
        state.load_stored_comment(rpid);
    }
    if run_rules {
        match build_debug_input(&state.debug) {
            Ok(input) => state.run_debug_input(input),
            Err(err) => state.set_error(err),
        }
    }
    if let Some(show_err) = refresh_models {
        state.refresh_local_models(show_err);
    }
    if persist_model_cfg {
        state.persist_local_model_config();
    }
    if run_model {
        state.run_local_model_check();
    }
    if let Some((idx, sample, label)) = annotate_req {
        state.annotate_debug(idx, sample, label);
    }
}

fn build_debug_input(
    debug: &crate::state::DebugViewState,
) -> std::result::Result<DebugInput, String> {
    match debug.mode {
        DebugMode::Batch => Ok(match debug.batch_format {
            BatchFormat::Jsonl => DebugInput::Jsonl(debug.batch_data.clone()),
            BatchFormat::Csv => DebugInput::Csv(debug.batch_data.clone()),
        }),
        DebugMode::Single => {
            let mid = if debug.sample_mid.trim().is_empty() {
                None
            } else {
                match debug.sample_mid.trim().parse::<Mid>() {
                    Ok(v) if v > 0 => Some(v),
                    _ => return Err("账号 MID 无效，请输入正整数。".to_string()),
                }
            };
            let level = if debug.sample_level.trim().is_empty() {
                None
            } else {
                match debug.sample_level.trim().parse::<i32>() {
                    Ok(v) if (0..=6).contains(&v) => Some(v),
                    _ => return Err("账号等级需在 0 至 6 之间。".to_string()),
                }
            };
            let base = debug.sample_loaded.clone();
            Ok(DebugInput::Sample(DetectionSample {
                text: debug.sample_text.clone(),
                nickname: non_empty(&debug.sample_nickname),
                signature: non_empty(&debug.sample_signature),
                mid,
                comment_id: base.as_ref().and_then(|s| s.comment_id),
                video: non_empty(&debug.sample_video),
                posted: base.as_ref().and_then(|s| s.posted),
                history: base.map(|s| s.history).unwrap_or_default(),
                level,
                verify: None,
                vip: None,
                avatar_blue: None,
                is_reply: debug.sample_is_reply,
                is_up: false,
            }))
        }
    }
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn code_box(ui: &mut egui::Ui, title: &str, content: &str) {
    let p = palette(ui.ctx());
    ui.label(bold_text(title, 12.5, p.text_secondary));
    ui.add_space(4.0);
    Frame::new()
        .fill(p.code_bg)
        .stroke(Stroke::new(1.0_f32, p.divider))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut copy = content.to_string();
            ui.add(
                egui::TextEdit::multiline(&mut copy)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .interactive(false),
            );
        });
}
