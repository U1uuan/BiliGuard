//! View 10: Detection rules configuration & historical recheck (`rules`, original `EnginePanel.svelte`).

use biliguard_contract::*;

use crate::{
    format::{detection_class_label, recheck_status_label},
    icons::Icon,
    state::{AppState, RecheckModeDraft},
    theme::{body_text, bold_text, card_frame, inset_frame, mono_text, palette},
    widgets::{
        chip::{ChipTone, render_chip, render_chip_with_dot},
        controls::{
            count_pill, danger_btn, icon_badge, link_btn, primary_btn, secondary_btn,
            subtle_divider, toggle_switch,
        },
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();
    let mut save_config: Option<RuleConfig> = None;
    let mut open_licenses = false;
    let mut begin_recheck = false;
    let mut apply_recheck_id: Option<RunId> = None;
    let mut load_recheck_offset: Option<Count> = None;

    // Top 2-column row: Left = Core Rule Engine Config, Right = Historical Comments Recheck
    ui.columns(2, |cols| {
        // Left: Cleaner offline rules core parameters
        card_frame(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(260.0);

            if let (Some(engine), Some(draft)) =
                (state.rules.engine.clone(), state.rules.draft_config.as_mut())
            {
                ui.horizontal(|ui| {
                    icon_badge(ui, Icon::Sliders, 32.0, p.accent_text, p.accent_soft);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(bold_text("dafeiyu-cleaner 离线规则", 15.5, p.text_primary));
                            render_chip(ui, &format!("v{}", engine.version), ChipTone::Accent);
                        });
                        ui.label(body_text(
                            format!(
                                "当前生效阈值 {} 分 · 共 {} 条内置规则",
                                engine.threshold,
                                engine.rules.len()
                            ),
                            12.0,
                            p.text_muted,
                        ));
                    });
                });

                ui.add_space(12.0);
                subtle_divider(ui);
                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    ui.label(bold_text("候选判定阈值（25~99）", 13.5, p.text_primary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::DragValue::new(&mut draft.threshold)
                                .range(25..=99)
                                .suffix(" 分"),
                        );
                    });
                });

                ui.add_space(10.0);
                toggle_switch(ui, &mut draft.avatar, "后台采集头像蓝色特征", true);
                ui.add_space(6.0);
                toggle_switch(
                    ui,
                    &mut draft.fingerprints,
                    "使用跨视频重复评论作为辅助证据",
                    true,
                );

                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    let short_commit: String = engine.commit.chars().take(7).collect();
                    if link_btn(
                        ui,
                        &format!("原版规则源码 · {short_commit}"),
                        Some(Icon::ExternalLink),
                    )
                    .clicked()
                    {
                        let _ = open::that_detached(&engine.source);
                    }
                    ui.add_space(8.0);
                    if link_btn(ui, "第三方开源许可", Some(Icon::FileLog)).clicked() {
                        open_licenses = true;
                    }
                });

                ui.add_space(14.0);
                if primary_btn(ui, "保存检测规则", Some(Icon::CheckCircle), !busy).clicked() {
                    save_config = Some(draft.clone());
                }
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(body_text("正在加载 Cleaner 规则配置…", 13.5, p.text_muted));
                });
            }
        });

        // Right: Historical comments recheck
        card_frame(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(260.0);

            ui.horizontal(|ui| {
                icon_badge(ui, Icon::Refresh, 32.0, p.accent_text, p.accent_soft);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold_text("历史评论重新检测", 15.5, p.text_primary));
                    ui.label(body_text(
                        "调整规则后生成复查预览并应用，按新规则重算历史判定。",
                        12.0,
                        p.text_muted,
                    ));
                });
            });

            ui.add_space(12.0);
            subtle_divider(ui);
            ui.add_space(12.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(body_text("视频 BV/AV", 12.5, p.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut state.rules.recheck_video)
                        .desired_width(155.0)
                        .hint_text("留空=全部视频"),
                );
                ui.label(body_text("账号 MID", 12.5, p.text_muted));
                ui.add(
                    egui::TextEdit::singleline(&mut state.rules.recheck_mid)
                        .desired_width(135.0)
                        .hint_text("留空=全部账号"),
                );
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(body_text("旧判定范围", 12.5, p.text_muted));
                let mode_text = match state.rules.recheck_mode {
                    RecheckModeDraft::All => "全部判定",
                    RecheckModeDraft::Missed => "未命中或弱特征",
                    RecheckModeDraft::Uncertain => "待判定",
                };
                egui::ComboBox::from_id_salt("recheck_mode")
                    .selected_text(mode_text)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.rules.recheck_mode,
                            RecheckModeDraft::All,
                            "全部判定",
                        );
                        ui.selectable_value(
                            &mut state.rules.recheck_mode,
                            RecheckModeDraft::Missed,
                            "未命中或弱特征",
                        );
                        ui.selectable_value(
                            &mut state.rules.recheck_mode,
                            RecheckModeDraft::Uncertain,
                            "待判定",
                        );
                    });
            });

            ui.add_space(12.0);
            let recheck = state.rules.recheck.clone();
            let is_running = recheck
                .as_ref()
                .is_some_and(|r| r.run.status == RecheckStatus::Running);

            ui.horizontal_wrapped(|ui| {
                if primary_btn(
                    ui,
                    "生成本地复查预览",
                    Some(Icon::Play),
                    !busy && !is_running,
                )
                .clicked()
                {
                    begin_recheck = true;
                }
                if is_running {
                    ui.spinner();
                    ui.label(body_text("后台正在复查，可以离开此页面。", 12.5, p.text_muted));
                }
                if let Some(rc) = &recheck {
                    if rc.run.status == RecheckStatus::Ready
                        && secondary_btn(ui, "应用到本地判定", Some(Icon::CheckCircle), !busy)
                            .clicked()
                    {
                        apply_recheck_id = Some(rc.run.id);
                    }
                    if rc.run.status == RecheckStatus::Failed {
                        render_chip(ui, "复查失败", ChipTone::Danger);
                    }
                }
            });

            if let Some(rc) = &recheck {
                ui.add_space(10.0);
                inset_frame(p).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let tone = match rc.run.status {
                            RecheckStatus::Applied | RecheckStatus::Ready => ChipTone::Safe,
                            RecheckStatus::Running => ChipTone::Accent,
                            RecheckStatus::Failed => ChipTone::Danger,
                            RecheckStatus::Superseded => ChipTone::Neutral,
                        };
                        render_chip_with_dot(
                            ui,
                            recheck_status_label(rc.run.status),
                            tone,
                            rc.run.status == RecheckStatus::Running,
                        );
                        ui.label(mono_text(
                            format!(
                                "v{} · 已检 {} 条 · 变化 {} 条",
                                rc.run.version, rc.run.processed, rc.run.changed
                            ),
                            12.0,
                            p.text_secondary,
                        ));
                    });
                    if matches!(rc.run.status, RecheckStatus::Ready | RecheckStatus::Applied) {
                        ui.add_space(4.0);
                        ui.label(body_text(
                            format!("新增候选证据 {} 条 · 移除候选证据 {} 条", rc.added, rc.removed),
                            12.0,
                            p.text_muted,
                        ));
                    }
                });
            }
        });
    });

    // Recheck diff list card (if any changes exist)
    if let Some(rc) = state.rules.recheck.clone()
        && !rc.changes.is_empty()
    {
        ui.add_space(14.0);
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(bold_text("复查差异预览", 15.0, p.text_primary));
                if rc.total_differences > 50 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_btn(
                            ui,
                            "下一页",
                            Some(Icon::ArrowRight),
                            !busy && rc.offset + 50 < rc.total_differences,
                        )
                        .clicked()
                        {
                            load_recheck_offset = Some(rc.offset + 50);
                        }
                        if secondary_btn(
                            ui,
                            "上一页",
                            Some(Icon::ArrowLeft),
                            !busy && rc.offset > 0,
                        )
                        .clicked()
                        {
                            load_recheck_offset = Some(rc.offset.saturating_sub(50));
                        }
                    });
                }
            });
            ui.add_space(8.0);
            egui::ScrollArea::vertical()
                .id_salt("recheck_diff_scroll")
                .max_height(260.0)
                .show(ui, |ui| {
                    for diff in &rc.changes {
                        let prev = diff
                            .previous
                            .map(detection_class_label)
                            .unwrap_or("无旧判定");
                        let next = detection_class_label(diff.class);
                        ui.horizontal(|ui| {
                            ui.label(mono_text(format!("RPID {}", diff.rpid), 12.0, p.text_muted));
                            render_chip(ui, &format!("{prev} -> {next}"), ChipTone::Hit);
                        });
                        ui.label(body_text(&diff.reason, 12.5, p.text_secondary));
                        subtle_divider(ui);
                    }
                });
        });
    }

    // Section 2: Built-in 53 rules & Custom 20 rules
    if let (Some(engine), Some(draft)) =
        (state.rules.engine.clone(), state.rules.draft_config.as_mut())
    {
        ui.add_space(14.0);

        // Built-in 53 rules card
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let enabled_count = engine
                .rules
                .iter()
                .filter(|r| !draft.disabled.contains(&r.id))
                .count();
            ui.horizontal(|ui| {
                ui.label(bold_text("原版内置规则明细", 15.5, p.text_primary));
                count_pill(
                    ui,
                    &format!("已启用 {enabled_count} / {}", engine.rules.len()),
                    p,
                );
            });
            ui.add_space(8.0);
            egui::CollapsingHeader::new(body_text(
                "展开管理全部 53 条原版规则与权重",
                13.0,
                p.text_secondary,
            ))
            .id_salt("engine_builtin_rules")
            .default_open(true)
            .show(ui, |ui| {
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("engine_builtin_scroll")
                    .max_height(340.0)
                    .show(ui, |ui| {
                        for (idx, rule) in engine.rules.iter().enumerate() {
                            if idx > 0 {
                                subtle_divider(ui);
                            }
                            ui.add_space(4.0);
                            let mut enabled = !draft.disabled.contains(&rule.id);
                            ui.horizontal(|ui| {
                                if toggle_switch(ui, &mut enabled, &rule.label, true).changed() {
                                    if enabled {
                                        draft.disabled.retain(|id| id != &rule.id);
                                    } else if !draft.disabled.contains(&rule.id) {
                                        draft.disabled.push(rule.id.clone());
                                    }
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let sign = if rule.weight > 0 { "+" } else { "" };
                                        render_chip(
                                            ui,
                                            &format!("{sign}{} 分", rule.weight),
                                            if rule.weight < 0 {
                                                ChipTone::Safe
                                            } else if rule.weight >= 25 {
                                                ChipTone::Hit
                                            } else {
                                                ChipTone::Neutral
                                            },
                                        );
                                    },
                                );
                            });
                            if !rule.pattern.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.add_space(46.0);
                                    ui.label(mono_text(&rule.pattern, 11.5, p.text_muted));
                                });
                            }
                            ui.add_space(4.0);
                        }
                    });
            });
        });

        ui.add_space(14.0);

        // Custom rules card (max 20)
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(bold_text("自定义关键词与正则规则", 15.5, p.text_primary));
                count_pill(
                    ui,
                    &format!("{} / {}", draft.custom.len(), MAX_CUSTOM_RULES),
                    p,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_btn(
                        ui,
                        "添加自定义规则",
                        Some(Icon::Plus),
                        draft.custom.len() < MAX_CUSTOM_RULES,
                    )
                    .clicked()
                    {
                        draft.custom.push(CustomRule {
                            name: String::new(),
                            pattern: String::new(),
                            kind: CustomRuleKind::Keyword,
                            weight: 8,
                        });
                    }
                });
            });

            if !draft.custom.is_empty() {
                ui.add_space(10.0);
                let mut remove_idx: Option<usize> = None;
                for (idx, rule) in draft.custom.iter_mut().enumerate() {
                    if idx > 0 {
                        subtle_divider(ui);
                    }
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(body_text("名称", 12.5, p.text_muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut rule.name)
                                .desired_width(140.0)
                                .char_limit(100),
                        );
                        let mut is_regex = matches!(rule.kind, CustomRuleKind::Regex);
                        egui::ComboBox::from_id_salt(("custom_rule_kind", idx))
                            .selected_text(if is_regex { "正则表达式" } else { "关键词" })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut is_regex, false, "关键词");
                                ui.selectable_value(&mut is_regex, true, "正则表达式（RE2 风格）");
                            });
                        rule.kind = if is_regex {
                            CustomRuleKind::Regex
                        } else {
                            CustomRuleKind::Keyword
                        };
                        ui.label(body_text("匹配内容", 12.5, p.text_muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut rule.pattern)
                                .desired_width(230.0)
                                .char_limit(400),
                        );
                        ui.label(body_text("分值", 12.5, p.text_muted));
                        ui.add(egui::DragValue::new(&mut rule.weight).range(-25..=25));
                        if danger_btn(ui, "删除", Some(Icon::Trash), true).clicked() {
                            remove_idx = Some(idx);
                        }
                    });
                    ui.add_space(6.0);
                }
                if let Some(idx) = remove_idx {
                    draft.custom.remove(idx);
                }
            } else {
                ui.add_space(6.0);
                ui.label(body_text(
                    "尚未添加自定义规则。点击右上角「添加自定义规则」补充关键词或 RE2 正则加减分。",
                    12.5,
                    p.text_muted,
                ));
            }
        });
    }

    if open_licenses {
        state.modal.license_viewer_open = true;
    }
    if let Some(cfg) = save_config {
        state.save_engine(cfg);
    }
    if begin_recheck {
        state.begin_recheck();
    }
    if let Some(run_id) = apply_recheck_id {
        state.apply_recheck(run_id);
    }
    if let Some(offset) = load_recheck_offset {
        state.load_recheck(offset);
    }
}
