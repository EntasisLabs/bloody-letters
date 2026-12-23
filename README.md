# Bloody Letters — Hemoglyph

**Native Blood UI for Grapheme.**

Hemoglyph (`hemoglyph`) is an independently installable `grapheme.capability/v1` capability package that renders Grapheme UI applications through [Blood](https://github.com/anomalyco/blood)'s native GPU-accelerated UI toolkit (`pkg/ui`), demonstrating that [Grapheme](https://github.com/EntasisLabs/grapheme) supports independent native rendering ecosystems without modifying Grapheme, `grapheme-ui`, `rndr`, or Blood.

## Architecture

```text
Grapheme (.gr)
    ↓
Verified MIR + View IR   (EntasisLabs/grapheme v0.15.0)
    ↓
Grapheme StoreSession    (dedicated off-UI-thread worker + PolicyGuard)
    ↕
Versioned C ABI v1       (include/hemoglyph_abi.h + crates/hemoglyph-bridge)
    ↕
Hemoglyph (Blood)        (blood/packages/hemoglyph_ffi + hemoglyph + hemoglyph_app)
    ↓
Blood UI Toolkit         (anomalyco/blood v0.0.20 pkg/ui + pkg/ui/app)
    ↓
Native Application       (Metal on macOS · Vulkan/wgpu on Linux · D3D12 on Windows)
```

- **Grapheme** owns application semantics, reactive state, `derive` values, mutations, tasks, and fail-closed capability enforcement (`PolicyGuard` + `FuelBudget`).
- **Blood** owns layout, GPU rendering, input routing, themes, animations, and native window lifecycle.
- **Explicit FFI ownership:** Rust opaque handles (`HemoSession*`, `HemoSnapshot*`, `HemoCommit*`) are wrapped in Blood `linear struct` handles so the Blood compiler statically enforces single-consumption teardown with zero handle leaks.

See [docs/architecture.md](docs/architecture.md) for full details and the shared-mapping path toward future direct MIR-to-Blood AOT compilation, and [docs/upstream-contract-gaps.md](docs/upstream-contract-gaps.md) for documented `grapheme.capability/v1` / CLI contract findings.

## Quickstart

### Install via Grapheme

Once a release tag (`v0.1.0`) is published with `hemoglyph-<version>.tar.gz` and `SHA256SUMS`:

```bash
grapheme install github:EntasisLabs/bloody-letters
```

Or install from a local checkout / packed release archive:

```bash
./scripts/build.sh
./scripts/pack.sh
grapheme install dist/hemoglyph-0.1.0-*.tar.gz --sha256 "$(awk '{print $1}' dist/SHA256SUMS)"
```

### Scaffold, Run, Dev, and Build

```bash
# Scaffold a starter or form project
grapheme hemoglyph init my-app
# (or: grapheme hemoglyph init my-app --template form)

# Run natively (inside project dir)
cd my-app
grapheme hemoglyph run
grapheme hemoglyph dev
grapheme hemoglyph build

# Or from the parent directory (see docs/upstream-contract-gaps.md #1)
grapheme hemoglyph my-app run
grapheme hemoglyph my-app dev
grapheme hemoglyph my-app build

# Headless verification & experimental AOT Blood codegen preview
grapheme hemoglyph run --headless
grapheme hemoglyph build --emit-blood
```

> **Platform status (`v0.1.0`):**
> - **macOS (`arm64`):** Native GPU window (AppKit + Metal) and `--headless` supported.
> - **Linux (`x86_64`):** `--headless`, `init`, `build`, and `--emit-blood` work out of the box. Native Linux windows (`grapheme hemoglyph run` without `--headless`) are currently blocked upstream by [anomalyco/blood#229](https://github.com/anomalyco/blood/issues/229) (Blood's external-package `-fno-gnu-inline-asm` flag rejects `UI_LINUX_DEP_LIB`'s `__asm__` in `pkg/ui/linux/ui_linux.h` whenever Linux Wayland/XCB/wgpu headers are present). See [docs/upstream-contract-gaps.md](docs/upstream-contract-gaps.md#7-blood-linux-pkgui-cannot-compile-native-windows-as-an-external-blood-dependency-anomalycoblood229).

## MVP Capabilities

- **Layouts:** `Column`, `Row`, `Stack`, `Grid` (fractional `columns: [Float]`), `Spacer`
- **Widgets:** `Text` (typography `role`s), `Button` (`variant`s + `enabled` + `on click`), `TextField` (`value`, `placeholder`, `label`, `on change`, `on submit`)
- **Reactive state & derived values:** Full Grapheme `state`, `derive`, `mutation`, and off-UI-thread `task` execution with intermediate commit streaming (`HEMO_EVENT_STEP`)
- **Styling & themes:** `style { ... }` slots and `theme Name { ... dark { ... } }` resolved across light and dark appearances
- **Dev mode:** Non-blocking file watch + `StoreSession::reload` with automatic `StoreCheckpoint` rollback and an in-window diagnostic overlay on error
- **Strict diagnostics:** Unsupported elements, properties, types, and events rejected at both compile time (`catalog/v1.json`) and projection time (`HEMO_E_*`)

## Verification & Benchmarks

Run the complete test suite (Blood `check` + headless `pkg/ui` tests + Rust conformance & `grapheme-ui` parity tests + clean-environment `grapheme install` E2E test):

```bash
./scripts/build.sh
./scripts/test.sh
./scripts/bench.sh
```

Measured on Linux `x86_64` (release build, median of 7–9 iterations):

| Metric | Result |
|---|---|
| Bridge cold startup (`examples/counter.gr` compile + mount + decode) | **0.64 ms** |
| Event-to-render latency (10 rows / 32 nodes) | **0.20 ms** |
| Event-to-render latency (100 rows / 302 nodes) | **1.16 ms** |
| Event-to-render latency (500 rows / 1,502 nodes) | **4.13 ms** |
| Native Blood binary cold process (`--headless` full lifecycle) | **11.85 ms** |
| Native Blood binary peak RSS | **9.25 MiB** |
| Native binary size / compressed capability archive | **9.1 MiB / 3.7 MiB** |

## Repository Layout

```text
├── capability.json                 # grapheme.capability/v1 manifest
├── catalog/v1.json                 # hemoglyph/v1 element catalog
├── bin/hemoglyph                   # Multi-platform native launcher
├── include/hemoglyph_abi.h         # Versioned C11 ABI v1 header
├── crates/
│   ├── hemoglyph-bridge/           # Rust staticlib wrapping grapheme-sdk + worker thread
│   └── hemoglyph-conformance/      # Parity vs grapheme-ui, FFI ownership, capability refusals, benchmarks
├── blood/
│   ├── workspace.blood             # Blood workspace pinned to toolchain 0.0.20
│   └── packages/
│       ├── hemoglyph/              # Pure-Blood UI model, validator & pkg/ui projection (zero FFI)
│       ├── hemoglyph_ffi/          # Blood extern service + linear handle wrappers over C ABI v1
│       └── hemoglyph_app/          # Native GPU desktop app, CLI, dev hot-reload & --emit-blood preview
├── templates/{starter,form}/       # Project templates for `grapheme hemoglyph init`
├── examples/                       # Unmodified Grapheme counter.gr, form-showcase.gr, keyed-list.gr
├── scripts/                        # build.sh, test.sh, bench.sh, pack.sh
└── docs/                           # architecture.md & upstream-contract-gaps.md
```
