use std::cell::RefCell;

use grapheme_runtime::RuntimeError;
use grapheme_sdk::GraphemeSdkError;
use serde::Serialize;

/// Versioned C ABI status codes (must match `include/hemoglyph_abi.h`).
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HemoStatus {
    Ok = 0,
    AbiMismatch = 1,
    InvalidArg = 2,
    BufferTooSmall = 3,
    Compile = 4,
    StaleAction = 5,
    PayloadInvalid = 6,
    CapabilityRefused = 7,
    Runtime = 8,
    FuelExhausted = 9,
    ReloadFailed = 10,
    QueueClosed = 11,
    Empty = 12,
    Io = 13,
    Panic = 99,
}

#[derive(Debug, Clone, Serialize)]
pub struct HemoDiagnosticEntry {
    pub severity: String,
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HemoDiagnosticReport {
    pub code: i32,
    pub category: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<HemoDiagnosticEntry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<serde_json::Value>,
}

impl HemoDiagnosticReport {
    pub fn simple(status: HemoStatus, category: &str, message: impl Into<String>) -> Self {
        Self {
            code: status as i32,
            category: category.to_string(),
            message: message.into(),
            help: None,
            diagnostics: Vec::new(),
            effects: Vec::new(),
        }
    }

    pub fn from_sdk_error(err: &GraphemeSdkError) -> (HemoStatus, Self) {
        let diagnostics: Vec<HemoDiagnosticEntry> = err
            .diagnostics()
            .into_iter()
            .map(|d| HemoDiagnosticEntry {
                severity: d.severity,
                kind: d.kind,
                message: d.message,
                line: d.span.as_ref().map(|s| s.line),
                column: d.span.as_ref().map(|s| s.column),
            })
            .collect();

        let effects: Vec<serde_json::Value> = err
            .task_effects()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|e| serde_json::to_value(e).ok())
            .collect();

        let msg = err.to_string();
        let (status, category, help) = classify_sdk_error(err, &msg);

        (
            status,
            Self {
                code: status as i32,
                category: category.to_string(),
                message: msg,
                help,
                diagnostics,
                effects,
            },
        )
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            format!(
                "{{\"code\":{},\"category\":\"serialization\",\"message\":\"{}\"}}",
                self.code,
                self.message.replace('"', "\\\"")
            )
        })
    }
}

fn classify_sdk_error(
    err: &GraphemeSdkError,
    msg: &str,
) -> (HemoStatus, &'static str, Option<String>) {
    if err.fuel_exhausted().is_some() {
        return (
            HemoStatus::FuelExhausted,
            "fuel_exhausted",
            Some("Increase the session fuel budget or reduce work per action.".to_string()),
        );
    }

    match err {
        GraphemeSdkError::Compiler(_) => (HemoStatus::Compile, "compile", None),
        GraphemeSdkError::Runtime(RuntimeError::FuelExhausted(_)) => {
            (HemoStatus::FuelExhausted, "fuel_exhausted", None)
        }
        GraphemeSdkError::Runtime(RuntimeError::TaskFailed { message, effects }) => {
            let lower = message.to_ascii_lowercase();
            let effect_refused = effects.as_array().is_some_and(|arr| {
                arr.iter().any(|ef| {
                    ef.get("error")
                        .and_then(|v| v.as_str())
                        .is_some_and(is_capability_refusal_text)
                })
            });
            if effect_refused || is_capability_refusal_text(&lower) {
                (
                    HemoStatus::CapabilityRefused,
                    "capability_refused",
                    Some(
                        "Grant the required capability in grapheme.toml [capabilities.hemoglyph] allow list."
                            .to_string(),
                    ),
                )
            } else {
                (HemoStatus::Runtime, "task_failed", None)
            }
        }
        _ => {
            let lower = msg.to_ascii_lowercase();
            if lower.contains("stale_action") || lower.contains("not in the current action list") {
                (
                    HemoStatus::StaleAction,
                    "stale_action",
                    Some(
                        "Re-read the latest snapshot action id before dispatching this event."
                            .to_string(),
                    ),
                )
            } else if lower.contains("payload")
                || lower.contains("missing required")
                || lower.contains("unknown payload")
                || lower.contains("expected string")
                || lower.contains("expected int")
                || lower.contains("expected float")
                || lower.contains("expected bool")
                || lower.contains("must be a json object")
            {
                (
                    HemoStatus::PayloadInvalid,
                    "payload_invalid",
                    Some("Verify the event payload matches the target mutation parameter types.".to_string()),
                )
            } else if is_capability_refusal_text(&lower) {
                (
                    HemoStatus::CapabilityRefused,
                    "capability_refused",
                    Some(
                        "Grant the required capability in grapheme.toml [capabilities.hemoglyph] allow list."
                            .to_string(),
                    ),
                )
            } else {
                (HemoStatus::Runtime, "runtime", None)
            }
        }
    }
}

fn is_capability_refusal_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("policy:")
        || lower.contains("denied")
        || lower.contains("not allowed")
        || lower.contains("disabled")
        || lower.contains("refused")
        || lower.contains("capability")
}

#[derive(Default)]
struct LastErrorSlot {
    code: i32,
    json: String,
}

thread_local! {
    static LAST_ERROR: RefCell<LastErrorSlot> = RefCell::new(LastErrorSlot::default());
}

pub fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        let mut s = slot.borrow_mut();
        s.code = HemoStatus::Ok as i32;
        s.json.clear();
    });
}

pub fn set_last_error(status: HemoStatus, report: HemoDiagnosticReport) {
    let json = report.to_json();
    LAST_ERROR.with(|slot| {
        let mut s = slot.borrow_mut();
        s.code = status as i32;
        s.json = json;
    });
}

pub fn set_simple_error(status: HemoStatus, category: &str, message: impl Into<String>) {
    set_last_error(status, HemoDiagnosticReport::simple(status, category, message));
}

pub fn last_error_code() -> i32 {
    LAST_ERROR.with(|slot| slot.borrow().code)
}

pub fn last_error_json_string() -> String {
    LAST_ERROR.with(|slot| slot.borrow().json.clone())
}
