//! Windows system tray integration with graceful fallback when no desktop session exists.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    PauseAllScans,
    QuitApp,
}

#[cfg(windows)]
mod platform {
    use std::sync::mpsc;

    use tray_icon::{
        MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuId, MenuItem},
    };

    use super::TrayAction;
    use crate::assets::build_app_icon_rgba;

    pub struct TrayController {
        _tray: TrayIcon,
        rx: mpsc::Receiver<TrayAction>,
    }

    impl TrayController {
        pub fn try_new(repaint_ctx: egui::Context) -> Option<Self> {
            let show_item = MenuItem::new("显示主窗口", true, None);
            let pause_item = MenuItem::new("暂停全部扫描", true, None);
            let quit_item = MenuItem::new("安全保存并退出", true, None);

            let show_id = show_item.id().clone();
            let pause_id = pause_item.id().clone();
            let quit_id = quit_item.id().clone();

            let menu = Menu::new();
            if menu.append_items(&[&show_item, &pause_item, &quit_item]).is_err() {
                return None;
            }

            let (rgba, w, h) = build_app_icon_rgba();
            let icon = tray_icon::Icon::from_rgba(rgba, w, h).ok()?;

            let tray = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("BiliGuard — 评论管理工作台")
                .with_icon(icon)
                .build()
                .ok()?;

            let (tx, rx) = mpsc::channel();
            spawn_tray_listeners(show_id, pause_id, quit_id, tx, repaint_ctx);

            Some(Self { _tray: tray, rx })
        }

        pub fn poll_actions(&self) -> Vec<TrayAction> {
            let mut actions = Vec::new();
            while let Ok(act) = self.rx.try_recv() {
                actions.push(act);
            }
            actions
        }
    }

    fn spawn_tray_listeners(
        show_id: MenuId,
        pause_id: MenuId,
        quit_id: MenuId,
        tx: mpsc::Sender<TrayAction>,
        repaint_ctx: egui::Context,
    ) {
        let tx_menu = tx.clone();
        let ctx_menu = repaint_ctx.clone();
        std::thread::Builder::new()
            .name("biliguard-tray-menu".to_string())
            .spawn(move || {
                let menu_rx = MenuEvent::receiver();
                while let Ok(event) = menu_rx.recv() {
                    let action = if event.id == show_id {
                        Some(TrayAction::ShowWindow)
                    } else if event.id == pause_id {
                        Some(TrayAction::PauseAllScans)
                    } else if event.id == quit_id {
                        Some(TrayAction::QuitApp)
                    } else {
                        None
                    };
                    if let Some(action) = action {
                        if tx_menu.send(action).is_err() {
                            break;
                        }
                        ctx_menu.request_repaint();
                    }
                }
            })
            .ok();

        std::thread::Builder::new()
            .name("biliguard-tray-icon".to_string())
            .spawn(move || {
                let icon_rx = TrayIconEvent::receiver();
                while let Ok(event) = icon_rx.recv() {
                    let should_show = matches!(
                        event,
                        TrayIconEvent::DoubleClick {
                            button: MouseButton::Left,
                            ..
                        } | TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    );
                    if should_show {
                        if tx.send(TrayAction::ShowWindow).is_err() {
                            break;
                        }
                        repaint_ctx.request_repaint();
                    }
                }
            })
            .ok();
    }
}

#[cfg(not(windows))]
mod platform {
    use super::TrayAction;

    pub struct TrayController;

    impl TrayController {
        pub fn try_new(_repaint_ctx: egui::Context) -> Option<Self> {
            None
        }

        pub fn poll_actions(&self) -> Vec<TrayAction> {
            Vec::new()
        }
    }
}

pub use platform::TrayController;
