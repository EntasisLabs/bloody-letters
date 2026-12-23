use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use grapheme_runtime::{AppSnapshot, PolicyGuard, StoreCommit};
use grapheme_sdk::{FuelBudget, GraphemeEngine};
use serde::Deserialize;
use serde_json::Value as JsonValue;

use crate::DEFAULT_CATALOG_JSON;
use crate::browser::{DesktopBrowserState, dispatch_browser_call, register_browser_module};
use crate::error::{HemoDiagnosticReport, HemoStatus};
use crate::expand::expand_views;
use crate::theme::ThemeBook;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SessionConfig {
    #[serde(default)]
    pub glyph: Option<String>,
    #[serde(default)]
    pub project_root: Option<String>,
    #[serde(default)]
    pub catalog_json: Option<String>,
    #[serde(default)]
    pub grants: Vec<String>,
    #[serde(default)]
    pub max_steps: Option<u64>,
    #[serde(default)]
    pub max_time_ms: Option<u64>,
    #[serde(default)]
    pub location: Option<String>,
}

/// Immutable, thread-safe snapshot frame shared across FFI handles.
#[derive(Debug, Clone)]
pub struct EvaluatedFrame {
    pub snapshot: AppSnapshot,
    pub themes: Arc<ThemeBook>,
    pub theme_name: Option<String>,
}

/// Result of a committed action/mutation.
#[derive(Debug, Clone)]
pub struct CommitRecord {
    pub commit: StoreCommit,
    pub frame: Arc<EvaluatedFrame>,
    pub diff_json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum WorkerEventKind {
    None = 0,
    Step = 1,
    Commit = 2,
    ReloadOk = 3,
    Error = 4,
}

#[derive(Debug, Clone)]
pub struct WorkerEvent {
    pub kind: WorkerEventKind,
    pub status: HemoStatus,
    pub request_id: u64,
    pub revision: u64,
    pub frame: Option<Arc<EvaluatedFrame>>,
    pub error: Option<HemoDiagnosticReport>,
}

enum WorkerCommand {
    InvokeActionSync {
        action_id: String,
        payload: Option<JsonValue>,
        reply: mpsc::Sender<Result<CommitRecord, (HemoStatus, HemoDiagnosticReport)>>,
    },
    InvokeActionAsync {
        request_id: u64,
        action_id: String,
        payload: Option<JsonValue>,
    },
    ReloadSync {
        source: String,
        reply: mpsc::Sender<Result<Arc<EvaluatedFrame>, (HemoStatus, HemoDiagnosticReport)>>,
    },
    ReloadAsync {
        request_id: u64,
        source: String,
    },
    StoreJson {
        store: String,
        reply: mpsc::Sender<Result<String, (HemoStatus, HemoDiagnosticReport)>>,
    },
    Shutdown,
}

#[cfg(unix)]
struct WakePipe {
    read_fd: i32,
    write_fd: i32,
}

#[cfg(unix)]
impl WakePipe {
    fn new() -> Result<Self, String> {
        let mut fds = [0i32; 2];
        let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
        if rc != 0 {
            return Err("failed to create wake pipe".to_string());
        }
        unsafe {
            for fd in fds {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
                let fd_flags = libc::fcntl(fd, libc::F_GETFD);
                if fd_flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC);
                }
            }
        }
        Ok(Self {
            read_fd: fds[0],
            write_fd: fds[1],
        })
    }

    fn signal(&self) {
        let byte: u8 = 1;
        unsafe {
            let _ = libc::write(self.write_fd, (&byte as *const u8).cast(), 1);
        }
    }

    fn drain(&self) {
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe { libc::read(self.read_fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
        }
    }

    fn read_fd(&self) -> i32 {
        self.read_fd
    }
}

#[cfg(unix)]
impl Drop for WakePipe {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.read_fd);
            libc::close(self.write_fd);
        }
    }
}

#[cfg(not(unix))]
struct WakePipe;

#[cfg(not(unix))]
impl WakePipe {
    fn new() -> Result<Self, String> {
        Ok(Self)
    }
    fn signal(&self) {}
    fn drain(&self) {}
    fn read_fd(&self) -> i32 {
        -1
    }
}

/// Owns a dedicated off-UI-thread Grapheme StoreSession worker.
pub struct SessionWorker {
    tx: mpsc::Sender<WorkerCommand>,
    latest_frame: Arc<Mutex<Arc<EvaluatedFrame>>>,
    events: Arc<Mutex<VecDeque<WorkerEvent>>>,
    wake: Arc<WakePipe>,
    next_request_id: AtomicU64,
    join_handle: Option<JoinHandle<()>>,
}

impl SessionWorker {
    pub fn start(
        source: String,
        config: SessionConfig,
    ) -> Result<Self, (HemoStatus, HemoDiagnosticReport)> {
        let wake = Arc::new(WakePipe::new().map_err(|msg| {
            (
                HemoStatus::Io,
                HemoDiagnosticReport::simple(HemoStatus::Io, "io", msg),
            )
        })?);

        let events: Arc<Mutex<VecDeque<WorkerEvent>>> = Arc::new(Mutex::new(VecDeque::new()));
        let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
        let (init_tx, init_rx) =
            mpsc::channel::<Result<Arc<EvaluatedFrame>, (HemoStatus, HemoDiagnosticReport)>>();

        let events_worker = Arc::clone(&events);
        let wake_worker = Arc::clone(&wake);

        let join_handle = thread::Builder::new()
            .name("hemoglyph-session".to_string())
            .spawn(move || {
                run_worker_loop(source, config, cmd_rx, init_tx, events_worker, wake_worker);
            })
            .map_err(|e| {
                (
                    HemoStatus::Io,
                    HemoDiagnosticReport::simple(
                        HemoStatus::Io,
                        "thread_spawn",
                        format!("failed to spawn session worker thread: {e}"),
                    ),
                )
            })?;

        let initial_frame = match init_rx.recv() {
            Ok(Ok(frame)) => frame,
            Ok(Err(err)) => {
                let _ = join_handle.join();
                return Err(err);
            }
            Err(_) => {
                let _ = join_handle.join();
                return Err((
                    HemoStatus::Runtime,
                    HemoDiagnosticReport::simple(
                        HemoStatus::Runtime,
                        "worker_init",
                        "session worker terminated before initialization",
                    ),
                ));
            }
        };

        Ok(Self {
            tx: cmd_tx,
            latest_frame: Arc::new(Mutex::new(initial_frame)),
            events,
            wake,
            next_request_id: AtomicU64::new(1),
            join_handle: Some(join_handle),
        })
    }

    pub fn wake_fd(&self) -> i32 {
        self.wake.read_fd()
    }

    pub fn drain_wake(&self) {
        self.wake.drain();
    }

    pub fn current_frame(&self) -> Arc<EvaluatedFrame> {
        self.latest_frame
            .lock()
            .expect("latest_frame lock poisoned")
            .clone()
    }

    pub fn invoke_action_sync(
        &self,
        action_id: String,
        payload: Option<JsonValue>,
    ) -> Result<CommitRecord, (HemoStatus, HemoDiagnosticReport)> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCommand::InvokeActionSync {
                action_id,
                payload,
                reply: reply_tx,
            })
            .map_err(|_| queue_closed_err())?;
        let res = reply_rx.recv().map_err(|_| queue_closed_err())?;
        if let Ok(ref record) = res {
            *self.latest_frame.lock().expect("latest_frame lock poisoned") =
                Arc::clone(&record.frame);
        }
        res
    }

    pub fn dispatch_action_async(
        &self,
        action_id: String,
        payload: Option<JsonValue>,
    ) -> Result<u64, (HemoStatus, HemoDiagnosticReport)> {
        let request_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        self.tx
            .send(WorkerCommand::InvokeActionAsync {
                request_id,
                action_id,
                payload,
            })
            .map_err(|_| queue_closed_err())?;
        Ok(request_id)
    }

    pub fn reload_sync(
        &self,
        source: String,
    ) -> Result<Arc<EvaluatedFrame>, (HemoStatus, HemoDiagnosticReport)> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCommand::ReloadSync {
                source,
                reply: reply_tx,
            })
            .map_err(|_| queue_closed_err())?;
        let res = reply_rx.recv().map_err(|_| queue_closed_err())?;
        if let Ok(ref frame) = res {
            *self.latest_frame.lock().expect("latest_frame lock poisoned") = Arc::clone(frame);
        }
        res
    }

    pub fn dispatch_reload_async(
        &self,
        source: String,
    ) -> Result<u64, (HemoStatus, HemoDiagnosticReport)> {
        let request_id = self.next_request_id.fetch_add(1, Ordering::Relaxed);
        self.tx
            .send(WorkerCommand::ReloadAsync { request_id, source })
            .map_err(|_| queue_closed_err())?;
        Ok(request_id)
    }

    pub fn store_json(&self, store: String) -> Result<String, (HemoStatus, HemoDiagnosticReport)> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(WorkerCommand::StoreJson {
                store,
                reply: reply_tx,
            })
            .map_err(|_| queue_closed_err())?;
        reply_rx.recv().map_err(|_| queue_closed_err())?
    }

    pub fn poll_event(&self) -> Option<WorkerEvent> {
        let ev = self
            .events
            .lock()
            .expect("events lock poisoned")
            .pop_front();
        if let Some(ref event) = ev
            && let Some(ref frame) = event.frame
        {
            *self.latest_frame.lock().expect("latest_frame lock poisoned") = Arc::clone(frame);
        }
        ev
    }
}

impl Drop for SessionWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerCommand::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

pub fn build_engine(
    config: &SessionConfig,
) -> Result<GraphemeEngine, (HemoStatus, HemoDiagnosticReport)> {
    let catalog = config
        .catalog_json
        .as_deref()
        .unwrap_or(DEFAULT_CATALOG_JSON);

    let project_root = config
        .project_root
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    let guard = PolicyGuard::from_grants(&project_root, &config.grants);
    let browser_state = DesktopBrowserState::with_route(config.location.as_deref());
    let mut builder = GraphemeEngine::builder()
        .element_catalog(catalog)
        .map_err(|e| HemoDiagnosticReport::from_sdk_error(&e))?
        .with_policy_guard(guard)
        .configure_module_registry(register_browser_module)
        .with_capability_interceptor(move |call| dispatch_browser_call(&browser_state, call));

    let fuel = FuelBudget {
        max_steps: config.max_steps.or(Some(1_000_000)),
        timeout: config
            .max_time_ms
            .map(Duration::from_millis)
            .or(Some(Duration::from_secs(5))),
    };
    builder = builder.with_fuel(fuel);

    Ok(builder.build())
}

pub fn compile_artifact_json(
    source: &str,
    config: &SessionConfig,
) -> Result<String, (HemoStatus, HemoDiagnosticReport)> {
    let engine = build_engine(config)?;
    let artifact = engine
        .compile_artifact(source)
        .map_err(|e| HemoDiagnosticReport::from_sdk_error(&e))?;
    serde_json::to_string_pretty(&artifact).map_err(|e| {
        (
            HemoStatus::Runtime,
            HemoDiagnosticReport::simple(
                HemoStatus::Runtime,
                "serialize",
                format!("failed to serialize artifact: {e}"),
            ),
        )
    })
}

fn queue_closed_err() -> (HemoStatus, HemoDiagnosticReport) {
    (
        HemoStatus::QueueClosed,
        HemoDiagnosticReport::simple(
            HemoStatus::QueueClosed,
            "queue_closed",
            "session worker channel is closed",
        ),
    )
}

fn glyph_theme_name(
    artifact: &grapheme_artifact::ArtifactEnvelope,
    glyph_name: &str,
) -> Option<String> {
    artifact
        .payload
        .mir
        .ui_glyphs
        .iter()
        .find(|g| g.name == glyph_name)
        .and_then(|g| g.theme.clone())
}

fn prepare_expanded_artifact(artifact: &mut grapheme_artifact::ArtifactEnvelope) {
    expand_views(&mut artifact.payload.mir);
    if let Ok(rebuilt) = grapheme_artifact::build_artifact_from_mir(
        &artifact.payload.mir,
        Some(&artifact.entrypoint),
    ) {
        artifact.integrity_hash = rebuilt.integrity_hash;
    }
}

fn run_worker_loop(
    source: String,
    config: SessionConfig,
    cmd_rx: mpsc::Receiver<WorkerCommand>,
    init_tx: mpsc::Sender<Result<Arc<EvaluatedFrame>, (HemoStatus, HemoDiagnosticReport)>>,
    events: Arc<Mutex<VecDeque<WorkerEvent>>>,
    wake: Arc<WakePipe>,
) {
    let engine = match build_engine(&config) {
        Ok(engine) => engine,
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let mut artifact = match engine.compile_artifact(&source) {
        Ok(art) => art,
        Err(err) => {
            let _ = init_tx.send(Err(HemoDiagnosticReport::from_sdk_error(&err)));
            return;
        }
    };
    prepare_expanded_artifact(&mut artifact);

    let mut themes = Arc::new(ThemeBook::from_mir(&artifact.payload.mir));
    let mut active_artifact = artifact.clone();

    let mut session = match engine.store_session_for_artifact(artifact) {
        Ok(s) => s,
        Err(err) => {
            let _ = init_tx.send(Err(HemoDiagnosticReport::from_sdk_error(&err)));
            return;
        }
    };

    // Zero-JSON hot path: never allocate JSON View IR unless explicitly requested.
    session.set_export_ir(false);

    let mut initial_snap = match session.mount(config.glyph.as_deref()) {
        Ok(snap) => snap,
        Err(err) => {
            let _ = init_tx.send(Err(HemoDiagnosticReport::from_sdk_error(&err)));
            return;
        }
    };

    let mut active_glyph = initial_snap.glyph.clone();
    let exposes_init = active_artifact
        .payload
        .mir
        .ui_glyphs
        .iter()
        .find(|g| g.name == active_glyph)
        .is_some_and(|g| g.expose.iter().any(|name| name == "Init"));
    if exposes_init {
        match session.invoke("Init", None) {
            Ok(_) => {
                if let Ok(updated) = session.app_snapshot() {
                    initial_snap = updated;
                }
            }
            Err(e) => {
                eprintln!("hemoglyph: Init task failed: {e}");
            }
        }
    }

    let mut active_theme_name = glyph_theme_name(&active_artifact, &active_glyph);
    let initial_frame = Arc::new(EvaluatedFrame {
        snapshot: initial_snap,
        themes: Arc::clone(&themes),
        theme_name: active_theme_name.clone(),
    });

    if init_tx.send(Ok(initial_frame)).is_err() {
        return;
    }

    // Install intermediate commit observer so multi-step Grapheme tasks stream
    // intermediate UI frames (e.g. "Loading...") without blocking the UI thread.
    let active_req_id = Arc::new(AtomicU64::new(0));
    let active_themes_ref = Arc::new(Mutex::new(Arc::clone(&themes)));
    let active_theme_name_ref = Arc::new(Mutex::new(active_theme_name.clone()));

    {
        let events_obs = Arc::clone(&events);
        let wake_obs = Arc::clone(&wake);
        let req_obs = Arc::clone(&active_req_id);
        let themes_obs = Arc::clone(&active_themes_ref);
        let theme_name_obs = Arc::clone(&active_theme_name_ref);
        session.set_commit_observer(Some(Arc::new(move |sess, rev| {
            let req_id = req_obs.load(Ordering::Relaxed);
            if req_id == 0 {
                // Synchronous invoke_action_sync handles its own final frame.
                return;
            }
            if let Ok(snap) = sess.app_snapshot() {
                let frame = Arc::new(EvaluatedFrame {
                    snapshot: snap,
                    themes: themes_obs.lock().expect("themes lock").clone(),
                    theme_name: theme_name_obs.lock().expect("theme_name lock").clone(),
                });
                events_obs
                    .lock()
                    .expect("events lock")
                    .push_back(WorkerEvent {
                        kind: WorkerEventKind::Step,
                        status: HemoStatus::Ok,
                        request_id: req_id,
                        revision: rev.revision,
                        frame: Some(frame),
                        error: None,
                    });
                wake_obs.signal();
            }
        })));
    }

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            WorkerCommand::Shutdown => break,
            WorkerCommand::InvokeActionSync {
                action_id,
                payload,
                reply,
            } => {
                active_req_id.store(0, Ordering::Relaxed);
                let result = match session.invoke_action(&action_id, payload) {
                    Ok(commit) => match session.app_snapshot() {
                        Ok(snap) => {
                            let diff_json = commit
                                .committed
                                .as_ref()
                                .and_then(|c| serde_json::to_string(&c.diff).ok())
                                .unwrap_or_else(|| "{}".to_string());
                            let frame = Arc::new(EvaluatedFrame {
                                snapshot: snap,
                                themes: Arc::clone(&themes),
                                theme_name: active_theme_name.clone(),
                            });
                            Ok(CommitRecord {
                                commit,
                                frame,
                                diff_json,
                            })
                        }
                        Err(e) => Err(HemoDiagnosticReport::from_sdk_error(&e)),
                    },
                    Err(e) => Err(HemoDiagnosticReport::from_sdk_error(&e)),
                };
                let _ = reply.send(result);
            }
            WorkerCommand::InvokeActionAsync {
                request_id,
                action_id,
                payload,
            } => {
                active_req_id.store(request_id, Ordering::Relaxed);
                let res = session.invoke_action(&action_id, payload);
                active_req_id.store(0, Ordering::Relaxed);
                match res {
                    Ok(commit) => match session.app_snapshot() {
                        Ok(snap) => {
                            let frame = Arc::new(EvaluatedFrame {
                                snapshot: snap,
                                themes: Arc::clone(&themes),
                                theme_name: active_theme_name.clone(),
                            });
                            events
                                .lock()
                                .expect("events lock")
                                .push_back(WorkerEvent {
                                    kind: WorkerEventKind::Commit,
                                    status: HemoStatus::Ok,
                                    request_id,
                                    revision: commit.revision,
                                    frame: Some(frame),
                                    error: None,
                                });
                            wake.signal();
                        }
                        Err(e) => {
                            let (status, report) = HemoDiagnosticReport::from_sdk_error(&e);
                            events
                                .lock()
                                .expect("events lock")
                                .push_back(WorkerEvent {
                                    kind: WorkerEventKind::Error,
                                    status,
                                    request_id,
                                    revision: 0,
                                    frame: None,
                                    error: Some(report),
                                });
                            wake.signal();
                        }
                    },
                    Err(e) => {
                        let (status, report) = HemoDiagnosticReport::from_sdk_error(&e);
                        events
                            .lock()
                            .expect("events lock")
                            .push_back(WorkerEvent {
                                kind: WorkerEventKind::Error,
                                status,
                                request_id,
                                revision: 0,
                                frame: None,
                                error: Some(report),
                            });
                        wake.signal();
                    }
                }
            }
            WorkerCommand::ReloadSync { source, reply } => {
                let res = perform_reload(
                    &engine,
                    &mut session,
                    &source,
                    &mut themes,
                    &mut active_artifact,
                    &mut active_glyph,
                    &mut active_theme_name,
                    &active_themes_ref,
                    &active_theme_name_ref,
                );
                let _ = reply.send(res);
            }
            WorkerCommand::ReloadAsync { request_id, source } => {
                match perform_reload(
                    &engine,
                    &mut session,
                    &source,
                    &mut themes,
                    &mut active_artifact,
                    &mut active_glyph,
                    &mut active_theme_name,
                    &active_themes_ref,
                    &active_theme_name_ref,
                ) {
                    Ok(frame) => {
                        let rev = frame.snapshot.revision;
                        events
                            .lock()
                            .expect("events lock")
                            .push_back(WorkerEvent {
                                kind: WorkerEventKind::ReloadOk,
                                status: HemoStatus::Ok,
                                request_id,
                                revision: rev,
                                frame: Some(frame),
                                error: None,
                            });
                        wake.signal();
                    }
                    Err((status, report)) => {
                        events
                            .lock()
                            .expect("events lock")
                            .push_back(WorkerEvent {
                                kind: WorkerEventKind::Error,
                                status,
                                request_id,
                                revision: 0,
                                frame: None,
                                error: Some(report),
                            });
                        wake.signal();
                    }
                }
            }
            WorkerCommand::StoreJson { store, reply } => {
                let res = session
                    .snapshot(&store)
                    .map_err(|e| HemoDiagnosticReport::from_sdk_error(&e))
                    .and_then(|val| {
                        serde_json::to_string(&val).map_err(|e| {
                            (
                                HemoStatus::Runtime,
                                HemoDiagnosticReport::simple(
                                    HemoStatus::Runtime,
                                    "serialize",
                                    format!("failed to serialize store snapshot: {e}"),
                                ),
                            )
                        })
                    });
                let _ = reply.send(res);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn perform_reload(
    engine: &GraphemeEngine,
    session: &mut grapheme_sdk::GraphemeStoreSession,
    source: &str,
    themes: &mut Arc<ThemeBook>,
    active_artifact: &mut grapheme_artifact::ArtifactEnvelope,
    active_glyph: &mut String,
    active_theme_name: &mut Option<String>,
    active_themes_ref: &Arc<Mutex<Arc<ThemeBook>>>,
    active_theme_name_ref: &Arc<Mutex<Option<String>>>,
) -> Result<Arc<EvaluatedFrame>, (HemoStatus, HemoDiagnosticReport)> {
    let checkpoint = session.checkpoint();
    let mut new_artifact = match engine.compile_artifact(source) {
        Ok(art) => art,
        Err(e) => {
            let (status, mut report) = HemoDiagnosticReport::from_sdk_error(&e);
            if status == HemoStatus::Runtime {
                report.code = HemoStatus::ReloadFailed as i32;
                return Err((HemoStatus::ReloadFailed, report));
            }
            return Err((status, report));
        }
    };
    prepare_expanded_artifact(&mut new_artifact);

    let new_themes = Arc::new(ThemeBook::from_mir(&new_artifact.payload.mir));

    if let Err(e) = session.reload(new_artifact.clone()) {
        session.restore(&checkpoint);
        let (_, mut report) = HemoDiagnosticReport::from_sdk_error(&e);
        report.code = HemoStatus::ReloadFailed as i32;
        report.category = "reload_failed".to_string();
        return Err((HemoStatus::ReloadFailed, report));
    }

    let snap = match session.app_snapshot() {
        Ok(s) => s,
        Err(_) => match session.mount(Some(active_glyph.as_str())) {
            Ok(s) => s,
            Err(e) => {
                session.restore(&checkpoint);
                let (_, mut report) = HemoDiagnosticReport::from_sdk_error(&e);
                report.code = HemoStatus::ReloadFailed as i32;
                report.category = "reload_failed".to_string();
                return Err((HemoStatus::ReloadFailed, report));
            }
        },
    };

    *themes = new_themes;
    *active_artifact = new_artifact;
    *active_glyph = snap.glyph.clone();
    *active_theme_name = glyph_theme_name(active_artifact, active_glyph);
    *active_themes_ref.lock().expect("themes lock") = Arc::clone(themes);
    *active_theme_name_ref.lock().expect("theme_name lock") = active_theme_name.clone();

    Ok(Arc::new(EvaluatedFrame {
        snapshot: snap,
        themes: Arc::clone(themes),
        theme_name: active_theme_name.clone(),
    }))
}
