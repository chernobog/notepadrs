---
description: Core engineering, security-by-default, Rust quality, and verification rules for NotepadRS.
---

# NotepadRS Engineering & Security Rules

Apply these standards automatically on every change—never wait to be asked for a security audit or code review.

## 1. Security-by-Default (Design First, Fail Closed)

Before writing code that touches disk I/O, parsing, cryptography, sandboxing, or external input, establish and enforce its security invariants up front.

### Filesystem & Path Safety
- **No untrusted path joins:** Validate any identifier or filename coming from manifests, session files, plugins, or user input with `crate::fs_util::is_safe_single_filename` (or `is_valid_plugin_id`) before joining onto a base directory. Reject `.`, `..`, path separators (`/`, `\`), NUL bytes, and control characters, and assert parent-directory containment.
- **No symlink following on sensitive paths:** Check `fs::symlink_metadata` and reject symlinks before reading/writing plugin bundles, lockfiles, session backups, workspace notes, or key files. Use `crate::fs_util::read_regular_file_bounded`.
- **No unbounded file reads:** Check metadata size *and* bound reads with `Read::take(max_bytes + 1)` to prevent OOM and TOCTOU file-growth attacks.
- **Private atomic writes:** Write sensitive state (session backups, `session.json`, `instance.lock`, `plugins.lock.json`, `registries.lock.json`, private keys) via `crate::fs_util::atomic_write_private` or `create_new_private_file` (`0o700` dirs, CSPRNG temp names, `create_new` + `0o600` files on Unix). Never write with default umask and `chmod` afterward.

### Cryptography & Supply-Chain Integrity
- **Sign all security-relevant metadata:** Ed25519 signatures must cover a domain-separated canonical payload binding identity, version, artifact filename, SHA-256 hash, sorted capabilities, resource limits, and sorted command/export mappings. Reject control characters and newlines in signed fields to prevent delimiter injection.
- **Strict verification & key hygiene:** Always use `VerifyingKey::verify_strict`. Zeroize raw secret key bytes and hex strings after use (`zeroize::Zeroize`).
- **TOCTOU defense:** Re-read and re-verify *both* manifest and `.wasm` binary from disk immediately before executing any plugin command.
- **Fail closed, never silently escalate:** Corrupt lockfiles must fail closed (requiring re-approval) and surface a visible warning. Reject duplicate plugin IDs and require plugin directory basename to equal `manifest.id`. Block execution on hash mismatch, signer key change, binary swap, or newly requested capabilities until explicit user re-approval.

### Sandboxing & Untrusted Input
- **Minimal runtime surface:** Keep `wasmi` restricted to binary `.wasm` validation (do not enable text parsers like `wat` in production dependencies) and enforce the `\0asm` magic header.
- **Host ABI bounds & metering:** Validate guest pointers and lengths against linear memory bounds *before* allocating host memory. Avoid per-call cloning of large buffers; use zero-copy memory access (`data_and_store_mut`) and charge host fuel proportional to calls and bytes copied.
- **Default-deny data exposure:** Do not populate document or selection bytes into sandbox state unless the corresponding read capability is granted.
- **UI & parser safety:** Strip control characters and Unicode BiDi override characters (`\u{200E}`, `\u{200F}`, `\u{202A}..=\u{202E}`, `\u{2066}..=\u{2069}`) from untrusted plugin strings before displaying them. Set explicit compile memory limits on user-supplied regexes (`size_limit`, `dfa_size_limit`).

## 2. Rust & UI Craftsmanship

- **Memory safety:** Do not introduce `unsafe` in host code (only permitted for minimal WASM FFI bindings in `plugins/notepadrs-plugin-sdk`).
- **No panics on runtime input:** Avoid `unwrap()` / `expect()` on file I/O, parsing, user input, or plugin data outside tests. Handle errors explicitly and surface clear messages in the UI.
- **Responsive immediate-mode UI:** Never run blocking filesystem walks or heavy parsing inside `eframe::App::ui` per frame; cache layout/highlighting work and debounce background persistence.
- **Cross-platform portability:** Keep Linux, macOS, and Windows builds pure-Rust with minimal native OS dependencies; handle both LF/CRLF and Unix/Windows path semantics cleanly.
- **Documentation integrity:** Preserve unrelated comments and docstrings; keep modules small, cohesive, and well-named.

## 3. Mandatory Verification Gate (Before Every Commit)

Every feature or bug fix must include tests covering both **normal behavior** and **adversarial / edge cases** (e.g., path traversal, symlink rejection, tampered manifests/binaries, resource exhaustion, capability denial, malformed input).

Run and verify all checks pass with zero warnings before committing:
```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Whenever `src/plugins/`, `plugins/`, or `notepadrs-plugin-sign` changes, also verify the full signed WASM pipeline:
```bash
cargo clippy --manifest-path plugins/notepadrs-plugin-sdk/Cargo.toml --target wasm32-unknown-unknown -- -D warnings
cargo clippy --manifest-path plugins/text-tools/Cargo.toml --target wasm32-unknown-unknown -- -D warnings
cargo clippy --manifest-path plugins/json-base64-tools/Cargo.toml --target wasm32-unknown-unknown -- -D warnings
cargo clippy --manifest-path plugins/hash-uuid-tools/Cargo.toml --target wasm32-unknown-unknown -- -D warnings
cargo clippy --manifest-path plugins/markdown-csv-tools/Cargo.toml --target wasm32-unknown-unknown -- -D warnings
bash plugins/build_plugins.sh
cargo test --test starter_plugins
```

## 4. CI & Repository Hygiene

- GitHub Actions workflows must declare explicit least-privilege `permissions` (default `contents: read`) and a `concurrency` group to prevent redundant queued runs.
- Never commit private keys (`*.key`), local session directories, or build artifacts (`target/`, `plugins/dist/`).
