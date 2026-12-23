# Hemoglyph Architecture

Hemoglyph (`EntasisLabs/bloody-letters`) is a self-contained `grapheme.capability/v1` capability package that renders Grapheme UI applications through Blood's native GPU-accelerated UI toolkit (`pkg/ui` + `pkg/ui/app`), without modifying Grapheme, `grapheme-ui`, `rndr`, or Blood.

## System Pipeline

```text
Grapheme (.gr)
    │
    ▼  grapheme-sdk / grapheme-compiler (validated against catalog/v1.json)
Verified MIR + View IR + ThemeBook
    │
    ▼  grapheme-runtime StoreSession (dedicated "hemoglyph-session" worker thread)
Evaluated EvalTree + Actions + PolicyGuard + FuelBudget
    │
    ↕  Versioned C ABI v1 (include/hemoglyph_abi.h, crates/hemoglyph-bridge staticlib)
    │  • Zero-JSON hot path (set_export_ir(false))
    │  • Explicit linear handles (SessionHandle, SnapshotHandle, CommitHandle)
    │  • Unix non-blocking wake pipe (hemo_session_wake_fd -> ui.app.Shell.fd)
    │
Hemoglyph Blood Layers (blood/packages/)
    ├── hemoglyph_ffi  — C ABI bindings + linear struct handles + EvalTree decoder
    ├── hemoglyph      — Pure-Blood UI model, validator, and pkg/ui projection layer
    └── hemoglyph_app  — Native GPU window lifecycle, dev hot-reload, CLI, AOT preview
    │
    ▼
Blood UI Toolkit (pkg/ui retained 4-phase slab engine: Metal / Vulkan wgpu / D3D12)
    │
    ▼
Native Application
```

## Ownership Boundaries

| Concern | Owner | Mechanism |
|---|---|---|
| Application state, `derive`, mutations, tasks | Grapheme | `grapheme_sdk::GraphemeStoreSession` (no runtime duplication) |
| Capability enforcement & policy guardrails | Grapheme | `PolicyGuard::from_grants` wired from `GRAPHEME_MOUNT_CONTEXT` / `grapheme.toml` |
| Fuel budgets (steps & timeout) | Grapheme | `FuelBudget` on `GraphemeEngine` |
| Layout, GPU rendering, input, focus, window lifecycle | Blood | `pkg/ui` + `pkg/ui/app` (`ui.app.Runner`, `ui.Scene`, `ui.View<HemoMsg>`) |
| Cross-language memory safety | C ABI v1 + Blood linear types | Rust `Box::into_raw` handles wrapped in Blood `linear struct`s (`SessionHandle`, `SnapshotHandle`, `CommitHandle`), statically forcing `.close()` once |

## Versioned C ABI v1 (`include/hemoglyph_abi.h`)

- **Explicit ABI version gate:** `hemo_abi_version()` returns `1`. Both `hemo_session_create` and `hemo_compile_artifact_json` validate `abi_version == HEMO_ABI_VERSION` and fail cleanly with `HEMO_ERR_ABI_MISMATCH` (`1`) on mismatch.
- **Panic isolation:** Every `extern "C"` entrypoint runs inside `std::panic::catch_unwind`, converting unexpected panics into `HEMO_ERR_PANIC` (`99`) without unwinding across FFI.
- **Structured error diagnostics:** Failures populate a thread-local diagnostic JSON report readable via `hemo_last_error_code()` and `hemo_last_error_json(...)` (carrying `code`, `category`, `message`, `help`, `diagnostics` with 1-based line/column spans, and `effects` receipts for capability refusals).
- **Zero-JSON EvalTree hot path:** `StoreSession::set_export_ir(false)` disables per-frame JSON serialization. Blood traverses `HemoSnapshot` directly via typed `@repr(C)` structs (`HemoSnapshotMeta`, `HemoNodeInfo`, `HemoPropInfo`, `HemoStyleInfo`) and caller-owned byte buffers, calling `hemo_snapshot_ir_json` only on demand for debugging or goldens.
- **Handle leak accounting:** `hemo_debug_handle_stats(&HemoHandleStats)` exposes atomic live counts for sessions, snapshots, and commits so both Blood and Rust test suites assert `(0, 0, 0)` live handles at teardown.

## Off-UI-Thread Execution & Async Task Streaming

Blood's `ui.WindowHost` is single-threaded and must stay responsive at native refresh rates, while Grapheme's `StoreSession` is `Send` + `!Sync` and may execute multi-step `task`s with blocking host capabilities.

Hemoglyph bridges the two without blocking the UI thread:

1. `hemo_session_create` spawns a dedicated `"hemoglyph-session"` worker thread in Rust that owns the `GraphemeStoreSession`.
2. In interactive window mode (`run`/`dev`), Blood dispatches user events with `hemo_session_dispatch_action_async`, which enqueues the command and returns immediately.
3. The worker registers `session.set_commit_observer(...)` so intermediate `apply` commits inside multi-step `task`s emit `HEMO_EVENT_STEP` frames immediately (e.g. `"Loading..."`), followed by the final `HEMO_EVENT_COMMIT`.
4. Whenever an event is queued, the Rust worker writes 1 byte to a non-blocking Unix self-pipe (`hemo_session_wake_fd`). Blood registers `sh.fd(wake_fd, .WorkerWake)` on `ui.app.Shell`, waking `ui.app.Runner` from OS sleep immediately with zero busy-polling.

## Element Mapping & Reuse for Future MIR-to-Blood AOT Compilation

Hemoglyph intentionally splits its Blood codebase into a **pure-Blood UI layer** (`blood/packages/hemoglyph`) with **zero FFI dependencies** and a **runtime adapter layer** (`blood/packages/hemoglyph_ffi`):

| `hemoglyph/v1` Element | Blood `pkg/ui` Projection | Supported Props & Events |
|---|---|---|
| `Column` | `v.col(key, box)` | `gap: Int`, `label: String`, `style { ... }` |
| `Row` | `v.row(key, box)` | `gap: Int`, `label: String`, `style { ... }` |
| `Stack` | `v.stack(key, box)` | `label: String`, `style { ... }` |
| `Grid` | `v.grid(key, box, tracks)` | `columns: [Float]` → `ui.GridTrack.fr(n)`, `gap: Int`, `label: String`, `style { ... }` |
| `Text` | `v.text(key, content, style)` | `content: Text`, `role: String` (`title`, `heading`, `label`, `emphasis`, `secondary`, `caption`, `overline`, `code`, `reading`), `style { ... }` |
| `Button` | `v.button_styled(key, label, style, msg)` | `label: String`, `variant: String` (`primary`, `secondary`, `quiet`, `destructive`), `enabled: Bool`; `on click` |
| `TextField` | `v.field(key, label, value, spec, send)` | `value: Text`, `placeholder: String`, `label: String`, `enabled: Bool`; `on change(value: String)`, `on submit(value: String)` |
| `Spacer` | `v.spacer(key, w, h)` | `size: Int` |

Unsupported elements, properties, types, and events are rejected at compile time via `catalog/v1.json` **and** at projection time via `hemoglyph.validate_tree` (`HEMO_E_UNSUPPORTED_ELEMENT`, `HEMO_E_UNSUPPORTED_PROP`, `HEMO_E_INVALID_PROP_TYPE`, `HEMO_E_UNSUPPORTED_EVENT`).

### Future Direction: Direct MIR-to-Blood Source Generation

Because `hemoglyph.HemoTree`, `hemoglyph.HemoNode`, `hemoglyph.StyleSpec`, `hemoglyph.validate_tree`, and `hemoglyph.project_tree` have zero runtime FFI dependencies, direct MIR-to-Blood code generation can target the exact same Blood projection layer without rewriting widget or style semantics:

1. **Today (validated runtime-backed mode):** `Grapheme (.gr)` → `StoreSession` → `HemoSnapshot` → `SnapshotHandle.decode_tree` → `hemoglyph.HemoTree` → `hemoglyph.project_tree`.
2. **Preview (`hemoglyph build --emit-blood`):** `hemoglyph_app/codegen.blood` lowers a validated tree into a standalone Blood module (`dist/generated_view.blood`) constructing `hemoglyph.HemoTree` directly.
3. **Full AOT compilation (next phase):** Lower `MirStore`, `MirMutation`, `MirView` (`$if`, `$for`, expressions), and `MirTheme` into native Blood structs, pure mutation functions, and direct `hemoglyph.project_tree` / `ui.View<Msg>` calls — eliminating the Grapheme interpreter and C ABI bridge entirely for pure-UI native binaries while preserving identical element, layout, and theme semantics.

## Pinned Revisions & Toolchains

| Dependency | Repository | Pinned Version / Commit |
|---|---|---|
| Grapheme CLI & SDK | `EntasisLabs/grapheme` | `v0.15.0` (`24c03ddce1d51d2e9a7e4ca659b20e9f99cbf00d`) |
| Grapheme UI (parity tests only) | `EntasisLabs/grapheme-ui` | `v0.6.0` (`5ecf68a288fd214281b37aaf6e99b238dce309bf`) |
| Blood Compiler & `pkg/ui` | `anomalyco/blood` | `v0.0.20` (`aca318dd3399d2e5fd63f1c4ac201eb34419c615`) |
| Rust Toolchain | `rust-lang/rust` | `stable` (MSRV `1.95`, Edition `2024`) |
