use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use hemoglyph_bridge::ffi::{
    HEMO_ABI_VERSION, HemoNodeInfo, HemoSnapshotMeta, hemo_commit_destroy, hemo_commit_snapshot,
    hemo_session_create, hemo_session_current_snapshot, hemo_session_destroy,
    hemo_session_invoke_action_sync, hemo_snapshot_destroy, hemo_snapshot_meta,
    hemo_snapshot_node_info, hemo_snapshot_node_key, hemo_snapshot_node_prim,
};

const COUNTER_GR: &str = include_str!("../../../examples/counter.gr");

fn generate_feed_source(rows: usize) -> String {
    let mut items = String::new();
    for i in 0..rows {
        if i > 0 {
            items.push_str(",\n");
        }
        items.push_str(&format!(
            "    {{ id: \"item-{i}\", title: \"Row {i}\", likes: {i} }}"
        ));
    }
    format!(
        r#"
struct RowItem {{
  id: String
  title: String
  likes: Int
}}

state Feed {{
  likes_total: Int = 0
  items: [RowItem] = [
{items}
  ]
}}

mutation Like($id: String) on Feed {{
  apply {{ likes_total: $likes_total + 1 }}
}}

view FeedView on Feed {{
  Column(gap: 6) {{
    header: Text("Total likes: {{$likes_total}}")
    for $item in $items key $item.id {{
      Row(gap: 4) {{
        Text($item.title)
        like: Button(label: "Like") {{ on click: Like(id: $item.id) }}
      }}
    }}
  }}
}}

glyph FeedApp on Feed {{
  expose Like
  FeedView
}}
"#
    )
}

fn traverse_snapshot(snap: *mut hemoglyph_bridge::ffi::HemoSnapshot) -> u32 {
    let mut meta = HemoSnapshotMeta::default();
    unsafe { hemo_snapshot_meta(snap, &mut meta) };
    let mut buf = [0u8; 256];
    let mut len = 0usize;
    for idx in 0..meta.node_count {
        let mut info = HemoNodeInfo::default();
        unsafe {
            hemo_snapshot_node_info(snap, idx, &mut info);
            hemo_snapshot_node_key(snap, idx, buf.as_mut_ptr(), buf.len(), &mut len);
            hemo_snapshot_node_prim(snap, idx, buf.as_mut_ptr(), buf.len(), &mut len);
        }
    }
    meta.node_count
}

fn median_ms(samples: &mut [f64]) -> f64 {
    samples.sort_by(|a, b| a.total_cmp(b));
    samples[samples.len() / 2]
}

fn read_self_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            return Some(kb);
        }
    }
    None
}

#[test]
#[ignore = "run explicitly via ./scripts/bench.sh or cargo test --release -- --ignored --nocapture"]
fn benchmark_hemoglyph_startup_memory_and_event_latency() {
    println!("=== Hemoglyph Benchmarks ===");

    // 1. Cold session startup latency (compile + mount + initial zero-JSON snapshot decode)
    let mut startup_samples = Vec::new();
    for _ in 0..7 {
        let t0 = Instant::now();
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
        let _nodes = traverse_snapshot(snap);
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        startup_samples.push(elapsed_ms);
        unsafe {
            hemo_snapshot_destroy(snap);
            hemo_session_destroy(sess);
        }
    }
    println!(
        "bridge_cold_startup_ms (counter.gr, median of 7): {:.3} ms",
        median_ms(&mut startup_samples)
    );

    // 2. Event-to-render latency across 10, 100, and 500 keyed rows
    for rows in [10usize, 100, 500] {
        let src = generate_feed_source(rows);
        let sess = unsafe {
            hemo_session_create(HEMO_ABI_VERSION, src.as_ptr(), src.len(), std::ptr::null(), 0)
        };
        assert!(!sess.is_null());
        let init_snap = unsafe { hemo_session_current_snapshot(sess) };
        let mut action_buf = [0u8; 256];
        let mut action_len = 0usize;
        let rc = unsafe {
            hemoglyph_bridge::ffi::hemo_snapshot_action_id(
                init_snap,
                0,
                action_buf.as_mut_ptr(),
                action_buf.len(),
                &mut action_len,
            )
        };
        assert_eq!(rc, 0);
        let action = action_buf[..action_len].to_vec();
        unsafe { hemo_snapshot_destroy(init_snap) };

        let mut click_samples = Vec::new();
        let mut node_count = 0u32;
        for _ in 0..9 {
            let t0 = Instant::now();
            let commit = unsafe {
                hemo_session_invoke_action_sync(
                    sess,
                    action.as_ptr(),
                    action.len(),
                    std::ptr::null(),
                    0,
                )
            };
            assert!(!commit.is_null());
            let snap = unsafe { hemo_commit_snapshot(commit) };
            node_count = traverse_snapshot(snap);
            click_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
            unsafe {
                hemo_snapshot_destroy(snap);
                hemo_commit_destroy(commit);
            }
        }
        println!(
            "event_to_render_ms ({rows} rows, {node_count} nodes, median of 9): {:.3} ms",
            median_ms(&mut click_samples)
        );
        unsafe { hemo_session_destroy(sess) };
    }

    // 3. Real native Blood binary startup + headless render latency
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bin = repo_root.join("bin/hemoglyph");
    if bin.exists() {
        let mut proc_samples = Vec::new();
        let counter_path = repo_root.join("examples/counter.gr");
        for _ in 0..7 {
            let t0 = Instant::now();
            let out = Command::new(&bin)
                .args(["run", counter_path.to_str().unwrap(), "--headless"])
                .output()
                .expect("run hemoglyph binary");
            assert!(out.status.success());
            proc_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        println!(
            "blood_binary_cold_process_ms (counter.gr --headless, median of 7): {:.3} ms",
            median_ms(&mut proc_samples)
        );
    }

    // 4. Memory footprint
    if let Some(rss_kb) = read_self_rss_kb() {
        println!(
            "conformance_process_rss_mb: {:.2} MiB ({rss_kb} KiB)",
            rss_kb as f64 / 1024.0
        );
    }
}
