//! View 2: Video / popular / uploader submissions & dynamics search (`videos`).

use egui_extras::{Column, TableBuilder};

use crate::{
    format::{format_count, format_unix, profile_url, video_url},
    icons::Icon,
    state::{AppState, VideoSource},
    theme::{body_text, bold_text, card_frame, mono_text, palette, table_card_frame},
    views::table_header_cell,
    widgets::{
        chip::{ChipTone, empty_state, render_chip},
        controls::{link_btn, primary_btn, secondary_btn, subtle_divider},
    },
};

pub fn render(ui: &mut egui::Ui, state: &mut AppState) {
    let p = palette(ui.ctx());
    let busy = state.is_busy();

    let mut run_video_search: Option<(String, u32, String)> = None;
    let mut run_dynamics_search: Option<(String, u32)> = None;

    // Combined dual-row search card
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.videos.search_input)
                    .desired_width(380.0)
                    .hint_text("关键词、BV 号、短链或分享文案"),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                run_video_search = Some((state.videos.search_input.clone(), 1, String::new()));
            }
            if primary_btn(ui, "搜索视频", Some(Icon::Search), !busy).clicked() {
                run_video_search = Some((state.videos.search_input.clone(), 1, String::new()));
            }
            if secondary_btn(ui, "热门视频", Some(Icon::Radar), !busy).clicked() {
                state.videos.search_input.clear();
                run_video_search = Some((String::new(), 1, String::new()));
            }
        });

        ui.add_space(10.0);
        subtle_divider(ui);
        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.videos.uploader_input)
                    .desired_width(380.0)
                    .hint_text("UP 主 UID 或个人主页链接"),
            );
            let uploader_trimmed = state.videos.uploader_input.trim().to_string();
            if resp.lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                && !uploader_trimmed.is_empty()
            {
                run_video_search = Some((String::new(), 1, uploader_trimmed.clone()));
            }
            if secondary_btn(
                ui,
                "查找 UP 主投稿",
                Some(Icon::User),
                !busy && !uploader_trimmed.is_empty(),
            )
            .clicked()
            {
                run_video_search = Some((String::new(), 1, uploader_trimmed.clone()));
            }
            if secondary_btn(
                ui,
                "查找 UP 主动态",
                Some(Icon::FileLog),
                !busy && !uploader_trimmed.is_empty(),
            )
            .clicked()
            {
                run_dynamics_search = Some((uploader_trimmed, 1));
            }
        });
    });

    ui.add_space(14.0);

    // Results table card
    let mut enqueue_clicked = false;
    table_card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(20, 14))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let heading = if !state.videos.active_uploader.is_empty() {
                        if state.videos.source == VideoSource::Dynamic {
                            "UP 主动态"
                        } else {
                            "UP 主投稿"
                        }
                    } else if !state.videos.active_query.is_empty() {
                        "搜索结果"
                    } else {
                        "热门视频"
                    };
                    ui.label(bold_text(heading, 15.5, p.text_primary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let count = state.videos.selected_aids.len();
                        if primary_btn(
                            ui,
                            &format!("加入队列（{count}）"),
                            Some(Icon::Plus),
                            !busy && count > 0,
                        )
                        .clicked()
                        {
                            enqueue_clicked = true;
                        }
                    });
                });
            });

        if state.videos.items.is_empty() {
            empty_state(
                ui,
                Icon::Search,
                "暂无视频结果",
                Some("输入关键词、BV 号或点击「热门视频」获取可扫描列表。"),
            );
        } else {
            let page_aids: Vec<i64> = state.videos.items.iter().map(|v| v.aid).collect();
            let mut all_selected = !page_aids.is_empty()
                && page_aids
                    .iter()
                    .all(|aid| state.videos.selected_aids.contains(aid));

            let items = state.videos.items.clone();
            let source = state.videos.source;
            TableBuilder::new(ui)
                .id_salt("videos_table")
                .striped(false)
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::exact(82.0))
                .column(Column::remainder().at_least(280.0))
                .column(Column::initial(155.0).at_least(110.0))
                .column(Column::exact(160.0))
                .column(Column::exact(105.0))
                .header(36.0, |mut header| {
                    header.col(|ui| {
                        let avail = ui.available_rect_before_wrap();
                        ui.painter().rect_filled(avail, 0.0, p.table_head_bg);
                        ui.add_space(12.0);
                        if ui
                            .add_enabled(!busy, egui::Checkbox::new(&mut all_selected, "全选"))
                            .changed()
                        {
                            if all_selected {
                                for aid in &page_aids {
                                    state.videos.selected_aids.insert(*aid);
                                }
                            } else {
                                for aid in &page_aids {
                                    state.videos.selected_aids.remove(aid);
                                }
                            }
                        }
                    });
                    header.col(|ui| table_header_cell(ui, "视频"));
                    header.col(|ui| table_header_cell(ui, "UP 主"));
                    header.col(|ui| table_header_cell(ui, "发布时间"));
                    header.col(|ui| table_header_cell(ui, "参考评论数"));
                })
                .body(|mut body| {
                    for v in &items {
                        body.row(60.0, |mut row| {
                            row.col(|ui| {
                                ui.add_space(12.0);
                                let mut checked = state.videos.selected_aids.contains(&v.aid);
                                if ui
                                    .add_enabled(!busy, egui::Checkbox::without_text(&mut checked))
                                    .changed()
                                {
                                    if checked {
                                        state.videos.selected_aids.insert(v.aid);
                                    } else {
                                        state.videos.selected_aids.remove(&v.aid);
                                    }
                                }
                            });
                            row.col(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    if link_btn(ui, &v.title, Some(Icon::ExternalLink)).clicked() {
                                        let _ = open::that_detached(video_url(
                                            &v.bvid_or_dynamic_label,
                                        ));
                                    }
                                    ui.horizontal(|ui| {
                                        let mut meta = v.bvid_or_dynamic_label.clone();
                                        if source == VideoSource::Videos {
                                            meta.push_str(&format!(" · av{}", v.aid));
                                        }
                                        ui.label(mono_text(meta, 11.5, p.text_muted));
                                        if v.scanned {
                                            render_chip(ui, "已扫描", ChipTone::Safe);
                                        }
                                    });
                                });
                            });
                            row.col(|ui| {
                                let label = v
                                    .uploader
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| {
                                        if v.mid > 0 {
                                            v.mid.to_string()
                                        } else {
                                            "—".to_string()
                                        }
                                    });
                                if v.mid > 0 {
                                    if link_btn(ui, &label, None).clicked() {
                                        let _ = open::that_detached(profile_url(v.mid));
                                    }
                                } else {
                                    ui.label(body_text(label, 13.0, p.text_muted));
                                }
                            });
                            row.col(|ui| {
                                ui.label(mono_text(format_unix(v.published), 12.0, p.text_muted));
                            });
                            row.col(|ui| {
                                let txt = if v.expected > 0 {
                                    format_count(v.expected)
                                } else {
                                    "—".to_string()
                                };
                                ui.label(mono_text(txt, 13.0, p.text_primary));
                            });
                        });
                    }
                });
        }

        subtle_divider(ui);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(20, 12))
            .show(ui, |ui| {
                let page = state.videos.page;
                let total_pages = state.videos.total_pages;
                let is_dynamic = state.videos.source == VideoSource::Dynamic;
                let can_next = if is_dynamic {
                    state.videos.next_dynamic.is_some()
                } else {
                    page < total_pages
                };
                ui.horizontal(|ui| {
                    let page_text = if !is_dynamic
                        && (!state.videos.active_query.is_empty()
                            || !state.videos.active_uploader.is_empty())
                    {
                        format!("第 {page} / {total_pages} 页")
                    } else {
                        format!("第 {page} 页")
                    };
                    ui.label(body_text(page_text, 12.5, p.text_muted));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_btn(ui, "下一页", Some(Icon::ArrowRight), !busy && can_next)
                            .clicked()
                        {
                            if is_dynamic {
                                run_dynamics_search =
                                    Some((state.videos.active_uploader.clone(), page + 1));
                            } else {
                                run_video_search = Some((
                                    state.videos.active_query.clone(),
                                    page + 1,
                                    state.videos.active_uploader.clone(),
                                ));
                            }
                        }
                        if secondary_btn(ui, "上一页", Some(Icon::ArrowLeft), !busy && page > 1)
                            .clicked()
                        {
                            if is_dynamic {
                                run_dynamics_search =
                                    Some((state.videos.active_uploader.clone(), page - 1));
                            } else {
                                run_video_search = Some((
                                    state.videos.active_query.clone(),
                                    page - 1,
                                    state.videos.active_uploader.clone(),
                                ));
                            }
                        }
                    });
                });
            });
    });

    if let Some((q, p_num, u)) = run_video_search {
        state.search_videos(q, p_num, u);
    } else if let Some((u, p_num)) = run_dynamics_search {
        state.search_dynamics(u, p_num);
    } else if enqueue_clicked {
        state.enqueue_selected_videos();
    }
}
