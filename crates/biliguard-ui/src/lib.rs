//! Pure Rust native desktop frontend for BiliGuard (eframe / egui).

pub mod app;
pub mod assets;
pub mod format;
pub mod icons;
pub mod state;
pub mod theme;
pub mod tray;
pub mod views;
pub mod widgets;

use biliguard_contract::Handle;

use crate::{app::BiliGuardApp, assets::build_app_icon_rgba};

pub const APP_WINDOW_TITLE: &str = "BiliGuard — 评论管理工作台";

/// Recommended default `eframe::NativeOptions` for the desktop workbench:
/// 1380x880 initial size, 1080x720 minimum size, custom shield window icon.
pub fn default_native_options() -> eframe::NativeOptions {
    let (rgba, width, height) = build_app_icon_rgba();
    let icon = egui::IconData {
        rgba,
        width,
        height,
    };
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_WINDOW_TITLE)
            .with_inner_size([1380.0, 880.0])
            .with_min_inner_size([1080.0, 720.0])
            .with_icon(icon),
        ..Default::default()
    }
}

/// Launches the BiliGuard native window using an existing Tokio runtime if active on the
/// current thread, or creates a dedicated multi-threaded runtime otherwise.
pub fn launch_app(handle: Handle, options: eframe::NativeOptions) -> eframe::Result {
    let (runtime_handle, owned_runtime) = match tokio::runtime::Handle::try_current() {
        Ok(rt) => (rt, None),
        Err(_) => {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("biliguard-ui-rt")
                .build()
                .expect("failed to build tokio runtime for BiliGuard UI");
            let rt_handle = rt.handle().clone();
            (rt_handle, Some(rt))
        }
    };

    eframe::run_native(
        APP_WINDOW_TITLE,
        options,
        Box::new(move |cc| {
            Ok(Box::new(BiliGuardApp::new(
                cc,
                handle,
                runtime_handle,
                owned_runtime,
            )))
        }),
    )
}

/// Launches the BiliGuard native window bound to a caller-managed Tokio runtime handle.
pub fn launch_app_with_runtime(
    handle: Handle,
    runtime: tokio::runtime::Handle,
    options: eframe::NativeOptions,
) -> eframe::Result {
    eframe::run_native(
        APP_WINDOW_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(BiliGuardApp::new(cc, handle, runtime, None)))),
    )
}

/// Retains native entry points in the linked workspace smoke executable. No windows,
/// file dialogs, or tray icons are opened when running the probe.
pub fn verify_native_dependencies() {
    use std::hint::black_box;

    black_box(launch_app as fn(Handle, eframe::NativeOptions) -> eframe::Result);
    black_box(
        launch_app_with_runtime
            as fn(Handle, tokio::runtime::Handle, eframe::NativeOptions) -> eframe::Result,
    );
    black_box(default_native_options as fn() -> eframe::NativeOptions);
    black_box(rfd::FileDialog::save_file);
    #[cfg(windows)]
    {
        black_box(tray_icon::TrayIconBuilder::build);
        black_box(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessId() });
    }
}

#[cfg(test)]
mod tests;
