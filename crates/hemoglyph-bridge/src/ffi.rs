use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use grapheme_runtime::eval_tree::{NodeId, PropValue};
use serde_json::Value as JsonValue;

use crate::error::{
    HemoDiagnosticReport, HemoStatus, clear_last_error, last_error_code, last_error_json_string,
    set_last_error, set_simple_error,
};
use crate::style::HemoStyleInfo;
use crate::worker::{
    CommitRecord, EvaluatedFrame, SessionConfig, SessionWorker, compile_artifact_json,
};

pub const HEMO_ABI_VERSION: u32 = 1;

pub const HEMO_PROP_UNIT: u32 = 0;
pub const HEMO_PROP_BOOL: u32 = 1;
pub const HEMO_PROP_INT: u32 = 2;
pub const HEMO_PROP_FLOAT: u32 = 3;
pub const HEMO_PROP_STRING: u32 = 4;
pub const HEMO_PROP_FLOAT_LIST: u32 = 5;
pub const HEMO_PROP_STYLE: u32 = 6;
pub const HEMO_PROP_OTHER: u32 = 7;

static LIVE_SESSIONS: AtomicU64 = AtomicU64::new(0);
static LIVE_SNAPSHOTS: AtomicU64 = AtomicU64::new(0);
static LIVE_COMMITS: AtomicU64 = AtomicU64::new(0);

pub struct HemoSession {
    worker: SessionWorker,
}

pub struct HemoSnapshot {
    frame: Arc<EvaluatedFrame>,
}

pub struct HemoCommit {
    record: CommitRecord,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoHandleStats {
    pub live_sessions: u64,
    pub live_snapshots: u64,
    pub live_commits: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoSnapshotMeta {
    pub revision: u64,
    pub node_count: u32,
    pub root_index: u32,
    pub action_count: u32,
    pub theme_token_count: u32,
    pub has_theme: u32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoNodeInfo {
    pub index: u32,
    pub child_count: u32,
    pub prop_count: u32,
    pub event_count: u32,
    pub has_style: u32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoPropInfo {
    pub kind: u32,
    pub bool_val: u32,
    pub int_val: i64,
    pub float_val: f64,
    pub list_len: u32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoCommitInfo {
    pub revision: u64,
    pub changed_field_count: u32,
    pub effect_count: u32,
    pub cancelled: u32,
    pub _reserved: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct HemoEventInfo {
    pub kind: u32,
    pub status_code: i32,
    pub request_id: u64,
    pub revision: u64,
    pub has_snapshot: u32,
    pub _reserved: u32,
}

fn ffi_status_guard<F: FnOnce() -> i32>(f: F) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(rc) => rc,
        Err(_) => {
            set_simple_error(
                HemoStatus::Panic,
                "panic",
                "unexpected Rust panic caught at Hemoglyph C ABI boundary",
            );
            HemoStatus::Panic as i32
        }
    }
}

fn ffi_ptr_guard<T, F: FnOnce() -> *mut T>(f: F) -> *mut T {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(ptr) => ptr,
        Err(_) => {
            set_simple_error(
                HemoStatus::Panic,
                "panic",
                "unexpected Rust panic caught at Hemoglyph C ABI boundary",
            );
            std::ptr::null_mut()
        }
    }
}

unsafe fn read_utf8_slice<'a>(ptr: *const u8, len: usize) -> Result<&'a str, HemoStatus> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        set_simple_error(
            HemoStatus::InvalidArg,
            "invalid_arg",
            "null pointer passed with non-zero length",
        );
        return Err(HemoStatus::InvalidArg);
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).map_err(|e| {
        set_simple_error(
            HemoStatus::InvalidArg,
            "invalid_utf8",
            format!("invalid UTF-8 argument across FFI: {e}"),
        );
        HemoStatus::InvalidArg
    })
}

unsafe fn copy_bytes_to_out(
    src: &[u8],
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if out_len.is_null() {
        set_simple_error(
            HemoStatus::InvalidArg,
            "invalid_arg",
            "out_len pointer must not be null",
        );
        return HemoStatus::InvalidArg as i32;
    }
    unsafe {
        *out_len = src.len();
    }
    if src.is_empty() {
        return HemoStatus::Ok as i32;
    }
    if out_buf.is_null() || out_cap < src.len() {
        return HemoStatus::BufferTooSmall as i32;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(src.as_ptr(), out_buf, src.len());
    }
    HemoStatus::Ok as i32
}

fn alloc_snapshot(frame: Arc<EvaluatedFrame>) -> *mut HemoSnapshot {
    LIVE_SNAPSHOTS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(Box::new(HemoSnapshot { frame }))
}

fn alloc_commit(record: CommitRecord) -> *mut HemoCommit {
    LIVE_COMMITS.fetch_add(1, Ordering::Relaxed);
    Box::into_raw(Box::new(HemoCommit { record }))
}

#[unsafe(no_mangle)]
pub extern "C" fn hemo_abi_version() -> u32 {
    HEMO_ABI_VERSION
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_debug_handle_stats(out_stats: *mut HemoHandleStats) {
    if out_stats.is_null() {
        return;
    }
    unsafe {
        *out_stats = HemoHandleStats {
            live_sessions: LIVE_SESSIONS.load(Ordering::Relaxed),
            live_snapshots: LIVE_SNAPSHOTS.load(Ordering::Relaxed),
            live_commits: LIVE_COMMITS.load(Ordering::Relaxed),
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hemo_last_error_code() -> i32 {
    last_error_code()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_last_error_json(
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        let json = last_error_json_string();
        unsafe { copy_bytes_to_out(json.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn hemo_clear_last_error() {
    clear_last_error();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_create(
    abi_version: u32,
    source_ptr: *const u8,
    source_len: usize,
    config_json_ptr: *const u8,
    config_json_len: usize,
) -> *mut HemoSession {
    ffi_ptr_guard(|| {
        clear_last_error();
        if abi_version != HEMO_ABI_VERSION {
            set_simple_error(
                HemoStatus::AbiMismatch,
                "abi_mismatch",
                format!(
                    "Hemoglyph C ABI mismatch: caller requested v{abi_version}, bridge implements v{HEMO_ABI_VERSION}"
                ),
            );
            return std::ptr::null_mut();
        }
        let source = match unsafe { read_utf8_slice(source_ptr, source_len) } {
            Ok(s) => s.to_string(),
            Err(_) => return std::ptr::null_mut(),
        };
        let config_str = match unsafe { read_utf8_slice(config_json_ptr, config_json_len) } {
            Ok(s) => s,
            Err(_) => return std::ptr::null_mut(),
        };
        let config: SessionConfig = if config_str.trim().is_empty() {
            SessionConfig::default()
        } else {
            match serde_json::from_str(config_str) {
                Ok(c) => c,
                Err(e) => {
                    set_simple_error(
                        HemoStatus::InvalidArg,
                        "invalid_config",
                        format!("invalid session config JSON: {e}"),
                    );
                    return std::ptr::null_mut();
                }
            }
        };

        match SessionWorker::start(source, config) {
            Ok(worker) => {
                LIVE_SESSIONS.fetch_add(1, Ordering::Relaxed);
                Box::into_raw(Box::new(HemoSession { worker }))
            }
            Err((status, report)) => {
                set_last_error(status, report);
                std::ptr::null_mut()
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_destroy(session: *mut HemoSession) {
    if session.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        unsafe {
            drop(Box::from_raw(session));
        }
        LIVE_SESSIONS.fetch_sub(1, Ordering::Relaxed);
    }));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_wake_fd(session: *const HemoSession) -> i32 {
    if session.is_null() {
        return -1;
    }
    let s = unsafe { &*session };
    s.worker.wake_fd()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_drain_wake(session: *const HemoSession) {
    if session.is_null() {
        return;
    }
    let s = unsafe { &*session };
    s.worker.drain_wake();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_current_snapshot(
    session: *mut HemoSession,
) -> *mut HemoSnapshot {
    ffi_ptr_guard(|| {
        clear_last_error();
        if session.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session pointer must not be null",
            );
            return std::ptr::null_mut();
        }
        let s = unsafe { &*session };
        alloc_snapshot(s.worker.current_frame())
    })
}

fn parse_optional_payload(payload_str: &str) -> Result<Option<JsonValue>, (HemoStatus, HemoDiagnosticReport)> {
    if payload_str.trim().is_empty() {
        return Ok(None);
    }
    match serde_json::from_str::<JsonValue>(payload_str) {
        Ok(JsonValue::Null) => Ok(None),
        Ok(val) => Ok(Some(val)),
        Err(e) => Err((
            HemoStatus::PayloadInvalid,
            HemoDiagnosticReport::simple(
                HemoStatus::PayloadInvalid,
                "payload_invalid",
                format!("invalid JSON payload: {e}"),
            ),
        )),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_invoke_action_sync(
    session: *mut HemoSession,
    action_id_ptr: *const u8,
    action_id_len: usize,
    payload_json_ptr: *const u8,
    payload_json_len: usize,
) -> *mut HemoCommit {
    ffi_ptr_guard(|| {
        clear_last_error();
        if session.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session pointer must not be null",
            );
            return std::ptr::null_mut();
        }
        let action_id = match unsafe { read_utf8_slice(action_id_ptr, action_id_len) } {
            Ok(s) => s.to_string(),
            Err(_) => return std::ptr::null_mut(),
        };
        let payload_str = match unsafe { read_utf8_slice(payload_json_ptr, payload_json_len) } {
            Ok(s) => s,
            Err(_) => return std::ptr::null_mut(),
        };
        let payload = match parse_optional_payload(payload_str) {
            Ok(p) => p,
            Err((status, report)) => {
                set_last_error(status, report);
                return std::ptr::null_mut();
            }
        };

        let s = unsafe { &*session };
        match s.worker.invoke_action_sync(action_id, payload) {
            Ok(record) => alloc_commit(record),
            Err((status, report)) => {
                set_last_error(status, report);
                std::ptr::null_mut()
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_dispatch_action_async(
    session: *mut HemoSession,
    action_id_ptr: *const u8,
    action_id_len: usize,
    payload_json_ptr: *const u8,
    payload_json_len: usize,
    out_request_id: *mut u64,
) -> i32 {
    ffi_status_guard(|| {
        clear_last_error();
        if session.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session pointer must not be null",
            );
            return HemoStatus::InvalidArg as i32;
        }
        let action_id = match unsafe { read_utf8_slice(action_id_ptr, action_id_len) } {
            Ok(s) => s.to_string(),
            Err(code) => return code as i32,
        };
        let payload_str = match unsafe { read_utf8_slice(payload_json_ptr, payload_json_len) } {
            Ok(s) => s,
            Err(code) => return code as i32,
        };
        let payload = match parse_optional_payload(payload_str) {
            Ok(p) => p,
            Err((status, report)) => {
                set_last_error(status, report);
                return status as i32;
            }
        };
        let s = unsafe { &*session };
        match s.worker.dispatch_action_async(action_id, payload) {
            Ok(req_id) => {
                if !out_request_id.is_null() {
                    unsafe {
                        *out_request_id = req_id;
                    }
                }
                HemoStatus::Ok as i32
            }
            Err((status, report)) => {
                set_last_error(status, report);
                status as i32
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_poll_event(
    session: *mut HemoSession,
    out_info: *mut HemoEventInfo,
    out_snapshot: *mut *mut HemoSnapshot,
) -> i32 {
    ffi_status_guard(|| {
        if session.is_null() || out_info.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session and out_info must not be null",
            );
            return HemoStatus::InvalidArg as i32;
        }
        if !out_snapshot.is_null() {
            unsafe {
                *out_snapshot = std::ptr::null_mut();
            }
        }
        let s = unsafe { &*session };
        let Some(event) = s.worker.poll_event() else {
            unsafe {
                *out_info = HemoEventInfo::default();
            }
            return HemoStatus::Empty as i32;
        };

        let has_snapshot = if let Some(frame) = event.frame {
            if !out_snapshot.is_null() {
                unsafe {
                    *out_snapshot = alloc_snapshot(frame);
                }
                1
            } else {
                0
            }
        } else {
            0
        };

        if let Some(report) = event.error {
            set_last_error(event.status, report);
        } else {
            clear_last_error();
        }

        unsafe {
            *out_info = HemoEventInfo {
                kind: event.kind as u32,
                status_code: event.status as i32,
                request_id: event.request_id,
                revision: event.revision,
                has_snapshot,
                _reserved: 0,
            };
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_reload_sync(
    session: *mut HemoSession,
    source_ptr: *const u8,
    source_len: usize,
) -> i32 {
    ffi_status_guard(|| {
        clear_last_error();
        if session.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session pointer must not be null",
            );
            return HemoStatus::InvalidArg as i32;
        }
        let source = match unsafe { read_utf8_slice(source_ptr, source_len) } {
            Ok(s) => s.to_string(),
            Err(code) => return code as i32,
        };
        let s = unsafe { &*session };
        match s.worker.reload_sync(source) {
            Ok(_) => HemoStatus::Ok as i32,
            Err((status, report)) => {
                set_last_error(status, report);
                status as i32
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_dispatch_reload_async(
    session: *mut HemoSession,
    source_ptr: *const u8,
    source_len: usize,
    out_request_id: *mut u64,
) -> i32 {
    ffi_status_guard(|| {
        clear_last_error();
        if session.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session pointer must not be null",
            );
            return HemoStatus::InvalidArg as i32;
        }
        let source = match unsafe { read_utf8_slice(source_ptr, source_len) } {
            Ok(s) => s.to_string(),
            Err(code) => return code as i32,
        };
        let s = unsafe { &*session };
        match s.worker.dispatch_reload_async(source) {
            Ok(req_id) => {
                if !out_request_id.is_null() {
                    unsafe {
                        *out_request_id = req_id;
                    }
                }
                HemoStatus::Ok as i32
            }
            Err((status, report)) => {
                set_last_error(status, report);
                status as i32
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_session_store_json(
    session: *mut HemoSession,
    store_ptr: *const u8,
    store_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        clear_last_error();
        if session.is_null() {
            set_simple_error(
                HemoStatus::InvalidArg,
                "invalid_arg",
                "session pointer must not be null",
            );
            return HemoStatus::InvalidArg as i32;
        }
        let store = match unsafe { read_utf8_slice(store_ptr, store_len) } {
            Ok(s) => s.to_string(),
            Err(code) => return code as i32,
        };
        let s = unsafe { &*session };
        match s.worker.store_json(store) {
            Ok(json) => unsafe { copy_bytes_to_out(json.as_bytes(), out_buf, out_cap, out_len) },
            Err((status, report)) => {
                set_last_error(status, report);
                status as i32
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_compile_artifact_json(
    abi_version: u32,
    source_ptr: *const u8,
    source_len: usize,
    config_json_ptr: *const u8,
    config_json_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        clear_last_error();
        if abi_version != HEMO_ABI_VERSION {
            set_simple_error(
                HemoStatus::AbiMismatch,
                "abi_mismatch",
                format!("ABI mismatch: expected v{HEMO_ABI_VERSION}, got v{abi_version}"),
            );
            return HemoStatus::AbiMismatch as i32;
        }
        let source = match unsafe { read_utf8_slice(source_ptr, source_len) } {
            Ok(s) => s,
            Err(code) => return code as i32,
        };
        let config_str = match unsafe { read_utf8_slice(config_json_ptr, config_json_len) } {
            Ok(s) => s,
            Err(code) => return code as i32,
        };
        let config: SessionConfig = if config_str.trim().is_empty() {
            SessionConfig::default()
        } else {
            match serde_json::from_str(config_str) {
                Ok(c) => c,
                Err(e) => {
                    set_simple_error(
                        HemoStatus::InvalidArg,
                        "invalid_config",
                        format!("invalid config JSON: {e}"),
                    );
                    return HemoStatus::InvalidArg as i32;
                }
            }
        };
        match compile_artifact_json(source, &config) {
            Ok(json) => unsafe { copy_bytes_to_out(json.as_bytes(), out_buf, out_cap, out_len) },
            Err((status, report)) => {
                set_last_error(status, report);
                status as i32
            }
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_commit_info(
    commit: *const HemoCommit,
    out_info: *mut HemoCommitInfo,
) -> i32 {
    ffi_status_guard(|| {
        if commit.is_null() || out_info.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let c = unsafe { &*commit };
        let changed = c
            .record
            .commit
            .committed
            .as_ref()
            .map(|r| r.diff.len() as u32)
            .unwrap_or(0);
        let cancelled = if c.record.commit.status.as_deref() == Some("cancelled") {
            1
        } else {
            0
        };
        unsafe {
            *out_info = HemoCommitInfo {
                revision: c.record.commit.revision,
                changed_field_count: changed,
                effect_count: c.record.commit.effects.len() as u32,
                cancelled,
                _reserved: 0,
            };
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_commit_snapshot(commit: *const HemoCommit) -> *mut HemoSnapshot {
    ffi_ptr_guard(|| {
        if commit.is_null() {
            return std::ptr::null_mut();
        }
        let c = unsafe { &*commit };
        alloc_snapshot(Arc::clone(&c.record.frame))
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_commit_diff_json(
    commit: *const HemoCommit,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if commit.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let c = unsafe { &*commit };
        unsafe { copy_bytes_to_out(c.record.diff_json.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_commit_destroy(commit: *mut HemoCommit) {
    if commit.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        unsafe {
            drop(Box::from_raw(commit));
        }
        LIVE_COMMITS.fetch_sub(1, Ordering::Relaxed);
    }));
}

fn node_by_idx<'a>(
    snap: &'a HemoSnapshot,
    node_idx: u32,
) -> Option<&'a grapheme_runtime::eval_tree::EvalNode> {
    snap.frame.snapshot.tree.nodes().get(node_idx as usize)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_meta(
    snap: *const HemoSnapshot,
    out_meta: *mut HemoSnapshotMeta,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_meta.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let tree = &s.frame.snapshot.tree;
        unsafe {
            *out_meta = HemoSnapshotMeta {
                revision: s.frame.snapshot.revision,
                node_count: tree.nodes().len() as u32,
                root_index: tree.root.0,
                action_count: s.frame.snapshot.actions.len() as u32,
                theme_token_count: s.frame.themes.token_count() as u32,
                has_theme: if s.frame.theme_name.is_some() { 1 } else { 0 },
                _reserved: 0,
            };
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_glyph_name(
    snap: *const HemoSnapshot,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        unsafe {
            copy_bytes_to_out(
                s.frame.snapshot.glyph.as_bytes(),
                out_buf,
                out_cap,
                out_len,
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_store_name(
    snap: *const HemoSnapshot,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        unsafe {
            copy_bytes_to_out(
                s.frame.snapshot.store.as_bytes(),
                out_buf,
                out_cap,
                out_len,
            )
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_theme_name(
    snap: *const HemoSnapshot,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let name = s.frame.theme_name.as_deref().unwrap_or("");
        unsafe { copy_bytes_to_out(name.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_ir_json(
    snap: *const HemoSnapshot,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let ir = s.frame.snapshot.ir_json();
        let json = serde_json::to_string(&ir).unwrap_or_else(|_| "{}".to_string());
        unsafe { copy_bytes_to_out(json.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_info(
    snap: *const HemoSnapshot,
    node_idx: u32,
    out_info: *mut HemoNodeInfo,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_info.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let tree = &s.frame.snapshot.tree;
        let prop_count = node.props.iter().count() as u32;
        let event_count = node.events.iter().count() as u32;
        let has_style = if matches!(node.prop(tree, "style"), Some(PropValue::Style(_))) {
            1
        } else {
            0
        };
        unsafe {
            *out_info = HemoNodeInfo {
                index: node_idx,
                child_count: node.children().len() as u32,
                prop_count,
                event_count,
                has_style,
                _reserved: 0,
            };
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_key(
    snap: *const HemoSnapshot,
    node_idx: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let key = node.key(&s.frame.snapshot.tree);
        unsafe { copy_bytes_to_out(key.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_prim(
    snap: *const HemoSnapshot,
    node_idx: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let prim = node.prim(&s.frame.snapshot.tree).unwrap_or("");
        unsafe { copy_bytes_to_out(prim.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_role(
    snap: *const HemoSnapshot,
    node_idx: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let role = node.role(&s.frame.snapshot.tree).unwrap_or("");
        unsafe { copy_bytes_to_out(role.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_child(
    snap: *const HemoSnapshot,
    node_idx: u32,
    child_pos: u32,
    out_child_idx: *mut u32,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_child_idx.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some(NodeId(child_id)) = node.children().get(child_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        unsafe {
            *out_child_idx = *child_id;
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_prop_info(
    snap: *const HemoSnapshot,
    node_idx: u32,
    prop_pos: u32,
    out_info: *mut HemoPropInfo,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_info.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some((_, val)) = node.props.iter().nth(prop_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let mut info = HemoPropInfo::default();
        match val {
            PropValue::Unit => info.kind = HEMO_PROP_UNIT,
            PropValue::Bool(b) => {
                info.kind = HEMO_PROP_BOOL;
                info.bool_val = if *b { 1 } else { 0 };
            }
            PropValue::Int(i) => {
                info.kind = HEMO_PROP_INT;
                info.int_val = *i;
                info.float_val = *i as f64;
            }
            PropValue::Float(f) => {
                info.kind = HEMO_PROP_FLOAT;
                info.float_val = *f;
            }
            PropValue::String(_) | PropValue::Enum(_, _) => {
                info.kind = HEMO_PROP_STRING;
            }
            PropValue::List(items) => {
                info.kind = HEMO_PROP_FLOAT_LIST;
                info.list_len = items.len() as u32;
            }
            PropValue::Style(_) => {
                info.kind = HEMO_PROP_STYLE;
            }
            PropValue::Color(_) | PropValue::Record(_) => {
                info.kind = HEMO_PROP_OTHER;
            }
        }
        unsafe {
            *out_info = info;
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_prop_name(
    snap: *const HemoSnapshot,
    node_idx: u32,
    prop_pos: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some((name_id, _)) = node.props.iter().nth(prop_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let name = s.frame.snapshot.tree.resolve(name_id);
        unsafe { copy_bytes_to_out(name.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_prop_str(
    snap: *const HemoSnapshot,
    node_idx: u32,
    prop_pos: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some((_, val)) = node.props.iter().nth(prop_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let tree = &s.frame.snapshot.tree;
        let text: String = match val {
            PropValue::String(id) => tree.resolve(*id).to_string(),
            PropValue::Int(i) => i.to_string(),
            PropValue::Float(f) => f.to_string(),
            PropValue::Bool(b) => b.to_string(),
            PropValue::Enum(_, variant) => tree.resolve(*variant).to_string(),
            PropValue::Unit => String::new(),
            _ => String::new(),
        };
        unsafe { copy_bytes_to_out(text.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_prop_float_at(
    snap: *const HemoSnapshot,
    node_idx: u32,
    prop_pos: u32,
    elem_idx: u32,
    out_val: *mut f64,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_val.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some((_, PropValue::List(items))) = node.props.iter().nth(prop_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some(item) = items.get(elem_idx as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let val = match item {
            PropValue::Float(f) => *f,
            PropValue::Int(i) => *i as f64,
            _ => return HemoStatus::InvalidArg as i32,
        };
        unsafe {
            *out_val = val;
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_event_name(
    snap: *const HemoSnapshot,
    node_idx: u32,
    ev_pos: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some((name_id, _)) = node.events.iter().nth(ev_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let name = s.frame.snapshot.tree.resolve(name_id);
        unsafe { copy_bytes_to_out(name.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_event_action_id(
    snap: *const HemoSnapshot,
    node_idx: u32,
    ev_pos: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let Some((_, binding)) = node.events.iter().nth(ev_pos as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        let action_id = binding
            .id
            .map(|id| s.frame.snapshot.tree.resolve(id))
            .unwrap_or("");
        unsafe { copy_bytes_to_out(action_id.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_theme_color(
    snap: *const HemoSnapshot,
    dark_mode: u32,
    token_ptr: *const u8,
    token_len: usize,
    out_rgba: *mut u32,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_rgba.is_null() || (token_len > 0 && token_ptr.is_null()) {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let token_bytes = if token_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(token_ptr, token_len) }
        };
        let Ok(token) = std::str::from_utf8(token_bytes) else {
            return HemoStatus::InvalidArg as i32;
        };
        let dark = dark_mode != 0;
        let theme_name = s
            .frame
            .theme_name
            .as_deref()
            .or_else(|| s.frame.themes.themes.first().map(|t| t.name.as_str()));
        let Some(name) = theme_name else {
            return HemoStatus::Empty as i32;
        };
        let Some(rgba) = s.frame.themes.resolve_color(name, token, dark) else {
            return HemoStatus::Empty as i32;
        };
        unsafe {
            *out_rgba = rgba;
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_style(
    snap: *const HemoSnapshot,
    node_idx: u32,
    dark_mode: u32,
    out_style: *mut HemoStyleInfo,
) -> i32 {
    unsafe {
        hemo_snapshot_node_style_for_viewport(
            snap,
            node_idx,
            dark_mode,
            crate::style::DEFAULT_VIEWPORT_W,
            crate::style::DEFAULT_VIEWPORT_H,
            out_style,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_node_style_for_viewport(
    snap: *const HemoSnapshot,
    node_idx: u32,
    dark_mode: u32,
    vp_w: f32,
    vp_h: f32,
    out_style: *mut HemoStyleInfo,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() || out_style.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(node) = node_by_idx(s, node_idx) else {
            return HemoStatus::InvalidArg as i32;
        };
        let w = if vp_w.is_finite() && vp_w > 0.0 {
            vp_w
        } else {
            crate::style::DEFAULT_VIEWPORT_W
        };
        let h = if vp_h.is_finite() && vp_h > 0.0 {
            vp_h
        } else {
            crate::style::DEFAULT_VIEWPORT_H
        };
        let tree = &s.frame.snapshot.tree;
        let info = match node.prop(tree, "style") {
            Some(PropValue::Style(slots)) => crate::style::resolve_style_info_for_viewport(
                slots,
                tree,
                &s.frame.themes,
                dark_mode != 0,
                w,
                h,
            ),
            _ => HemoStyleInfo {
                opacity: 1.0,
                visible: 1,
                ..Default::default()
            },
        };
        unsafe {
            *out_style = info;
        }
        HemoStatus::Ok as i32
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_action_id(
    snap: *const HemoSnapshot,
    action_idx: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(action) = s.frame.snapshot.actions.get(action_idx as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        unsafe { copy_bytes_to_out(action.id.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_action_key(
    snap: *const HemoSnapshot,
    action_idx: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(action) = s.frame.snapshot.actions.get(action_idx as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        unsafe { copy_bytes_to_out(action.key.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_action_event(
    snap: *const HemoSnapshot,
    action_idx: u32,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    ffi_status_guard(|| {
        if snap.is_null() {
            return HemoStatus::InvalidArg as i32;
        }
        let s = unsafe { &*snap };
        let Some(action) = s.frame.snapshot.actions.get(action_idx as usize) else {
            return HemoStatus::InvalidArg as i32;
        };
        unsafe { copy_bytes_to_out(action.event.as_bytes(), out_buf, out_cap, out_len) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn hemo_snapshot_destroy(snap: *mut HemoSnapshot) {
    if snap.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        unsafe {
            drop(Box::from_raw(snap));
        }
        LIVE_SNAPSHOTS.fetch_sub(1, Ordering::Relaxed);
    }));
}
