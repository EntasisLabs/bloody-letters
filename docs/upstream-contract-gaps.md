# Upstream Extension Contract Findings (`grapheme` v0.15.0)

Hemoglyph operates entirely within `EntasisLabs/bloody-letters` without modifying Grapheme, `grapheme-ui`, `rndr`, or Blood. During end-to-end verification against `EntasisLabs/grapheme` (`v0.15.0`, commit `24c03dd`), we identified **six concrete architectural limitations** in Grapheme's current `grapheme.capability/v1` and CLI dispatch contracts. Each finding below cites the exact upstream file and line range, documents how Hemoglyph works cleanly around it today, and proposes a minimal, backwards-compatible upstream change.

---

## 1. CLI Positional-Argument Trap Blocks `grapheme <cap> <subcommand> <dir>` from Parent Directories

- **Upstream location:** `grapheme/crates/grapheme-cli/src/main.rs:517-567`
- **Observed behavior:**
  - `grapheme <cap> init <dir>` is special-cased at lines 503–515 and works from any working directory.
  - For every other invocation (`grapheme hemoglyph run my-app`, `grapheme hemoglyph dev my-app`, `grapheme hemoglyph build my-app`), `grapheme-cli` inspects `cap_args[0]` (`"run"`/`"dev"`/`"build"`):
    1. If `cwd.join(first)` does not exist **and** `cwd` has no `grapheme.toml`, line 560 rejects the command **before** launching the capability with: `project directory 'run' does not exist`.
    2. If a directory named `build/` (or `run/` or `dev/`) happens to exist inside the project directory, line 531 mistakes the subcommand for a project directory, sets `project_root = ./build`, and **strips `"build"` from `forwarded_args`**.
    3. Passing a `.gr` file directly (`grapheme hemoglyph app.gr`) fails at line 534 with `project path 'app.gr' is not a directory`.
- **Hemoglyph workaround today:**
  - `grapheme hemoglyph init my-app` works directly from any directory.
  - From a parent directory: `grapheme hemoglyph my-app run` / `dev` / `build` (or `cd my-app && grapheme hemoglyph run|dev|build`).
  - `hemoglyph build` writes bundles to `dist/` instead of `build/` so no `./build` directory ever collides with `grapheme hemoglyph build`.
  - Hemoglyph's CLI parser (`cli.blood`) accepts both `<cmd> [dir|file]` and `[dir] <cmd>`.
- **Proposed upstream change:** Allow `capability.json` `cli` spec to declare `"subcommands": ["run", "dev", "build"]` (or inspect `cap_args[1]` for a project directory when `cap_args[0]` is a declared subcommand). That makes `grapheme hemoglyph run my-app`, `grapheme hemoglyph dev my-app`, and `grapheme hemoglyph build my-app` work identically to `init` from any directory without breaking `grapheme serve my-site --dev`.

---

## 2. No Multi-Platform Binary Selection in `grapheme.capability/v1` or `grapheme install`

- **Upstream locations:**
  - `grapheme/crates/grapheme-runtime/src/capability_mount.rs:44` (`native_bin: Option<String>` — single path, no platform map)
  - `grapheme/crates/grapheme-cli/src/pkg.rs:919-950` (`select_release_asset` — picks the first `.tar.gz`/`.tgz` asset without matching OS/arch)
  - `grapheme/crates/grapheme-cli/src/pkg.rs:1056` (hard 64 MiB download size cap)
- **Observed behavior:**
  - `grapheme install github:EntasisLabs/bloody-letters` downloads whichever `.tar.gz` asset appears first in the GitHub release, regardless of whether the host is `darwin-arm64`, `linux-x86_64`, `linux-arm64`, or `windows-x86_64`.
  - `native_bin` has no per-platform entry (`macos-arm64`, `linux-x86_64`, `windows-x86_64`).
- **Hemoglyph workaround today:**
  - `capability.json` sets `"native_bin": "bin/hemoglyph"`, a POSIX launcher script that detects `uname -s` / `uname -m` and `exec`s `bin/hemoglyph-<os>-<arch>`.
  - Individual native binaries are ~9 MiB (~3 MiB gzipped), so a multi-platform release archive containing macOS arm64 + Linux x86_64 + Linux arm64 stays well under the 64 MiB download limit.
  - Windows native dispatch via `.sh` is not directly executable by `Command::new("bin/hemoglyph")` on Win32 without a `.exe`/`.cmd` platform selector.
- **Proposed upstream change:**
  1. Match host target triples (`darwin-arm64`, `linux-x86_64`, `linux-arm64`, `windows-x86_64`) in `pkg.rs::select_release_asset` when multiple platform tarballs exist, falling back to a universal archive.
  2. Support an optional `native_bins: { "macos-arm64": "...", "linux-x86_64": "...", "windows-x86_64": "..." }` map alongside `native_bin` in `grapheme.capability/v1`.

---

## 3. Bare Package Name `grapheme install hemoglyph` Requires Registry Entry or Hardcoded Fallback

- **Upstream location:** `grapheme/crates/grapheme-cli/src/pkg.rs:32` (`OFFICIAL_GITHUB_FALLBACKS = &[("serve", "EntasisLabs/grapheme-ui")]`) and `pkg.rs:838-905` (`DEFAULT_REGISTRY_URL = "https://grapheme-lang.org/capabilities/index.json"`).
- **Observed behavior:** Running `grapheme install hemoglyph` succeeds only once `hemoglyph` is published in `https://grapheme-lang.org/capabilities/index.json` (or passed via `--registry <url>` / `GRAPHEME_REGISTRY_URL`). Meanwhile `grapheme install github:EntasisLabs/bloody-letters` works immediately once a GitHub Release attaches the tarball + `SHA256SUMS`.
- **Hemoglyph workaround today:** Ship `scripts/pack.sh` + `.github/workflows/release.yml` producing both the release tarball + `SHA256SUMS` (supporting `grapheme install github:EntasisLabs/bloody-letters` directly) and a ready-to-publish registry index stanza for `grapheme-lang.org/capabilities/index.json`.

---

## 4. Fail-Closed Grant Check Blocks `--help` / `--version` Outside a Configured Project

- **Upstream location:** `grapheme/crates/grapheme-cli/src/mount.rs:410-424` and `capability_mount.rs:688-699`.
- **Observed behavior:** Because `kind: "native"` requires `"exec.native"` in `grants.requires`, invoking `grapheme hemoglyph --help` outside a project whose `grapheme.toml` allows `"exec.native"` fails closed before spawning the binary.
- **Proposed upstream change:** Handle `grapheme <cap> --help` / `--version` directly from `capability.json` metadata (`cli.summary`, `version`, `templates`, `grants.requires`) without needing to spawn `native_bin`.

---

## 5. First-Catalog-Wins Without Merging Across Multiple Mounted Capabilities

- **Upstream locations:** `grapheme/crates/grapheme-cli/src/mount.rs:134-144` and `grapheme/crates/grapheme-lsp/src/lib.rs:2973-2978`.
- **Observed behavior:** `discover_mounted_catalogs` picks only the first capability (alphabetically by `BTreeMap` key) that declares `compiler.element_catalog`, and replaces `ElementCatalog::builtin()` completely.
- **Hemoglyph workaround today:** `catalog/v1.json` ships a complete self-contained catalog including all core layout and input elements (`Column`, `Row`, `Stack`, `Grid`, `Text`, `Button`, `TextField`, `Spacer`) compatible with Grapheme's built-in examples.
- **Proposed upstream change:** Support explicit catalog selection per glyph/target or diagnostic reporting when two mounted capabilities declare conflicting `element_catalog`s.

---

## 6. Parameterized Views (`MirView.params`) and Slots (`$slot`/`$fills`) Not Evaluated by `StoreSession`

- **Upstream location:** `grapheme/crates/grapheme-runtime/src/store_session.rs:1430-1455` (`StoreSession::evaluate_node`).
- **Observed behavior:** The Grapheme compiler lowers parameterized views and `$slot`/`$fills` into MIR, and `grapheme-ui` currently works around this with a pre-session MIR expander (`grapheme-ui/src/expand.rs`), whereas `StoreSession` itself evaluates parameterless subviews (such as `Footer` in `examples/view-counter.gr`) directly.
- **Proposed upstream change:** Evaluate `MirView.params` and `$slot`/`$fills` directly inside `grapheme_runtime::StoreSession::evaluate_node` so every independent rendering backend inherits full view composition automatically without duplicating MIR expansion passes.
