use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use hemoglyph_bridge::error::HemoStatus;
use hemoglyph_bridge::ffi::{
    HEMO_ABI_VERSION, HemoCommitInfo, HemoEventInfo, HemoHandleStats, HemoNodeInfo,
    HemoSnapshotMeta, hemo_abi_version, hemo_clear_last_error, hemo_commit_destroy,
    hemo_commit_diff_json, hemo_commit_info, hemo_commit_snapshot, hemo_debug_handle_stats,
    hemo_last_error_code, hemo_last_error_json, hemo_session_create, hemo_session_current_snapshot,
    hemo_session_destroy, hemo_session_dispatch_action_async, hemo_session_drain_wake,
    hemo_session_invoke_action_sync, hemo_session_poll_event, hemo_session_reload_sync,
    hemo_session_store_json, hemo_session_wake_fd, hemo_snapshot_action_id, hemo_snapshot_destroy,
    hemo_snapshot_meta, hemo_snapshot_node_child, hemo_snapshot_node_info, hemo_snapshot_node_key,
    hemo_snapshot_node_prim, hemo_snapshot_node_style,
};
use hemoglyph_bridge::style::{HEMO_STYLE_HAS_COLOR, HEMO_STYLE_HAS_FILL, HemoStyleInfo};
use serde_json::Value as JsonValue;

const COUNTER_GR: &str = include_str!("../../../examples/counter.gr");
const FORM_GR: &str = include_str!("../../../examples/form-showcase.gr");
const KEYED_LIST_GR: &str = include_str!("../../../examples/keyed-list.gr");

fn read_ffi_string<F>(mut f: F) -> String
where
    F: FnMut(*mut u8, usize, *mut usize) -> i32,
{
    let mut buf = vec![0u8; 256];
    let mut len: usize = 0;
    let rc = f(buf.as_mut_ptr(), buf.len(), &mut len);
    if rc == HemoStatus::BufferTooSmall as i32 && len > 0 {
        buf.resize(len, 0);
        let rc2 = f(buf.as_mut_ptr(), buf.len(), &mut len);
        assert_eq!(rc2, HemoStatus::Ok as i32);
    } else {
        assert_eq!(rc, HemoStatus::Ok as i32);
    }
    String::from_utf8(buf[..len].to_vec()).expect("valid utf8")
}

fn last_error_json() -> JsonValue {
    let raw = read_ffi_string(|ptr, cap, len| unsafe { hemo_last_error_json(ptr, cap, len) });
    serde_json::from_str(&raw).unwrap_or_else(|_| JsonValue::String(raw))
}

fn assert_zero_leaked_handles() {
    let mut stats = HemoHandleStats::default();
    unsafe { hemo_debug_handle_stats(&mut stats) };
    assert_eq!(
        (stats.live_sessions, stats.live_snapshots, stats.live_commits),
        (0, 0, 0),
        "FFI handle leak detected: {stats:?}"
    );
}

#[test]
fn parity_identical_state_revisions_across_hemoglyph_and_grapheme_ui() {
    // 1. Run Grapheme's counter example UNCHANGED through grapheme-ui (rndr headless harness).
    let mut ui_harness = grapheme_ui::testing::Harness::mount(COUNTER_GR, None)
        .expect("grapheme-ui mounts counter.gr");

    // 2. Run the EXACT SAME counter example through Hemoglyph C ABI bridge.
    let session = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            COUNTER_GR.as_ptr(),
            COUNTER_GR.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!session.is_null(), "hemoglyph session failed: {:?}", last_error_json());

    let snap0 = unsafe { hemo_session_current_snapshot(session) };
    let mut meta0 = HemoSnapshotMeta::default();
    assert_eq!(unsafe { hemo_snapshot_meta(snap0, &mut meta0) }, 0);
    assert_eq!(meta0.revision, 0);
    unsafe { hemo_snapshot_destroy(snap0) };

    let actions = [
        "CounterView/actions/increment#click@1",
        "CounterView/actions/add_five#click@1",
        "CounterView/actions/increment#click@1",
    ];

    for (step, action_id) in actions.iter().enumerate() {
        // Dispatch through grapheme-ui's live GraphemeSurface
        let ui_commit = ui_harness
            .with_surface(|surface, world| surface.invoke_action(world, action_id))
            .expect("grapheme-ui surface access")
            .expect("grapheme-ui invoke_action succeeds");

        // Dispatch through Hemoglyph C ABI
        let h_commit = unsafe {
            hemo_session_invoke_action_sync(
                session,
                action_id.as_ptr(),
                action_id.len(),
                std::ptr::null(),
                0,
            )
        };
        assert!(
            !h_commit.is_null(),
            "hemoglyph step {step} failed: {:?}",
            last_error_json()
        );
        let mut h_info = HemoCommitInfo::default();
        assert_eq!(unsafe { hemo_commit_info(h_commit, &mut h_info) }, 0);
        let h_diff_str =
            read_ffi_string(|ptr, cap, len| unsafe { hemo_commit_diff_json(h_commit, ptr, cap, len) });
        let h_diff: JsonValue = serde_json::from_str(&h_diff_str).expect("valid diff json");
        let ui_diff = serde_json::to_value(
            &ui_commit
                .committed
                .as_ref()
                .expect("ui commit diff")
                .diff,
        )
        .expect("serialize ui diff");

        // Assert identical state revisions and diffs across Hemoglyph and grapheme-ui!
        assert_eq!(
            h_info.revision, ui_commit.revision,
            "revision mismatch at step {step}"
        );
        assert_eq!(h_diff, ui_diff, "diff mismatch at step {step}");

        unsafe { hemo_commit_destroy(h_commit) };
    }

    let h_store_str = read_ffi_string(|ptr, cap, len| unsafe {
        hemo_session_store_json(session, b"Counter".as_ptr(), b"Counter".len(), ptr, cap, len)
    });
    let h_store: JsonValue = serde_json::from_str(&h_store_str).expect("valid store json");
    assert_eq!(h_store["count"], 7);
    assert_eq!(h_store["double"], 14);

    unsafe { hemo_session_destroy(session) };

    // 3. Also verify the compiled Blood native binary (`bin/hemoglyph`) produces identical state revisions!
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bin = repo_root.join("bin/hemoglyph");
    if bin.exists() {
        let out = Command::new(&bin)
            .args([
                "run",
                repo_root.join("examples/counter.gr").to_str().unwrap(),
                "--headless",
                "--action",
                "CounterView/actions/increment#click@1",
                "--action",
                "CounterView/actions/add_five#click@1",
                "--action",
                "CounterView/actions/increment#click@1",
            ])
            .output()
            .expect("spawn hemoglyph blood binary");
        assert!(
            out.status.success(),
            "blood binary failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report: JsonValue =
            serde_json::from_slice(&out.stdout).expect("blood binary JSON report");
        assert_eq!(report["revision"], 3);
        assert_eq!(report["store_state"]["count"], 7);
        assert_eq!(report["store_state"]["double"], 14);
    }
}

#[test]
fn keyed_reconciliation_preserves_stable_keys_across_reorder() {
    let session = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            KEYED_LIST_GR.as_ptr(),
            KEYED_LIST_GR.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!session.is_null(), "{:?}", last_error_json());

    let collect_row_keys = |snap: *mut hemoglyph_bridge::ffi::HemoSnapshot| -> Vec<String> {
        let mut meta = HemoSnapshotMeta::default();
        unsafe { hemo_snapshot_meta(snap, &mut meta) };
        // Find the `BoardView/list` Column node and collect its children's keys in order.
        for idx in 0..meta.node_count {
            let key = read_ffi_string(|p, c, l| unsafe { hemo_snapshot_node_key(snap, idx, p, c, l) });
            if key == "BoardView/list" {
                let mut info = HemoNodeInfo::default();
                unsafe { hemo_snapshot_node_info(snap, idx, &mut info) };
                let mut child_keys = Vec::new();
                for c in 0..info.child_count {
                    let mut child_idx = 0u32;
                    unsafe { hemo_snapshot_node_child(snap, idx, c, &mut child_idx) };
                    let ck = read_ffi_string(|p, cap, l| unsafe {
                        hemo_snapshot_node_key(snap, child_idx, p, cap, l)
                    });
                    child_keys.push(ck);
                }
                return child_keys;
            }
        }
        Vec::new()
    };

    let snap0 = unsafe { hemo_session_current_snapshot(session) };
    let keys0 = collect_row_keys(snap0);
    assert_eq!(
        keys0,
        vec![
            "BoardView/list/$for/alpha/row",
            "BoardView/list/$for/beta/row",
            "BoardView/list/$for/gamma/row"
        ]
    );
    unsafe { hemo_snapshot_destroy(snap0) };

    let act = b"BoardView/controls/$if/reorder#click@1";
    let c1 = unsafe {
        hemo_session_invoke_action_sync(session, act.as_ptr(), act.len(), std::ptr::null(), 0)
    };
    assert!(!c1.is_null(), "{:?}", last_error_json());
    let snap1 = unsafe { hemo_commit_snapshot(c1) };
    let keys1 = collect_row_keys(snap1);
    assert_eq!(
        keys1,
        vec![
            "BoardView/list/$for/gamma/row",
            "BoardView/list/$for/beta/row",
            "BoardView/list/$for/alpha/row"
        ]
    );
    unsafe {
        hemo_snapshot_destroy(snap1);
        hemo_commit_destroy(c1);
        hemo_session_destroy(session);
    }
}

#[test]
fn stale_action_epochs_rejected_preserving_state() {
    // Dynamic bound arg `Add(by: $step)` causes the action epoch to increment after step changes!
    let src = r#"
state Stepper {
  count: Int = 0
  step: Int = 1
}
mutation Advance($by: Int) on Stepper {
  apply { count: $count + $by, step: $step + 1 }
}
view StepperView on Stepper {
  Column {
    go: Button(label: "Go") { on click: Advance(by: $step) }
  }
}
glyph StepperApp on Stepper {
  StepperView
}
"#;
    let session = unsafe {
        hemo_session_create(HEMO_ABI_VERSION, src.as_ptr(), src.len(), std::ptr::null(), 0)
    };
    assert!(!session.is_null(), "{:?}", last_error_json());

    let act1 = b"StepperView/go#click@1";
    let c1 = unsafe {
        hemo_session_invoke_action_sync(session, act1.as_ptr(), act1.len(), std::ptr::null(), 0)
    };
    assert!(!c1.is_null());
    unsafe { hemo_commit_destroy(c1) };

    // Replaying @1 must now fail with HEMO_ERR_STALE_ACTION because bound arg `$step` changed to 2 (@2)!
    let stale = unsafe {
        hemo_session_invoke_action_sync(session, act1.as_ptr(), act1.len(), std::ptr::null(), 0)
    };
    assert!(stale.is_null());
    assert_eq!(hemo_last_error_code(), HemoStatus::StaleAction as i32);

    // Invoking @2 succeeds and advances count from 1 -> 3!
    let act2 = b"StepperView/go#click@2";
    let c2 = unsafe {
        hemo_session_invoke_action_sync(session, act2.as_ptr(), act2.len(), std::ptr::null(), 0)
    };
    assert!(!c2.is_null(), "{:?}", last_error_json());
    let store_str = read_ffi_string(|p, c, l| unsafe {
        hemo_session_store_json(session, b"Stepper".as_ptr(), b"Stepper".len(), p, c, l)
    });
    let store: JsonValue = serde_json::from_str(&store_str).unwrap();
    assert_eq!(store["count"], 3);

    unsafe {
        hemo_commit_destroy(c2);
        hemo_session_destroy(session);
    }
}

#[test]
fn payload_validation_rejects_malformed_wrong_type_unknown_and_missing_keys() {
    let session = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            FORM_GR.as_ptr(),
            FORM_GR.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!session.is_null(), "{:?}", last_error_json());
    let action = b"FormView/fields/name_field#change@1";

    for bad_payload in [
        "{not json",
        "[1, 2, 3]",
        "{}",
        r#"{"wrong_key":"abc"}"#,
        r#"{"value":12345}"#,
    ] {
        let c = unsafe {
            hemo_session_invoke_action_sync(
                session,
                action.as_ptr(),
                action.len(),
                bad_payload.as_ptr(),
                bad_payload.len(),
            )
        };
        assert!(c.is_null(), "expected payload {bad_payload} to be rejected");
        assert_eq!(
            hemo_last_error_code(),
            HemoStatus::PayloadInvalid as i32,
            "payload {bad_payload} produced unexpected error: {:?}",
            last_error_json()
        );
    }

    // Valid payload succeeds.
    let ok_payload = br#"{"value":"Ada"}"#;
    let c_ok = unsafe {
        hemo_session_invoke_action_sync(
            session,
            action.as_ptr(),
            action.len(),
            ok_payload.as_ptr(),
            ok_payload.len(),
        )
    };
    assert!(!c_ok.is_null(), "{:?}", last_error_json());

    unsafe {
        hemo_commit_destroy(c_ok);
        hemo_session_destroy(session);
    }
}

#[test]
fn capability_refusal_enforced_by_grapheme_policy_guard() {
    // Task attempts an outbound HTTP call with zero network grants.
    let src = r#"
state NetState {
  status: String = "idle"
}

task FetchSecret on NetState {
  apply { status: "fetching" }
  http.get(url: "https://forbidden.example.com/secret")
  apply { status: "done" }
}

view NetView on NetState {
  Column {
    status: Text($status)
    go: Button(label: "Fetch") { on click: FetchSecret }
  }
}

glyph NetApp on NetState {
  expose FetchSecret
  NetView
}
"#;
    let cfg = r#"{"grants":[]}"#;
    let session = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            src.as_ptr(),
            src.len(),
            cfg.as_ptr(),
            cfg.len(),
        )
    };
    assert!(!session.is_null(), "{:?}", last_error_json());

    let act = b"NetView/go#click@1";
    let c = unsafe {
        hemo_session_invoke_action_sync(session, act.as_ptr(), act.len(), std::ptr::null(), 0)
    };
    assert!(c.is_null(), "expected PolicyGuard to refuse ungranted http.get");
    assert_eq!(
        hemo_last_error_code(),
        HemoStatus::CapabilityRefused as i32,
        "unexpected error: {:?}",
        last_error_json()
    );
    let err_json = last_error_json();
    assert_eq!(err_json["category"], "capability_refused");

    unsafe { hemo_session_destroy(session) };
}

#[test]
fn theme_light_and_dark_styles_resolve_distinct_colors_via_c_abi() {
    let session = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            FORM_GR.as_ptr(),
            FORM_GR.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!session.is_null(), "{:?}", last_error_json());
    let snap = unsafe { hemo_session_current_snapshot(session) };

    let mut meta = HemoSnapshotMeta::default();
    unsafe { hemo_snapshot_meta(snap, &mut meta) };
    assert_eq!(meta.has_theme, 1);

    let mut light_root = HemoStyleInfo::default();
    let mut dark_root = HemoStyleInfo::default();
    unsafe {
        hemo_snapshot_node_style(snap, meta.root_index, 0, &mut light_root);
        hemo_snapshot_node_style(snap, meta.root_index, 1, &mut dark_root);
    }
    assert_ne!(light_root.has_flags & HEMO_STYLE_HAS_FILL, 0);
    assert_ne!(dark_root.has_flags & HEMO_STYLE_HAS_FILL, 0);
    // Light bg (#f7f5f2ff) != Dark bg (#111318ff)
    assert_eq!(light_root.fill_rgba, 0xF7F5F2FF);
    assert_eq!(dark_root.fill_rgba, 0x111318FF);

    // Check title node color switches light (#18181bff) vs dark (#f4f4f5ff)
    let mut checked_title = false;
    for idx in 0..meta.node_count {
        let key = read_ffi_string(|p, c, l| unsafe { hemo_snapshot_node_key(snap, idx, p, c, l) });
        if key == "FormView/banner/title" {
            let mut l_st = HemoStyleInfo::default();
            let mut d_st = HemoStyleInfo::default();
            unsafe {
                hemo_snapshot_node_style(snap, idx, 0, &mut l_st);
                hemo_snapshot_node_style(snap, idx, 1, &mut d_st);
            }
            assert_ne!(l_st.has_flags & HEMO_STYLE_HAS_COLOR, 0);
            assert_eq!(l_st.color_rgba, 0x18181BFF);
            assert_eq!(d_st.color_rgba, 0xF4F4F5FF);
            checked_title = true;
        }
    }
    assert!(checked_title);

    unsafe {
        hemo_snapshot_destroy(snap);
        hemo_session_destroy(session);
    }
}

#[test]
fn async_off_ui_thread_task_streams_intermediate_step_and_wakes_fd() {
    let src = r#"
state Loader {
  status: String = "idle"
  result: String = ""
}

task LoadData on Loader {
  apply { status: "pending" }
  core.value(value: "loaded-ok")
  apply { status: "ready", result: $current }
}

view LoadView on Loader {
  Column {
    status: Text($status)
    go: Button(label: "Load") { on click: LoadData }
  }
}

glyph LoadApp on Loader {
  expose LoadData
  LoadView
}
"#;
    let session = unsafe {
        hemo_session_create(HEMO_ABI_VERSION, src.as_ptr(), src.len(), std::ptr::null(), 0)
    };
    assert!(!session.is_null(), "{:?}", last_error_json());

    let wake_fd = unsafe { hemo_session_wake_fd(session) };
    #[cfg(unix)]
    assert!(wake_fd >= 0);

    let act = b"LoadView/go#click@1";
    let mut req_id = 0u64;
    let rc = unsafe {
        hemo_session_dispatch_action_async(
            session,
            act.as_ptr(),
            act.len(),
            std::ptr::null(),
            0,
            &mut req_id,
        )
    };
    assert_eq!(rc, HemoStatus::Ok as i32);
    assert_eq!(req_id, 1);

    // Poll until we see the final Commit event (and intermediate Step events from commit_observer).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut saw_step = false;
    let mut saw_commit = false;
    while Instant::now() < deadline && !saw_commit {
        let mut info = HemoEventInfo::default();
        let mut snap = std::ptr::null_mut();
        let poll_rc = unsafe { hemo_session_poll_event(session, &mut info, &mut snap) };
        if poll_rc == HemoStatus::Ok as i32 {
            if info.kind == 1 {
                saw_step = true;
            } else if info.kind == 2 {
                saw_commit = true;
            }
            if !snap.is_null() {
                unsafe { hemo_snapshot_destroy(snap) };
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    unsafe { hemo_session_drain_wake(session) };
    assert!(saw_step, "expected intermediate task commit step event");
    assert!(saw_commit, "expected final commit event");

    let store_str = read_ffi_string(|p, c, l| unsafe {
        hemo_session_store_json(session, b"Loader".as_ptr(), b"Loader".len(), p, c, l)
    });
    let store: JsonValue = serde_json::from_str(&store_str).unwrap();
    assert_eq!(store["status"], "ready");
    assert_eq!(store["result"], "loaded-ok");

    unsafe { hemo_session_destroy(session) };
}

#[test]
fn unsupported_element_and_prop_rejected_at_compile_with_structured_diagnostics() {
    let bad_element = r#"
state S { n: Int = 0 }
view V on S {
  Column {
    WidgetNotInCatalog(label: "nope")
  }
}
glyph App on S { V }
"#;
    let s1 = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            bad_element.as_ptr(),
            bad_element.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(s1.is_null());
    assert_eq!(hemo_last_error_code(), HemoStatus::Compile as i32);
    let err1 = last_error_json();
    assert_eq!(err1["category"], "compile");
    assert!(
        err1["message"]
            .as_str()
            .unwrap_or("")
            .contains("WidgetNotInCatalog")
    );

    let bad_prop = r#"
state S { n: Int = 0 }
view V on S {
  Column {
    Button(label: "ok", unsupported_prop: true)
  }
}
glyph App on S { V }
"#;
    let s2 = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            bad_prop.as_ptr(),
            bad_prop.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(s2.is_null());
    assert_eq!(hemo_last_error_code(), HemoStatus::Compile as i32);
    let err2 = last_error_json();
    assert!(
        err2["message"]
            .as_str()
            .unwrap_or("")
            .contains("unsupported_prop")
    );
}

#[test]
fn ffi_ownership_and_error_boundaries_zero_leaks_under_stress() {
    assert_eq!(hemo_abi_version(), HEMO_ABI_VERSION);

    // Null destroy calls must be safe no-ops.
    unsafe {
        hemo_session_destroy(std::ptr::null_mut());
        hemo_snapshot_destroy(std::ptr::null_mut());
        hemo_commit_destroy(std::ptr::null_mut());
    }

    // Wrong ABI version must fail cleanly without leaking.
    let bad = unsafe {
        hemo_session_create(99, COUNTER_GR.as_ptr(), COUNTER_GR.len(), std::ptr::null(), 0)
    };
    assert!(bad.is_null());
    assert_eq!(hemo_last_error_code(), HemoStatus::AbiMismatch as i32);
    hemo_clear_last_error();
    assert_eq!(hemo_last_error_code(), HemoStatus::Ok as i32);

    // Stress create -> snapshot -> invoke -> reload -> destroy.
    for _ in 0..20 {
        let sess = unsafe {
            hemo_session_create(
                HEMO_ABI_VERSION,
                COUNTER_GR.as_ptr(),
                COUNTER_GR.len(),
                std::ptr::null(),
                0,
            )
        };
        assert!(!sess.is_null());

        let snap = unsafe { hemo_session_current_snapshot(sess) };
        let mut meta = HemoSnapshotMeta::default();
        unsafe { hemo_snapshot_meta(snap, &mut meta) };
        for idx in 0..meta.node_count {
            let _prim = read_ffi_string(|p, c, l| unsafe { hemo_snapshot_node_prim(snap, idx, p, c, l) });
        }
        unsafe { hemo_snapshot_destroy(snap) };

        let act = b"CounterView/actions/increment#click@1";
        let commit = unsafe {
            hemo_session_invoke_action_sync(sess, act.as_ptr(), act.len(), std::ptr::null(), 0)
        };
        assert!(!commit.is_null());
        let snap2 = unsafe { hemo_commit_snapshot(commit) };
        unsafe {
            hemo_snapshot_destroy(snap2);
            hemo_commit_destroy(commit);
        }

        // Reload valid + invalid
        let rc_ok = unsafe { hemo_session_reload_sync(sess, COUNTER_GR.as_ptr(), COUNTER_GR.len()) };
        assert_eq!(rc_ok, HemoStatus::Ok as i32);
        let rc_bad = unsafe { hemo_session_reload_sync(sess, b"invalid".as_ptr(), 7) };
        assert_ne!(rc_bad, HemoStatus::Ok as i32);

        unsafe { hemo_session_destroy(sess) };
    }

    assert_zero_leaked_handles();
}

#[test]
fn grapheme_site_pages_expand_and_run_browser_capabilities() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../templates/site");

    // 1. Landing page: expands LinkList/PageSection, runs Init -> live browser.run_grapheme
    let landing_src = std::fs::read_to_string(root.join("landing.gr")).expect("read landing.gr");
    let sess = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            landing_src.as_ptr(),
            landing_src.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!sess.is_null(), "landing.gr failed: {:?}", last_error_json());
    let snap = unsafe { hemo_session_current_snapshot(sess) };
    let mut meta = HemoSnapshotMeta::default();
    unsafe { hemo_snapshot_meta(snap, &mut meta) };
    assert!(meta.node_count > 100, "expected expanded landing tree, got {}", meta.node_count);
    let site_json = read_ffi_string(|p, c, l| unsafe {
        hemo_session_store_json(sess, b"Site".as_ptr(), 4, p, c, l)
    });
    let site_val: serde_json::Value = serde_json::from_str(&site_json).expect("parse Site json");
    assert!(
        site_val["hero_runs"].as_i64().unwrap_or(0) >= 1,
        "expected Init to execute browser.run_grapheme for hero, got site={site_val}"
    );
    assert_eq!(site_val["hero"]["ok"], true);
    assert_eq!(site_val["refusal"]["ok"], false);
    assert_eq!(site_val["refusal"]["phase"], "refused");
    let mut saw_lede_margin = false;
    let mut saw_wrap_foot = false;
    for idx in 0..meta.node_count {
        let key = read_ffi_string(|p, c, l| unsafe { hemo_snapshot_node_key(snap, idx, p, c, l) });
        if key.ends_with("/lede") {
            let mut st = HemoStyleInfo::default();
            unsafe { hemo_snapshot_node_style(snap, idx, 0, &mut st) };
            assert_ne!(st.has_flags & hemoglyph_bridge::style::HEMO_STYLE_HAS_MARGIN, 0);
            assert!(st.margin_top > 15.0 && st.margin_bottom > 20.0);
            saw_lede_margin = true;
        }
        if key.ends_with("/foot") {
            let mut st = HemoStyleInfo::default();
            unsafe { hemo_snapshot_node_style(snap, idx, 0, &mut st) };
            assert_ne!(st.has_flags & hemoglyph_bridge::style::HEMO_STYLE_WRAP, 0);
            saw_wrap_foot = true;
        }
    }
    assert!(saw_lede_margin, "expected Hero/lede numeric margin in landing.gr");
    assert!(saw_wrap_foot, "expected ReleaseRun/foot wrap flag in landing.gr");
    unsafe {
        hemo_snapshot_destroy(snap);
        hemo_session_destroy(sess);
    }

    // 2. Playground page with ?example=csv route: Init loads csv example and executes it!
    let pg_src = std::fs::read_to_string(root.join("playground.gr")).expect("read playground.gr");
    let cfg = r#"{"location":"/playground?example=csv"}"#;
    let pg_sess = unsafe {
        hemo_session_create(
            HEMO_ABI_VERSION,
            pg_src.as_ptr(),
            pg_src.len(),
            cfg.as_ptr(),
            cfg.len(),
        )
    };
    assert!(!pg_sess.is_null(), "playground.gr failed: {:?}", last_error_json());
    let pg_json = read_ffi_string(|p, c, l| unsafe {
        hemo_session_store_json(pg_sess, b"Playground".as_ptr(), 10, p, c, l)
    });
    let pg_val: serde_json::Value = serde_json::from_str(&pg_json).expect("parse Playground json");
    assert_eq!(pg_val["active_id"], "csv", "expected ?example=csv to load csv snippet");
    assert!(
        pg_val["source"].as_str().unwrap_or("").contains("ActivePeople"),
        "expected csv source to be loaded"
    );

    // Find the Run button action in the Playground snapshot and invoke it live!
    let pg_snap = unsafe { hemo_session_current_snapshot(pg_sess) };
    let mut pg_meta = HemoSnapshotMeta::default();
    unsafe { hemo_snapshot_meta(pg_snap, &mut pg_meta) };
    let mut run_action_id = None;
    for ai in 0..pg_meta.action_count {
        let aid = read_ffi_string(|p, c, l| unsafe { hemo_snapshot_action_id(pg_snap, ai, p, c, l) });
        if aid.contains("/run_btn#click@") {
            run_action_id = Some(aid);
            break;
        }
    }
    unsafe { hemo_snapshot_destroy(pg_snap) };
    let run_aid = run_action_id.expect("expected Playground Run button action");
    let run_commit = unsafe {
        hemo_session_invoke_action_sync(
            pg_sess,
            run_aid.as_ptr(),
            run_aid.len(),
            std::ptr::null(),
            0,
        )
    };
    assert!(!run_commit.is_null(), "Playground Run failed: {:?}", last_error_json());
    unsafe { hemo_commit_destroy(run_commit) };

    let pg_after_json = read_ffi_string(|p, c, l| unsafe {
        hemo_session_store_json(pg_sess, b"Playground".as_ptr(), 10, p, c, l)
    });
    let pg_after: serde_json::Value = serde_json::from_str(&pg_after_json).expect("parse Playground after Run");
    assert_eq!(pg_after["has_run"], true, "expected Run to mark has_run=true");
    assert_eq!(pg_after["run"]["ok"], true, "expected csv snippet to succeed: {pg_after}");
    let final_state = pg_after["run"]["final_state"].as_str().unwrap_or("");
    assert!(
        final_state.contains("Ada") && final_state.contains("Sam"),
        "expected filtered CSV names Ada and Sam, got: {final_state}"
    );
    unsafe { hemo_session_destroy(pg_sess) };

    // 3. Docs & NotFound pages mount cleanly
    for page in ["docs.gr", "not_found.gr"] {
        let src = std::fs::read_to_string(root.join(page)).expect("read site page");
        let s = unsafe {
            hemo_session_create(
                HEMO_ABI_VERSION,
                src.as_ptr(),
                src.len(),
                std::ptr::null(),
                0,
            )
        };
        assert!(!s.is_null(), "{page} failed: {:?}", last_error_json());
        unsafe { hemo_session_destroy(s) };
    }

    assert_zero_leaked_handles();
}

