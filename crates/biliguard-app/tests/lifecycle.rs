use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use biliguard_app::DesktopHost;
use biliguard_contract::{
    BackendEvent, Cancel, DebugInput, DetectionClass, DetectionSample, ErrorKind, ExportFormat,
    Lifecycle, ListRow, ScanStatus,
};
use biliguard_ui::state::{AppState, Route};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("biliguard-app-{}-{millis}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_for(state: &mut AppState, done: impl Fn(&AppState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        state.drain_messages();
        if done(state) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "UI state timed out: {:?}",
            state.error
        );
        thread::sleep(Duration::from_millis(15));
    }
}

fn seed(data: &Path) {
    DesktopHost::start(data.to_path_buf())
        .unwrap()
        .shutdown()
        .unwrap();
    rusqlite::Connection::open(data.join("biliguard.db")).unwrap().execute_batch("
        BEGIN;
        INSERT INTO videos VALUES (71, 'BV0000000071', '临时评论', 42, 1, 2);
        INSERT INTO users VALUES (77, '测试参与者', '');
        INSERT INTO comments VALUES (9007199254741123, 71, 77, 0, '=临时评论', '=临时评论', 1);
        INSERT INTO detection_results VALUES (9007199254741123, 'AI_LIKELY', '[\"合成证据\"]', '[]', '合成证据', 1);
        INSERT INTO detection_meta SELECT 9007199254741123, max(id), 'cleaner', 76, '' FROM detection_versions;
        INSERT INTO scan_tasks (id, aid, status, updated, origin) VALUES (1, 71, 'paused', 1, 'manual');
        COMMIT;
    ").unwrap();
}

#[test]
fn real_backend_drives_ui_state_export_and_both_shutdown_paths() {
    let scratch = Scratch::new();
    let data = scratch.0.join("新数据");
    seed(&data);
    let host = DesktopHost::start(data.clone()).unwrap();
    let handle = host.handle();
    let mut events = handle.subscribe_events();
    let mut state = AppState::new(
        handle.clone(),
        host.runtime().handle().clone(),
        Arc::new(|| {}),
    );
    state.start_subscriptions();
    wait_for(&mut state, |s| {
        s.dashboard.is_some() && s.active_scans.len() == 1
    });
    assert!(state.dashboard.as_ref().unwrap().db_bytes > 0);
    assert_eq!(state.active_scans[0].status, ScanStatus::Paused);
    assert_eq!(
        DesktopHost::start(data.clone()).err().unwrap().kind,
        ErrorKind::DataDirectoryInUse
    );

    state.navigate_simple(Route::Rules);
    wait_for(&mut state, |s| s.rules.engine.is_some());
    let engine = state.rules.engine.as_ref().unwrap();
    assert_eq!((engine.rules.len(), engine.threshold), (53, 60));

    state.navigate_simple(Route::Debug);
    state.run_debug_input(DebugInput::Sample(DetectionSample {
        text: "本鲸给主人汇报".into(),
        nickname: Some("大肥鱼".into()),
        signature: None,
        mid: None,
        comment_id: None,
        video: None,
        posted: None,
        history: Vec::new(),
        level: Some(2),
        verify: None,
        vip: None,
        avatar_blue: None,
        is_reply: false,
        is_up: false,
    }));
    wait_for(&mut state, |s| !s.debug.results.is_empty());
    assert_eq!(
        state.debug.results[0].evidence.class,
        DetectionClass::AiLikely
    );

    state.navigate_simple(Route::Detections);
    wait_for(&mut state, |s| s.list.total == 1);
    assert!(matches!(&state.list.rows[0], ListRow::Detection(row)
        if row.rpid == 9_007_199_254_741_123 && row.score == Some(76)));
    let export = state.build_export_query(Route::Detections).unwrap();
    let path = scratch.0.join("检测导出.csv");
    let summary = host
        .runtime()
        .block_on(handle.export_list_to_file(
            export,
            ExportFormat::Csv,
            path.clone(),
            Cancel::new(),
        ))
        .unwrap();
    assert_eq!(summary.rows, 1);
    let csv = fs::read(path).unwrap();
    assert!(csv.starts_with(b"\xef\xbb\xbf"));
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.contains("9007199254741123"));
    assert!(csv.contains("'=临时评论"));

    state.initiate_shutdown();
    wait_for(&mut state, |s| s.should_close_window);
    host.shutdown().unwrap();
    let lifecycle: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|e| match e.event {
            BackendEvent::Lifecycle(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(lifecycle, [Lifecycle::Stopping, Lifecycle::Stopped]);
    drop(state);
    let reopened = DesktopHost::start(data.clone()).unwrap();
    // Simulate the native event loop returning without issuing request_shutdown first.
    reopened.shutdown().unwrap();
    DesktopHost::start(data).unwrap().shutdown().unwrap();
}
