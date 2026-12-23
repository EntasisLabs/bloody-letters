//! Hemoglyph C ABI bridge over the public Grapheme SDK.
//!
//! Exposes a versioned (`HEMO_ABI_VERSION = 1`), panic-safe C ABI for Blood
//! applications to compile, mount, observe, hot-reload, and dispatch typed
//! events against Grapheme `StoreSession` and `EvalTree` snapshots while
//! keeping all Grapheme execution off the UI thread.

pub mod browser;
pub mod error;
pub mod expand;
pub mod ffi;
pub mod style;
pub mod theme;
pub mod worker;

/// Default `hemoglyph/v1` element catalog embedded into the bridge.
pub const DEFAULT_CATALOG_JSON: &str = include_str!("../../../catalog/v1.json");
