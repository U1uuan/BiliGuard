use super::*;

struct MockBackend {
    scans: Snapshot<Vec<ScanRow>>,
    events: tokio::sync::broadcast::Sender<EventEnvelope>,
}

macro_rules! mock_response {
    (fetch_avatar, $url:ident, $cancel:ident) => {{
        if $cancel.is_cancelled() {
            return Err(ServiceError::new(ErrorKind::Cancelled, "Cancelled"));
        }
        Ok($url.into_bytes())
    }};
    ($name:ident $(, $arg:ident)*) => {{
        $(let _ = $arg;)*
        panic!(concat!("Unexpected call to ", stringify!($name)))
    }};
}

macro_rules! define_mock {
    ($( $(#[$meta:meta])* fn $name:ident($($arg:ident: $ty:ty),*) -> $out:ty;)*) => {
        #[async_trait]
        impl BackendApi for MockBackend {
            fn subscribe_dashboard(&self) -> Snapshot<Dashboard> {
                panic!("Unexpected dashboard subscription")
            }

            fn subscribe_scans(&self) -> Snapshot<Vec<ScanRow>> {
                self.scans.clone()
            }

            fn subscribe_events(&self) -> Events {
                self.events.subscribe()
            }

            fn licenses(&self) -> &'static [LicenseEntry] {
                &[]
            }

            $(
                async fn $name(&self $(, $arg: $ty)*) -> Result<$out> {
                    mock_response!($name $(, $arg)*)
                }
            )*
        }
    };
}

backend_methods!(define_mock);

#[tokio::test]
async fn cloned_handle_delegates_to_mock_and_forwards_cancellation() {
    let (_, scans) = tokio::sync::watch::channel(Arc::new(Vec::new()));
    let (events, _) = tokio::sync::broadcast::channel(4);
    let backend: Arc<dyn BackendApi> = Arc::new(MockBackend { scans, events });
    let handle = Handle::new(backend);
    let clone = handle.clone();
    let url = "https://i0.hdslb.com/avatar.png".to_owned();
    let cancel = Cancel::new();
    let bytes = clone
        .fetch_avatar(url.clone(), cancel.clone())
        .await
        .unwrap();
    assert_eq!(bytes, url.as_bytes());
    assert!(handle.subscribe_scans().borrow().is_empty());

    cancel.cancel();
    let error = handle.fetch_avatar(url, cancel).await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn batch_progress_and_terminal_state_reach_subscribers() {
    let (_, scans) = tokio::sync::watch::channel(Arc::new(Vec::new()));
    let (events, _) = tokio::sync::broadcast::channel(4);
    let handle = Handle::new(Arc::new(MockBackend {
        scans,
        events: events.clone(),
    }));
    let mut received = handle.subscribe_events();
    let batch_id = next_batch_id();
    assert_ne!(batch_id, next_batch_id());

    let latest = ActionResult {
        mid: 4_004,
        status: ActionStatus::Verified,
        detail: String::new(),
    };
    events
        .send(EventEnvelope {
            sequence: 1,
            at: 0,
            event: BackendEvent::BatchRelationProgress(BatchProgressEvent {
                batch_id,
                done: 1,
                total: 75,
                latest: latest.clone(),
                stop: None,
                finished: false,
                error: None,
            }),
        })
        .unwrap();
    events
        .send(EventEnvelope {
            sequence: 2,
            at: 0,
            event: BackendEvent::BatchRelationFinished(BatchResult {
                batch_id,
                results: vec![latest],
                stop: Some(BatchStop::Cancelled),
                remaining: (5_001..=5_074).collect(),
            }),
        })
        .unwrap();

    let progress = received.recv().await.unwrap();
    assert!(
        matches!(progress.event, BackendEvent::BatchRelationProgress(progress)
        if progress.batch_id == batch_id && progress.total == 75 && !progress.finished)
    );
    let terminal = received.recv().await.unwrap();
    assert!(
        matches!(terminal.event, BackendEvent::BatchRelationFinished(result)
        if result.batch_id == batch_id && result.stop == Some(BatchStop::Cancelled)
            && result.remaining.len() == 74)
    );
}

#[test]
fn public_payloads_are_thread_safe() {
    fn assert_payload<T: Clone + std::fmt::Debug + Send + Sync>() {}
    assert_payload::<Handle>();
    assert_payload::<Dashboard>();
    assert_payload::<QrChallenge>();
    assert_payload::<VideoPage>();
    assert_payload::<DynamicPage>();
    assert_payload::<Page<ScanRow>>();
    assert_payload::<Page<ListRow>>();
    assert_payload::<BatchProgressEvent>();
    assert_payload::<EngineSettings>();
    assert_payload::<RecheckView>();
    assert_payload::<DebugResult>();
    assert_payload::<LocalModelConfig>();
    assert_payload::<ExportSummary>();
    assert_payload::<BackupInfo>();
    assert_payload::<EventEnvelope>();
    assert_payload::<ServiceError>();
}
