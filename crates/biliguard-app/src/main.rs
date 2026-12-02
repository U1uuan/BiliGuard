#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use std::{
    env,
    ffi::OsString,
    panic::{self, AssertUnwindSafe},
    path::{Path, PathBuf},
    process::ExitCode,
};

use biliguard_app::DesktopHost;
use biliguard_contract::{BackendEvent, ErrorKind, Lifecycle, Result, ServiceError};

const HELP: &str = "BiliGuard
用法：BiliGuard-Rust.exe [--data <目录> | -data <目录>]
      BiliGuard-Rust.exe --help | --version
      BiliGuard-Rust.exe --smoke-check --data <测试目录>

默认先查找程序同级 data，其次查找当前目录 data。两处均无 data 时使用程序同级目录。";

#[derive(Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Window,
    Smoke,
    Help,
    Version,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    data_dir: Option<PathBuf>,
    mode: Mode,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> std::result::Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mode = match arg.to_str() {
            Some("--data" | "-data") => {
                if options.data_dir.is_some() {
                    return Err("只能指定一次数据目录。".into());
                }
                let path = args
                    .next()
                    .filter(|arg| !arg.is_empty() && !arg.to_string_lossy().starts_with('-'))
                    .ok_or("数据目录参数后需要一个路径。")?;
                options.data_dir = Some(PathBuf::from(path));
                continue;
            }
            Some("--help" | "-h") => Mode::Help,
            Some("--version" | "-V") => Mode::Version,
            Some("--smoke-check") => Mode::Smoke,
            _ => return Err(format!("无法识别参数 {}。", arg.to_string_lossy())),
        };
        if options.mode != Mode::Window {
            return Err("一次只能指定一种运行模式。".into());
        }
        options.mode = mode;
    }
    Ok(options)
}

fn resolve_data_dir(executable_dir: &Path, working_dir: &Path) -> PathBuf {
    let beside = executable_dir.join("data");
    let from_cwd = working_dir.join("data");
    if beside.is_dir() || !from_cwd.is_dir() {
        beside
    } else {
        from_cwd
    }
}

fn default_data_dir() -> std::io::Result<PathBuf> {
    let exe = env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| std::io::Error::other("无法获取程序所在目录"))?;
    Ok(resolve_data_dir(dir, &env::current_dir()?))
}

#[cfg(windows)]
fn use_parent_console() {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE},
    };
    // Keep inherited output redirection and attach only for an explicit CLI invocation.
    unsafe {
        let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
        if stdout.is_null() || stdout == INVALID_HANDLE_VALUE {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

#[cfg(not(windows))]
fn use_parent_console() {}

fn show_error(message: &str, graphical: bool) {
    tracing::error!("{message}");
    if graphical {
        rfd::MessageDialog::new()
            .set_title("BiliGuard 无法继续运行")
            .set_level(rfd::MessageLevel::Error)
            .set_description(message)
            .show();
    } else {
        eprintln!("{message}");
    }
}

fn explain_start_error(path: &Path, error: &ServiceError) -> String {
    let advice = match error.kind {
        ErrorKind::DataDirectoryInUse => "请先关闭使用此目录的 BiliGuard，再重新启动。",
        ErrorKind::UnsupportedSchema => {
            "请选择受支持的数据目录，或用较新的 BiliGuard 打开这个目录。"
        }
        ErrorKind::CorruptSession => "请核对数据库和 session.key 是否来自同一份数据备份。",
        _ => "请检查目录访问权限、磁盘空间和数据库文件。",
    };
    format!(
        "无法打开数据目录 {}。\n{}\n{advice}",
        path.display(),
        error.message
    )
}

fn run_window(host: DesktopHost) -> std::result::Result<(), String> {
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        biliguard_ui::launch_app_with_runtime(
            host.handle(),
            host.runtime().handle().clone(),
            biliguard_ui::default_native_options(),
        )
    }));
    let stopped = host
        .shutdown()
        .map_err(|e| format!("无法完成后台停机：{e}"));
    let window = match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(format!("无法运行 BiliGuard 桌面窗口：{e}")),
        Err(_) => Err("BiliGuard 桌面窗口异常退出。".into()),
    };
    match (window, stopped) {
        (Err(window), Err(stopped)) => Err(format!("{window}\n{stopped}")),
        (Err(err), _) | (_, Err(err)) => Err(err),
        _ => Ok(()),
    }
}

fn smoke_check(host: DesktopHost, data_dir: PathBuf) -> Result<()> {
    let handle = host.handle();
    let mut events = handle.subscribe_events();
    let checks = host.runtime().block_on(async {
        let duplicate = biliguard_core::Service::start(biliguard_core::StartOptions {
            data_dir: data_dir.clone(),
        })
        .await;
        match duplicate {
            Err(e) if e.kind == ErrorKind::DataDirectoryInUse => {}
            Ok(second) => {
                second.shutdown().await?;
                return Err(ServiceError::new(
                    ErrorKind::Internal,
                    "目录锁未阻止第二个服务。",
                ));
            }
            Err(e) => return Err(e),
        };
        let dashboard = handle.dashboard().await?;
        let rules = handle.engine().await?;
        if dashboard.db_bytes == 0 || rules.rules.is_empty() {
            return Err(ServiceError::new(
                ErrorKind::Internal,
                "数据库或规则自检失败。",
            ));
        }
        Ok(())
    });
    let shutdown = host.shutdown();
    checks.and(shutdown)?;
    let stopped = std::iter::from_fn(|| events.try_recv().ok())
        .any(|event| matches!(event.event, BackendEvent::Lifecycle(Lifecycle::Stopped)));
    if !stopped {
        return Err(ServiceError::new(
            ErrorKind::Internal,
            "未收到后台停机完成通知。",
        ));
    }
    DesktopHost::start(data_dir)?.shutdown()?;
    let version = biliguard_core::verify_bundled_sqlite()
        .map_err(|e| ServiceError::new(ErrorKind::Storage, e.to_string()))?;
    println!("BiliGuard smoke OK | SQLite {version} | instance lock released");
    Ok(())
}

fn main() -> ExitCode {
    let options = match parse(env::args_os().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            use_parent_console();
            eprintln!("{error}\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let graphical = options.mode == Mode::Window;
    if !graphical {
        use_parent_console();
    }
    match options.mode {
        Mode::Help => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Mode::Version => {
            println!("BiliGuard {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
    let data_dir = match options.data_dir.map(Ok).unwrap_or_else(default_data_dir) {
        Ok(dir) => dir,
        Err(error) => {
            show_error(&format!("无法确定数据目录：{error}"), graphical);
            return ExitCode::FAILURE;
        }
    };
    let host = match DesktopHost::start(data_dir.clone()) {
        Ok(host) => host,
        Err(error) => {
            show_error(&explain_start_error(&data_dir, &error), graphical);
            return ExitCode::FAILURE;
        }
    };
    let result = if graphical {
        run_window(host)
    } else {
        smoke_check(host, data_dir).map_err(|e| e.to_string())
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            show_error(&error, graphical);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_legacy_and_native_flags() {
        for flag in ["--data", "-data"] {
            let options = parse([flag, "测试 数据", "--smoke-check"].map(OsString::from)).unwrap();
            assert_eq!(options.data_dir, Some(PathBuf::from("测试 数据")));
            assert_eq!(options.mode, Mode::Smoke);
        }
        assert!(parse(["--data", "--version"].map(OsString::from)).is_err());
    }
}
