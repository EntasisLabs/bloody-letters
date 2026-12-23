//! Native host capability provider for `browser.*` tasks used by Grapheme web/site apps.
//!
//! Enables `grapheme-lang.org` pages (`landing.gr`, `docs.gr`, `playground.gr`) to run
//! unchanged as native Hemoglyph desktop applications:
//! - `browser.run_grapheme(source, args)`: compiles and executes Grapheme programs
//!   in-process against the Wasm-safe stdlib profile (`core`, `json`, `csv`, `yaml`, `html`),
//!   refusing ungranted host modules such as `http.get` at step 01.
//! - `browser.location()`: returns the desktop app's active route/query/hash.
//! - `browser.replace_url`, `browser.copy_text`, `browser.encode_share`,
//!   `browser.decode_share`, `browser.share_playground`: native desktop equivalents.

use std::sync::{Arc, Mutex};
use std::time::Instant;

use grapheme_artifact::ExecutionOutcome;
use grapheme_runtime::{
    CapabilityCall, CapabilityHost, EffectKind, ExportedOp, HostCallError, ModuleAbi,
    ModuleManifest, ModuleRegistry, ResourceLimits,
};
use grapheme_sdk::{GraphemeEngine, GraphemeSdkError};
use serde_json::{Map, Value as JsonValue, json};

#[derive(Debug, Clone)]
pub struct DesktopLocation {
    pub origin: String,
    pub pathname: String,
    pub search: String,
    pub hash: String,
}

impl Default for DesktopLocation {
    fn default() -> Self {
        Self {
            origin: "hemoglyph://grapheme-lang.org".to_string(),
            pathname: "/".to_string(),
            search: String::new(),
            hash: String::new(),
        }
    }
}

impl DesktopLocation {
    pub fn from_route(route: &str) -> Self {
        let trimmed = route.trim();
        if trimmed.is_empty() {
            return Self::default();
        }
        let (before_hash, hash) = match trimmed.split_once('#') {
            Some((a, b)) => (a, format!("#{b}")),
            None => (trimmed, String::new()),
        };
        let (path_raw, search) = match before_hash.split_once('?') {
            Some((a, b)) => (a, format!("?{b}")),
            None => (before_hash, String::new()),
        };
        let pathname = if path_raw.is_empty() {
            "/".to_string()
        } else if path_raw.starts_with('/') {
            path_raw.to_string()
        } else {
            format!("/{path_raw}")
        };
        Self {
            origin: "hemoglyph://grapheme-lang.org".to_string(),
            pathname,
            search,
            hash,
        }
    }

    pub fn href(&self) -> String {
        format!("{}{}{}{}", self.origin, self.pathname, self.search, self.hash)
    }
}

/// Shared state for desktop `browser.*` host capability calls in one session.
#[derive(Debug, Default)]
pub struct DesktopBrowserState {
    pub location: Mutex<DesktopLocation>,
    pub last_copied: Mutex<Option<String>>,
}

impl DesktopBrowserState {
    pub fn with_route(route: Option<&str>) -> Arc<Self> {
        let loc = route
            .map(DesktopLocation::from_route)
            .unwrap_or_default();
        Arc::new(Self {
            location: Mutex::new(loc),
            last_copied: Mutex::new(None),
        })
    }
}

/// Register the `browser` host module on `registry` so Grapheme UI tasks invoking
/// `browser.run_grapheme`, `browser.location`, etc. typecheck and dispatch natively.
pub fn register_browser_module(registry: &mut ModuleRegistry) {
    let ops = [
        "run_grapheme",
        "location",
        "replace_url",
        "copy_text",
        "encode_share",
        "decode_share",
        "share_playground",
    ];
    registry.register_host_module(ModuleManifest {
        module_id: "browser".to_string(),
        version: "0.1.0".to_string(),
        abi: ModuleAbi::MirV1,
        entrypoint: "browser".to_string(),
        exported_ops: ops
            .into_iter()
            .map(|op| ExportedOp {
                op: op.to_string(),
                input_schema_ref: None,
                output_schema_ref: None,
                effect: EffectKind::Io,
            })
            .collect(),
        required_capabilities: Vec::new(),
        limits: ResourceLimits {
            max_cpu_ms: 10_000,
            max_memory_mb: 128,
            max_io_bytes: 16 * 1024 * 1024,
            max_network_calls: 0,
        },
    });
}

/// Intercept `browser.*` capability calls; returns `None` for all other modules so
/// Grapheme's `PolicyGuard` and standard runtime handle them normally.
pub fn dispatch_browser_call(
    state: &DesktopBrowserState,
    call: &CapabilityCall,
) -> Option<Result<JsonValue, HostCallError>> {
    let module = call
        .module
        .as_deref()
        .map(str::to_ascii_lowercase)
        .or_else(|| {
            call.capability
                .split('.')
                .next()
                .map(str::to_ascii_lowercase)
        })?;
    if module != "browser" {
        return None;
    }

    let res = match call.op.as_str() {
        "run_grapheme" => {
            let source = arg_str(&call.args, "source").unwrap_or("");
            let args_val = call.args.get("args");
            Ok(run_grapheme_value(source, args_val))
        }
        "location" => {
            let loc = state
                .location
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let example = query_param(&loc.search, "example").unwrap_or_default();
            let decoded = loc
                .hash
                .strip_prefix("#code=")
                .and_then(decode_share_payload);
            let (has_share, share_code, share_args) = match decoded {
                Some((code, args)) => (true, code, args),
                None => (false, String::new(), String::new()),
            };
            Ok(json!({
                "href": loc.href(),
                "pathname": loc.pathname,
                "search": loc.search,
                "hash": loc.hash,
                "example": example,
                "has_share": has_share,
                "share_code": share_code,
                "share_args": share_args,
            }))
        }
        "replace_url" => {
            let example = arg_str(&call.args, "example").filter(|s| !s.is_empty());
            let hash = arg_str(&call.args, "hash").filter(|s| !s.is_empty());
            let url = replace_url(state, example, hash);
            Ok(json!({ "url": url }))
        }
        "copy_text" => {
            let text = arg_str(&call.args, "text").unwrap_or("");
            let ok = copy_to_clipboard(state, text);
            Ok(json!({ "ok": ok }))
        }
        "encode_share" => {
            let source = arg_str(&call.args, "source").unwrap_or("");
            let args = arg_str(&call.args, "args").unwrap_or("");
            let encoded = encode_share_payload(source, args);
            Ok(json!({ "code": encoded }))
        }
        "decode_share" => {
            let raw = arg_str(&call.args, "code")
                .or_else(|| arg_str(&call.args, "hash"))
                .unwrap_or("");
            let trimmed = raw.strip_prefix("#code=").unwrap_or(raw);
            match decode_share_payload(trimmed) {
                Some((source, args)) => Ok(json!({
                    "ok": true,
                    "source": source,
                    "args": args,
                })),
                None => Ok(json!({
                    "ok": false,
                    "source": "",
                    "args": "",
                })),
            }
        }
        "share_playground" => {
            let source = arg_str(&call.args, "source").unwrap_or("");
            let args = arg_str(&call.args, "args").unwrap_or("");
            let encoded = encode_share_payload(source, args);
            let hash = format!("code={encoded}");
            let url = replace_url(state, None, Some(&hash));
            let copied = copy_to_clipboard(state, &url);
            Ok(json!({
                "ok": true,
                "copied": copied,
                "url": url,
                "hash": format!("#{hash}"),
            }))
        }
        other => Err(HostCallError::Fatal(format!(
            "unknown browser capability op 'browser.{other}'"
        ))),
    };
    Some(res)
}

#[derive(Debug, Default)]
struct SafeStdlibHost;

impl CapabilityHost for SafeStdlibHost {
    fn call(&mut self, call: &CapabilityCall) -> Result<JsonValue, HostCallError> {
        let module = call
            .module
            .as_deref()
            .map(str::to_ascii_lowercase)
            .or_else(|| {
                call.capability
                    .split('.')
                    .next()
                    .map(str::to_ascii_lowercase)
            })
            .unwrap_or_default();
        if let Some(out) = grapheme_stdlib::registry::dispatch(&module, &call.op, &call.args) {
            return Ok(out);
        }
        Err(HostCallError::Fatal(format!(
            "capability '{module}.{}' is outside the Wasm stdlib profile; host must provide grapheme.runtime.host.v1::call.capability",
            call.op
        )))
    }
}

fn run_grapheme_value(source: &str, args_val: Option<&JsonValue>) -> JsonValue {
    let started = Instant::now();
    let parsed_args = match args_val {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                serde_json::from_str::<JsonValue>(trimmed)
                    .map(Some)
                    .map_err(|err| format!("invalid args JSON: {err}"))
            }
        }
        Some(other) => Ok(Some(other.clone())),
    };

    let args = match parsed_args {
        Ok(args) => args,
        Err(message) => {
            return error_payload("CLIENT_ERROR", &message, elapsed_ms(started));
        }
    };

    let mut builder = GraphemeEngine::builder()
        .with_strict_stage_b_container_execution(false)
        .with_prefer_stage_b_wasix(false)
        .with_initial_state_current(json!({}))
        .with_host_factory(|| Box::new(SafeStdlibHost));
    if let Some(args) = args {
        builder = builder.with_entrypoint_args(args);
    }
    let engine = builder.build();

    match engine.execute_source(source) {
        Ok(payload) => format_execute_payload(payload, elapsed_ms(started)),
        Err(err) => {
            let code = match &err {
                GraphemeSdkError::Compiler(_) => "COMPILE_ERROR",
                GraphemeSdkError::Runtime(_) => "RUNTIME_ERROR",
                _ => "ENGINE_ERROR",
            };
            error_payload(code, &err.to_string(), elapsed_ms(started))
        }
    }
}

fn format_execute_payload(
    payload: grapheme_sdk::ExecuteResultPayload,
    elapsed_ms: u64,
) -> JsonValue {
    let ok = matches!(payload.execution.outcome, ExecutionOutcome::Succeeded);
    let outcome = match payload.execution.outcome {
        ExecutionOutcome::Succeeded => "succeeded",
        ExecutionOutcome::RetryableFailure => "retryable_failure",
        ExecutionOutcome::FatalFailure => "fatal_failure",
    };

    let pipeline = payload
        .final_state
        .get("pipeline")
        .and_then(JsonValue::as_array)
        .cloned()
        .unwrap_or_default();

    let steps: Vec<JsonValue> = pipeline
        .iter()
        .enumerate()
        .map(|(fallback_idx, entry)| {
            let index = entry
                .get("index")
                .and_then(JsonValue::as_u64)
                .map(|n| n as usize)
                .unwrap_or(fallback_idx);
            let raw_fn = entry
                .get("function_name")
                .and_then(JsonValue::as_str)
                .unwrap_or("main");
            let function_name = if raw_fn.starts_with("__inline") {
                "inline"
            } else {
                raw_fn
            };
            let op = entry.get("op").and_then(JsonValue::as_str).unwrap_or("");
            let step_ok = entry.get("ok").and_then(JsonValue::as_bool).unwrap_or(true);
            let shape = entry
                .get("output")
                .map(shape_of)
                .unwrap_or_else(|| "null".to_string());
            let iter = entry
                .get("iteration_index")
                .and_then(JsonValue::as_u64)
                .map(|n| format!("#{n}"))
                .unwrap_or_default();
            let depth = entry
                .get("call_depth")
                .and_then(JsonValue::as_u64)
                .unwrap_or(0);
            json!({
                "id": format!("step-{index}"),
                "index": index,
                "num": format!("{:02}", index + 1),
                "function_name": function_name,
                "op": op,
                "ok": step_ok,
                "shape": shape,
                "iter": iter,
                "depth": depth,
            })
        })
        .collect();

    let step_count = steps.len();
    let tail_start = step_count.saturating_sub(10);
    let tail_steps: Vec<JsonValue> = steps[tail_start..].to_vec();

    let failed_step = steps
        .iter()
        .find(|step| !step.get("ok").and_then(JsonValue::as_bool).unwrap_or(true))
        .and_then(|step| step.get("index").and_then(JsonValue::as_u64))
        .map(|idx| idx as usize + 1)
        .unwrap_or(0);

    let (phase, status_label, error_code, message) = if ok {
        ("ok", "ok".to_string(), String::new(), String::new())
    } else {
        let code = match payload.execution.outcome {
            ExecutionOutcome::Succeeded => "SUCCEEDED",
            ExecutionOutcome::RetryableFailure => "RETRYABLE_FAILURE",
            ExecutionOutcome::FatalFailure => "FATAL_FAILURE",
        };
        let msg = payload
            .execution
            .message
            .clone()
            .unwrap_or_else(|| "execution did not succeed".to_string());
        if step_count > 0 {
            let step_num = if failed_step > 0 { failed_step } else { 1 };
            (
                "refused",
                format!("refused · step {:02}", step_num),
                code.to_string(),
                msg,
            )
        } else {
            ("error", "failed".to_string(), code.to_string(), msg)
        }
    };

    let current = payload
        .final_state
        .get("current")
        .cloned()
        .unwrap_or(JsonValue::Null);
    let final_state = if ok {
        serde_json::to_string_pretty(&current).unwrap_or_else(|_| "null".to_string())
    } else {
        String::new()
    };

    let lint_warnings: Vec<String> = payload
        .lint_warnings
        .iter()
        .map(|w| {
            serde_json::to_value(w)
                .ok()
                .and_then(|v| {
                    let msg = v.get("message").and_then(JsonValue::as_str)?;
                    let code = v.get("code").and_then(JsonValue::as_str);
                    Some(match code {
                        Some(code) => format!("{code}: {msg}"),
                        None => msg.to_string(),
                    })
                })
                .unwrap_or_else(|| format!("{w:?}"))
        })
        .collect();

    let mut raw_obj = Map::new();
    raw_obj.insert("ok".to_string(), JsonValue::Bool(ok));
    raw_obj.insert(
        "artifact_id".to_string(),
        JsonValue::String(payload.artifact_id.clone()),
    );
    raw_obj.insert(
        "execution".to_string(),
        serde_json::to_value(&payload.execution).unwrap_or(JsonValue::Null),
    );
    raw_obj.insert("final_state".to_string(), payload.final_state);
    if !payload.lint_warnings.is_empty() {
        raw_obj.insert(
            "lint_warnings".to_string(),
            serde_json::to_value(&payload.lint_warnings).unwrap_or(JsonValue::Array(Vec::new())),
        );
    }
    if !ok {
        raw_obj.insert(
            "error".to_string(),
            json!({ "code": error_code, "message": message }),
        );
    }
    let raw_json = serde_json::to_string_pretty(&JsonValue::Object(raw_obj)).unwrap_or_default();

    let step_word = if step_count == 1 { "step" } else { "steps" };
    let steps_summary = format!("{step_count} {step_word} · {elapsed_ms} ms");

    json!({
        "ok": ok,
        "phase": phase,
        "outcome": outcome,
        "status_label": status_label,
        "artifact_id": payload.artifact_id,
        "elapsed_ms": elapsed_ms,
        "elapsed_label": format!("{elapsed_ms} ms"),
        "step_count": step_count,
        "trace_tab": format!("Trace ({step_count})"),
        "steps_summary": steps_summary,
        "failed_step": failed_step,
        "steps": steps,
        "tail_steps": tail_steps,
        "final_state": final_state,
        "raw_json": raw_json,
        "error_code": error_code,
        "message": message,
        "lint_warnings": lint_warnings,
    })
}

fn error_payload(code: &str, message: &str, elapsed_ms: u64) -> JsonValue {
    let raw = json!({
        "ok": false,
        "error": { "code": code, "message": message }
    });
    let raw_json = serde_json::to_string_pretty(&raw).unwrap_or_default();
    json!({
        "ok": false,
        "phase": "error",
        "outcome": "failed",
        "status_label": "failed",
        "artifact_id": "",
        "elapsed_ms": elapsed_ms,
        "elapsed_label": format!("{elapsed_ms} ms"),
        "step_count": 0,
        "trace_tab": "Trace (0)",
        "steps_summary": format!("0 steps · {elapsed_ms} ms"),
        "failed_step": 0,
        "steps": [],
        "tail_steps": [],
        "final_state": "",
        "raw_json": raw_json,
        "error_code": code,
        "message": message,
        "lint_warnings": [],
    })
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

fn shape_of(value: &JsonValue) -> String {
    match value {
        JsonValue::Null => "null".to_string(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Number(n) => n.to_string(),
        JsonValue::String(s) => {
            if s.len() > 28 {
                format!("\"{}…\"", &s[..28])
            } else {
                format!("\"{s}\"")
            }
        }
        JsonValue::Array(items) => format!("[{}]", items.len()),
        JsonValue::Object(map) => {
            let keys: Vec<&str> = map.keys().take(3).map(String::as_str).collect();
            if map.len() > 3 {
                format!("{{{}, …}}", keys.join(", "))
            } else {
                format!("{{{}}}", keys.join(", "))
            }
        }
    }
}

fn arg_str<'a>(args: &'a JsonValue, key: &str) -> Option<&'a str> {
    args.get(key).and_then(JsonValue::as_str)
}

fn replace_url(state: &DesktopBrowserState, example: Option<&str>, hash: Option<&str>) -> String {
    let Ok(mut guard) = state.location.lock() else {
        return String::new();
    };
    guard.search = match example {
        Some(ex) => format!("?example={ex}"),
        None => String::new(),
    };
    guard.hash = match hash {
        Some(h) if h.starts_with('#') => h.to_string(),
        Some(h) => format!("#{h}"),
        None => String::new(),
    };
    guard.href()
}

fn copy_to_clipboard(state: &DesktopBrowserState, text: &str) -> bool {
    if let Ok(mut guard) = state.last_copied.lock() {
        *guard = Some(text.to_string());
    }
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        if let Ok(mut child) = Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            return child.wait().map(|s| s.success()).unwrap_or(false);
        }
    }
    true
}

fn query_param(search: &str, name: &str) -> Option<String> {
    let query = search.strip_prefix('?').unwrap_or(search);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == name
        {
            return Some(v.to_string());
        }
    }
    None
}

fn encode_share_payload(source: &str, args: &str) -> String {
    let json_bytes = serde_json::to_vec(&json!({ "s": source, "a": args })).unwrap_or_default();
    base64url_encode(&json_bytes)
}

fn decode_share_payload(encoded: &str) -> Option<(String, String)> {
    let bytes = base64url_decode(encoded)?;
    let val: JsonValue = serde_json::from_slice(&bytes).ok()?;
    let s = val.get("s")?.as_str()?.to_string();
    let a = val
        .get("a")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_string();
    Some((s, a))
}

fn base64url_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        }
    }
    out
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|&b| b != b'=' && !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut i = 0;
    while i < clean.len() {
        let a = val(clean[i])?;
        let b = val(*clean.get(i + 1)?)?;
        out.push(((a << 2) | (b >> 4)) as u8);
        if let Some(&c_byte) = clean.get(i + 2) {
            let c = val(c_byte)?;
            out.push((((b & 0x0f) << 4) | (c >> 2)) as u8);
            if let Some(&d_byte) = clean.get(i + 3) {
                let d = val(d_byte)?;
                out.push((((c & 0x03) << 6) | d) as u8);
            }
        }
        i += 4;
    }
    Some(out)
}
