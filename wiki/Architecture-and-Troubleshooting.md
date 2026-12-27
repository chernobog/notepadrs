# Architecture & Troubleshooting

---

## Codebase Architecture

NotepadRS is organized into clean, focused Rust modules with **zero `unsafe` code in the host application**:

| Module / Path | Responsibility |
|---|---|
| `src/main.rs` | Native `eframe` entry point, app icon setup, single-instance IPC handoff (`--new-instance` opt-out), CLI file/folder handling, and `--safe-mode` flag |
| `src/ipc.rs` | Cross-platform single-instance loopback TCP IPC authenticated with a `0600` 256-bit CSPRNG token (`instance.lock`) |
| `src/icon.rs` | 2×2 supersampled procedural SDF icon renderer + pure-Rust PNG, ICO, and ICNS encoders |
| `src/diff.rs` | Pure-Rust bounded Myers O(ND) side-by-side line diff engine with adjacent change pairing and hunk tracking |
| `src/document.rs` | Document model, synchronized `ropey::Rope` line/char index, `rope_line`, bookmarks, line movement, language-aware line comments, bounded `UndoHistory`, auto-indent/block-indent, bracket matching, `DiskFingerprint` external-change detection, encoding & EOL round-tripping |
| `src/fs_util.rs` | Hardened I/O utilities: symlink rejection, bounded reads, single-segment filename validation, private `0600`/`0700` atomic writes, and permission-preserving regular-file atomic writes |
| `src/session.rs` | Atomic Notepad++-style session (`session.json`), preferences, bookmarks, recent files, and scratchpad backup (`backups/`) persistence |
| `src/search.rs` | Single-file Find/Replace (literal + regex), Find in Open Tabs, cancellable progress-reporting Find in Files, and symlink/binary-safe atomic Replace in Files engine |
| `src/syntax.rs` | `syntect` syntax highlighter with selectable color themes, 8-entry LRU + O(1) large-file `LayoutJob` cache, search match overlays, and matching bracket highlights |
| `src/plugins/manifest.rs` | Strict `plugin.toml` parser, capability definitions, ID validation, and host resource ceilings |
| `src/plugins/security.rs` | SHA-256 hashing, strict Ed25519 envelope signing/verification (`notepadrs-plugin-v2`), `CapabilityDiff`, and `plugins.lock.json` policy evaluation |
| `src/plugins/registry.rs` | TUF-style signed `registry.json` (`notepadrs-registry-v1`), anti-rollback sequence checks, ≤ 90-day expiry checks, HTTPS-only bounded fetches, and dual-key verification |
| `src/plugins/runtime.rs` | Pure-Rust `wasmi` interpreter sandbox, fuel metering (including host copy operations), linear memory limiter, and capability-gated Host ABI |
| `src/plugins/manager.rs` | Plugin discovery, installation, lockfile persistence, TOCTOU pre-run re-verification, registry store, and Safe Mode |
| `src/bin/notepadrs-plugin-sign.rs` | Ed25519 CLI (`keygen`, `pubkey`, `sign`, `verify`, `build-registry`, `sign-registry`, `verify-registry`) with secret memory zeroization |
| `src/bin/notepadrs-gen-icons.rs` | Deterministic generator producing `notepadrs.png`, `notepadrs.ico`, and `NotepadRS.icns` from `src/icon.rs` |
| `build.rs` | Embeds `assets/packaging/windows/notepadrs.ico` and metadata into `notepadrs.exe` on Windows targets via `winres` |
| `src/ui/` | `egui` UI components (`menu_bar`, `tab_bar`, `editor`, `large_file_view`, `diff_view`, `preferences`, `find_bar`, `search_results`, `diagnostics`, `sidebar`, `quick_switcher`, `command_palette`, `markdown_preview`, `plugin_manager`, `status_bar`) |
| `plugins/` | Zero-dependency `notepadrs-plugin-sdk` and 4 starter WASM plugins (`text-tools`, `json-base64-tools`, `hash-uuid-tools`, `markdown-csv-tools`) |
| `assets/packaging/` | Native icons (`notepadrs.png`, `windows/notepadrs.ico`, `macos/NotepadRS.icns`), Linux `.desktop` entry (`notepadrs.desktop`), and macOS app bundle manifest (`macos/Info.plist`) |

---

## Troubleshooting

### A plugin shows `PENDING APPROVAL`, `BINARY CHANGED`, `SIGNER KEY CHANGED`, `CAPABILITY ESCALATION`, `UNSIGNED BLOCKED`, or `TAMPERED / BLOCKED`
- **New install (`PENDING APPROVAL`)**: Every newly installed plugin (even from a verified signed registry) requires a one-time manual click on **Approve & Enable** in **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`) so you can review its requested capabilities.
- **After updating a plugin**: If a new version changes its `.wasm` hash (`BINARY CHANGED`), signer key (`SIGNER KEY CHANGED`), or adds new capabilities (`CAPABILITY ESCALATION`), `plugins.lock.json` blocks execution and shows a **Side-by-Side Upgrade Diff (Pinned vs New)** until you review the changes and click **Re-Approve & Pin**.
- **Unsigned local plugin (`UNSIGNED BLOCKED`)**: In standard mode, unsigned plugins are blocked. Either sign it with `notepadrs-plugin-sign sign` or enable **Developer Mode (allow unsigned local WASM)** inside Plugin Manager for local testing.
- **Tampered binary or bad signature (`TAMPERED / BLOCKED`)**: Hard-blocked even in Developer Mode; reinstall a clean, properly signed bundle.

### A plugin errored with "exceeded CPU instruction budget" or "exceeded sandbox memory limit"
The plugin attempted to exceed NotepadRS's hard CPU instruction fuel cap (max 50,000,000) or linear memory ceiling (max 32 MB)—for example, due to an infinite loop or a huge input buffer. Try running the command on a smaller text selection instead of an entire multi-megabyte file.

### Registry refresh fails with "Rollback detected" or "Registry index expired"
- **Rollback detected**: The remote server served an older `sequence` number than `last_sequence` pinned in `registries.lock.json`. This protects you against downgrade attacks; contact the registry maintainer if they intentionally reset their counter (or remove and re-add the registry if you trust the reset).
- **Registry index expired**: Signed catalogs expire at most 90 days after issuance (`expires_at_unix`). The registry maintainer needs to re-sign a fresh catalog with an updated timestamp and incremented `sequence`.

### NotepadRS won't start cleanly or a plugin misbehaves
Launch with `--safe-mode` to disable all plugin execution while keeping all your tabs, scratchpads, and installed plugins intact:
```bash
notepadrs --safe-mode
```

### `"<filename>" was modified on disk outside NotepadRS.` banner appears
Another tool edited the file while you had it open.
- Click **Reload from Disk** to pull in the external changes (your previous buffer is saved in Undo history so `Ctrl+Z` still works!).
- Click **Keep Mine** to keep your in-memory buffer and overwrite disk the next time you press `Ctrl+S`.

---

## Automated CI & Security Audits

Every push and pull request runs `.github/workflows/ci.yml`:
- `rustfmt` check
- `cargo-deny` (`deny.toml`) auditing vulnerability advisories, yanked crates, SPDX licenses, and crate sources
- `clippy --target wasm32-unknown-unknown -- -D warnings` on `notepadrs-plugin-sdk` and all 4 starter WASM plugins + starter WASM builds + Ed25519 signing/registry smoke tests + end-to-end integration tests
- Cross-platform `clippy --all-targets -- -D warnings`, `cargo test --all-targets`, and release builds on Linux, macOS, and Windows

Pushing a `v*` tag (e.g. `git tag v0.1.0 && git push origin v0.1.0`) triggers `.github/workflows/release.yml`, packaging Linux (`.tar.gz` + `.desktop` + `.png`), macOS (`.tar.gz` + `NotepadRS.app` with `.icns`), and Windows (`.zip` with embedded `.ico`) release archives, flat starter plugin assets, `LICENSE-MIT`, `LICENSE-APACHE`, `CHANGELOG.md`, and `SHA256SUMS.txt` into a GitHub Release. Configure both `PLUGIN_SIGNING_KEY` (author key) and `REGISTRY_SIGNING_KEY` (registry operator key) repository secrets to sign all 4 starter plugins, publish a dual-key signed `registry.json`, and bake the pinned official registry public key into release builds.
