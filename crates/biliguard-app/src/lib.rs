use std::path::PathBuf;

use biliguard_contract::{ErrorKind, Handle, Result, ServiceError};
use biliguard_core::{Service, StartOptions};
use tokio::{runtime, task::JoinHandle};

/// Coordinates the UI thread and the service without blocking either event loop.
pub struct DesktopHost {
    runtime: runtime::Runtime,
    handle: Handle,
    shutdown_task: JoinHandle<Result<()>>,
}

impl DesktopHost {
    pub fn start(data_dir: PathBuf) -> Result<Self> {
        let runtime = runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("biliguard-runtime")
            .build()
            .map_err(|e| {
                ServiceError::new(ErrorKind::Internal, format!("无法启动后台运行环境：{e}"))
            })?;
        let service = runtime.block_on(Service::start(StartOptions { data_dir }))?;
        let handle = service.handle();
        let shutdown_task = runtime.spawn(async move {
            service.shutdown_requested().await;
            service.shutdown().await
        });

        Ok(Self {
            runtime,
            handle,
            shutdown_task,
        })
    }

    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }

    pub fn runtime(&self) -> &runtime::Runtime {
        &self.runtime
    }

    /// Also requests shutdown when the window exits without sending a request.
    pub fn shutdown(self) -> Result<()> {
        self.runtime.block_on(async {
            let request = self.handle.request_shutdown().await;
            let stopped = self.shutdown_task.await.map_err(|e| {
                ServiceError::new(ErrorKind::Internal, format!("后台停机任务异常退出：{e}"))
            })?;
            request.and(stopped)
        })
    }
}
