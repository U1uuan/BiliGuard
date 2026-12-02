//! Main `eframe::App` shell for BiliGuard v2:
//! Deep-teal vector-icon sidebar with Light/Dark theme switch, crisp topbar,
//! 14-view router, optional `BILIGUARD_INITIAL_VIEW` env support, tray & window close lifecycle.

use std::sync::Arc;

use biliguard_contract::{BulkScanOp, Handle};
use egui::{
    CornerRadius, Frame, Margin, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2,
    ViewportCommand,
};

use crate::{
    assets::{AvatarCache, paint_brand_shield},
    icons::{Icon, paint_icon},
    state::{AppState, NAV_GROUPS, Route},
    theme::{
        ThemeMode, apply_theme, body_text, bold_font, bold_text, install_fonts, palette,
        regular_font,
    },
    tray::{TrayAction, TrayController},
    views,
    widgets::{
        banner::render_global_banners,
        confirm_modal::render_modals,
        controls::{icon_only_btn, primary_btn},
        user_cell::render_avatar,
    },
};

pub struct BiliGuardApp {
    state: AppState,
    theme_mode: ThemeMode,
    avatars: AvatarCache,
    qr_texture: Option<TextureHandle>,
    tray: Option<TrayController>,
    _owned_runtime: Option<tokio::runtime::Runtime>,
    screenshot_out: Option<std::path::PathBuf>,
    screenshot_frames: u32,
    screenshot_requested: bool,
}

impl BiliGuardApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        handle: Handle,
        runtime: tokio::runtime::Handle,
        owned_runtime: Option<tokio::runtime::Runtime>,
    ) -> Self {
        let font_report = install_fonts(&cc.egui_ctx);
        tracing::info!(
            loaded_fonts = ?font_report.loaded_paths,
            bold_loaded = font_report.bold_loaded,
            mono_loaded = font_report.mono_loaded,
            "BiliGuard v2 native UI typography initialized"
        );

        let theme_mode = ThemeMode::from_env();
        apply_theme(&cc.egui_ctx, theme_mode);

        let repaint_ctx = cc.egui_ctx.clone();
        let repaint = Arc::new(move || repaint_ctx.request_repaint());

        let mut state = AppState::new(handle, runtime, repaint);
        state.start_subscriptions();

        if let Ok(view_key) = std::env::var("BILIGUARD_INITIAL_VIEW")
            && let Some(route) = Route::from_env_key(&view_key)
            && route != Route::Home
        {
            state.navigate_simple(route);
        }

        let tray = TrayController::try_new(cc.egui_ctx.clone());
        if tray.is_none() {
            tracing::warn!("System tray unavailable; running without tray icon");
        }

        let screenshot_out = std::env::var("BILIGUARD_SCREENSHOT_OUT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from);

        Self {
            state,
            theme_mode,
            avatars: AvatarCache::new(256),
            qr_texture: None,
            tray,
            _owned_runtime: owned_runtime,
            screenshot_out,
            screenshot_frames: 0,
            screenshot_requested: false,
        }
    }

    fn handle_tray_actions(&mut self, ctx: &egui::Context) {
        let Some(tray) = &self.tray else {
            return;
        };
        for action in tray.poll_actions() {
            match action {
                TrayAction::ShowWindow => {
                    self.state.minimized_to_tray = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayAction::PauseAllScans => {
                    self.state.bulk_scans(BulkScanOp::Pause);
                }
                TrayAction::QuitApp => {
                    self.state.minimized_to_tray = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    self.state.initiate_shutdown();
                }
            }
        }
    }

    fn handle_window_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if self.state.should_close_window {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        if self.state.modal.shutdown.active {
            return;
        }
        if self.state.has_active_background_work() {
            self.state.modal.close_prompt_open = true;
        } else {
            self.state.initiate_shutdown();
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        let p = palette(ctx);
        let current_route = self.state.route();
        let mut clicked_route: Option<Route> = None;
        let mut toggle_theme = false;

        egui::SidePanel::left("biliguard_sidebar")
            .resizable(false)
            .exact_width(228.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(1.0_f32, p.sidebar_border))
                    .inner_margin(Margin {
                        left: 14,
                        right: 14,
                        top: 20,
                        bottom: 14,
                    }),
            )
            .show(ctx, |ui| {
                // Brand Header
                let brand_resp = ui
                    .horizontal(|ui| {
                        paint_brand_shield(ui, Vec2::new(34.0, 36.0));
                        ui.add_space(6.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(bold_text("BiliGuard", 18.0, p.sidebar_text));
                            ui.label(body_text("评论管理工作台", 11.5, p.sidebar_subtext));
                        });
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if brand_resp.clicked() {
                    clicked_route = Some(Route::Home);
                }

                ui.add_space(18.0);

                // Navigation groups with vector icons & active indicator bar
                egui::ScrollArea::vertical()
                    .id_salt("sidebar_nav_scroll")
                    .auto_shrink([false, false])
                    .max_height((ui.available_height() - 56.0).max(120.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        for (g_idx, group) in NAV_GROUPS.iter().enumerate() {
                            if g_idx > 0 {
                                ui.add_space(12.0);
                            }
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(bold_text(group.label, 11.0, p.sidebar_section));
                            });
                            ui.add_space(3.0);

                            for &(route, label, icon) in group.items {
                                let active = current_route == route;
                                let width = ui.available_width();
                                let (rect, mut resp) =
                                    ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
                                if resp.hovered() {
                                    resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                }

                                if ui.is_rect_visible(rect) {
                                    let painter = ui.painter();
                                    let hovered = resp.hovered();
                                    if active {
                                        painter.rect_filled(
                                            rect,
                                            CornerRadius::same(9),
                                            p.sidebar_active_bg,
                                        );
                                        painter.rect_stroke(
                                            rect,
                                            CornerRadius::same(9),
                                            Stroke::new(1.0_f32, p.sidebar_active_border),
                                            egui::StrokeKind::Inside,
                                        );
                                        // Glowing left indicator bar
                                        let bar_rect = Rect::from_min_size(
                                            Pos2::new(rect.left() + 1.0, rect.top() + 7.0),
                                            Vec2::new(3.0, rect.height() - 14.0),
                                        );
                                        painter.rect_filled(
                                            bar_rect,
                                            CornerRadius::same(2),
                                            p.sidebar_active_bar,
                                        );
                                    } else if hovered {
                                        painter.rect_filled(
                                            rect,
                                            CornerRadius::same(9),
                                            p.sidebar_item_hover,
                                        );
                                    }

                                    let fg = if active {
                                        p.sidebar_active_text
                                    } else if hovered {
                                        p.sidebar_text
                                    } else {
                                        p.sidebar_item
                                    };
                                    let icon_rect = Rect::from_center_size(
                                        Pos2::new(rect.left() + 20.0, rect.center().y),
                                        Vec2::splat(16.0),
                                    );
                                    paint_icon(painter, icon_rect, icon, fg, 1.55);

                                    let font = if active {
                                        bold_font(13.5)
                                    } else {
                                        regular_font(13.5)
                                    };
                                    let galley =
                                        painter.layout_no_wrap(label.to_string(), font, fg);
                                    let text_pos = Pos2::new(
                                        rect.left() + 36.0,
                                        rect.center().y - galley.size().y * 0.5,
                                    );
                                    painter.galley(text_pos, galley, fg);
                                }

                                if resp.clicked() {
                                    clicked_route = Some(route);
                                }
                            }
                        }
                    });

                // Sidebar footer: Local status + Light/Dark theme switch
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.horizontal(|ui| {
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.5, p.sidebar_dot);
                        ui.label(body_text("纯本地桌面模式", 11.5, p.sidebar_subtext));

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let is_dark = self.theme_mode == ThemeMode::Dark;
                            let theme_icon = if is_dark { Icon::Sun } else { Icon::Moon };
                            let tip = if is_dark {
                                "切换为浅色主题"
                            } else {
                                "切换为深色主题"
                            };
                            let (btn_rect, mut btn_resp) =
                                ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                            if btn_resp.hovered() {
                                btn_resp = btn_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                            }
                            if ui.is_rect_visible(btn_rect) {
                                let bg = if btn_resp.hovered() {
                                    p.sidebar_active_bg
                                } else {
                                    p.sidebar_item_hover
                                };
                                ui.painter()
                                    .rect_filled(btn_rect, CornerRadius::same(7), bg);
                                let ic_rect =
                                    Rect::from_center_size(btn_rect.center(), Vec2::splat(15.0));
                                paint_icon(
                                    ui.painter(),
                                    ic_rect,
                                    theme_icon,
                                    p.sidebar_active_text,
                                    1.55,
                                );
                            }
                            if btn_resp.on_hover_text(tip).clicked() {
                                toggle_theme = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let sep = ui.available_rect_before_wrap();
                    ui.painter().line_segment(
                        [
                            Pos2::new(sep.left(), sep.bottom()),
                            Pos2::new(sep.right(), sep.bottom()),
                        ],
                        Stroke::new(1.0_f32, p.sidebar_divider),
                    );
                });
            });

        if let Some(route) = clicked_route {
            self.state.navigate_simple(route);
        }
        if toggle_theme {
            self.theme_mode = self.theme_mode.toggled();
            apply_theme(ctx, self.theme_mode);
        }
    }

    fn render_topbar(&mut self, ctx: &egui::Context) {
        let p = palette(ctx);
        let route = self.state.route();
        let dash = self.state.dashboard.clone();
        let mut goto_login = false;
        let mut go_back = false;
        let mut go_forward = false;

        egui::TopBottomPanel::top("biliguard_topbar")
            .exact_height(56.0)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.topbar_bg)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(24, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if icon_only_btn(
                        ui,
                        Icon::ArrowLeft,
                        30.0,
                        self.state.history.can_go_back(),
                        "后退",
                    )
                    .clicked()
                    {
                        go_back = true;
                    }
                    if icon_only_btn(
                        ui,
                        Icon::ArrowRight,
                        30.0,
                        self.state.history.can_go_forward(),
                        "前进",
                    )
                    .clicked()
                    {
                        go_forward = true;
                    }

                    ui.add_space(6.0);
                    ui.label(body_text(route.group_label(), 13.0, p.text_muted));
                    ui.label(body_text("/", 13.0, p.text_subtle));
                    ui.label(bold_text(route.title(), 13.5, p.text_primary));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let logged = dash
                            .as_ref()
                            .is_some_and(|d| d.account.logged && !d.account.expired);
                        let expired = dash.as_ref().is_some_and(|d| d.account.expired);
                        let face = dash
                            .as_ref()
                            .filter(|d| d.account.logged && !d.account.expired)
                            .map(|d| d.account.face.as_str())
                            .unwrap_or("");
                        let account_label = if logged {
                            dash.as_ref()
                                .map(|d| d.account.name.as_str())
                                .unwrap_or("已登录")
                        } else if expired {
                            "登录已失效"
                        } else {
                            "登录 B 站"
                        };

                        let pill = Frame::new()
                            .fill(p.surface_subtle)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .corner_radius(CornerRadius::same(18))
                            .inner_margin(Margin {
                                left: 6,
                                right: 12,
                                top: 4,
                                bottom: 4,
                            })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    render_avatar(
                                        ui,
                                        face,
                                        if logged { account_label } else { "B" },
                                        26.0,
                                        &self.state,
                                        &mut self.avatars,
                                    );
                                    ui.label(bold_text(account_label, 13.0, p.text_primary));
                                    let dot_color = if logged {
                                        p.chip_safe_fg
                                    } else if expired {
                                        p.danger
                                    } else {
                                        p.text_subtle
                                    };
                                    let (dot_r, _) =
                                        ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                                    ui.painter().circle_filled(dot_r.center(), 3.0, dot_color);
                                });
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if pill.clicked() {
                            goto_login = true;
                        }
                    });
                });
            });

        if go_back {
            self.state.go_back();
        }
        if go_forward {
            self.state.go_forward();
        }
        if goto_login {
            self.state.navigate_simple(Route::Login);
        }
    }

    fn render_main_content(&mut self, ctx: &egui::Context) {
        let p = palette(ctx);
        let route = self.state.route();

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(p.canvas)
                    .inner_margin(Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("main_content_scroll", route))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().min(1560.0));

                        // Page header
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                ui.label(bold_text(route.title(), 23.0, p.text_primary));
                                ui.label(body_text(route.description(), 13.0, p.text_muted));
                            });
                            if route == Route::Home {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if primary_btn(ui, "搜索视频", Some(Icon::Search), true)
                                            .clicked()
                                        {
                                            self.state.navigate_simple(Route::Videos);
                                        }
                                    },
                                );
                            }
                        });

                        ui.add_space(14.0);
                        render_global_banners(ui, &mut self.state);

                        match route {
                            Route::Home => views::home::render(ui, &mut self.state),
                            Route::Videos => views::videos::render(ui, &mut self.state),
                            Route::Scans => views::scans::render(ui, &mut self.state),
                            Route::Detections => views::detections::render(ui, &mut self.state),
                            Route::Candidates => {
                                views::candidates::render(ui, &mut self.state, &mut self.avatars)
                            }
                            Route::Blacklist => {
                                views::blacklist::render(ui, &mut self.state, &mut self.avatars)
                            }
                            Route::Follow => {
                                views::follow::render(ui, &mut self.state, &mut self.avatars)
                            }
                            Route::ManualWhitelist => views::manual_whitelist::render(
                                ui,
                                &mut self.state,
                                &mut self.avatars,
                            ),
                            Route::Protection => {
                                views::protection::render(ui, &mut self.state, &mut self.avatars)
                            }
                            Route::Rules => views::rules::render(ui, &mut self.state),
                            Route::Debug => views::debug::render(ui, &mut self.state),
                            Route::Login => {
                                views::login::render(ui, &mut self.state, &mut self.qr_texture)
                            }
                            Route::Logs => views::logs::render(ui, &mut self.state),
                            Route::Settings => views::settings::render(ui, &mut self.state),
                        }

                        ui.add_space(28.0);
                    });
            });
    }
}

impl eframe::App for BiliGuardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_tray_actions(ctx);
        self.handle_window_close_request(ctx);
        self.state.drain_messages();
        self.avatars.poll_uploads(ctx);

        if self.state.should_close_window {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        self.render_sidebar(ctx);
        self.render_topbar(ctx);
        self.render_main_content(ctx);
        render_modals(ctx, &mut self.state);
        self.handle_auto_screenshot(ctx);
    }
}

impl BiliGuardApp {
    /// Optional read-only screenshot capture triggered only when `BILIGUARD_SCREENSHOT_OUT` is set.
    fn handle_auto_screenshot(&mut self, ctx: &egui::Context) {
        let Some(out_path) = self.screenshot_out.clone() else {
            return;
        };

        let captured = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });

        if let Some(img) = captured {
            let [w, h] = img.size;
            let bytes = img.as_raw();
            if let Some(parent) = out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(err) = image::save_buffer(
                &out_path,
                bytes,
                w as u32,
                h as u32,
                image::ColorType::Rgba8,
            ) {
                tracing::error!(?err, path = %out_path.display(), "failed to save UI screenshot");
            }
            self.screenshot_out = None;
            self.state.initiate_shutdown();
            return;
        }

        if self.screenshot_requested {
            ctx.request_repaint();
            return;
        }

        let data_ready = self.state.dashboard.is_some()
            && match self.state.route() {
                Route::Rules => self.state.rules.engine.is_some(),
                Route::Detections => !self.state.is_busy(),
                _ => true,
            };

        if data_ready {
            self.screenshot_frames += 1;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));

        if self.screenshot_frames >= 12 {
            self.screenshot_requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
    }
}
