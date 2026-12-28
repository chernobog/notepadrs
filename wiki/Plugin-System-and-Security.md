# Plugin System & Security Model

Traditional Notepad++ plugins are native Windows DLLs loaded directly into the editor's address space—meaning any compromised or malicious plugin can read SSH keys, install malware, or exfiltrate files silently.

**NotepadRS takes a zero-trust approach.** Plugins are WebAssembly (`.wasm`) modules executed inside a strict, pure-Rust interpreter sandbox with cryptographic supply-chain verification.

---

## Defense-in-Depth Architecture

```mermaid
flowchart TD
    Bundle["Plugin Bundle\n(plugin.toml + plugin.wasm)"]
    Verify["1. Envelope Verification\nSHA-256 + Strict Ed25519\n(notepadrs-plugin-v3)"]
    Lock["2. Lockfile Pinning\n(plugins.lock.json)\nDetects binary swap, key swap,\nor capability escalation"]
    TOCTOU["3. Pre-Run TOCTOU Check\nRe-reads & re-verifies BOTH\nplugin.toml & plugin.wasm on disk"]
    Sandbox["4. wasmi Interpreter Sandbox\n(Background worker thread)\nNo JIT/RWX · No WASI · No FS/Net/OS\nHard Fuel & Memory Ceilings"]
    Host["5. Capability-Gated Host ABI\nDefault-Deny · BiDi/Control Sanitization\nStale-Revision Guard"]

    Bundle --> Verify --> Lock --> TOCTOU --> Sandbox --> Host
```

### 1. Pure-Rust WebAssembly Sandbox (`wasmi`)
- **Binary-only execution**: Production runtime parses binary `.wasm` only (raw `.wat` text is rejected).
- **No JIT / No RWX memory pages**: `wasmi` runs as a pure-Rust bytecode interpreter, eliminating JIT spray and native code-generation attack surfaces.
- **Zero OS / WASI imports**: Every WASI, filesystem, network, environment variable, clock, and process import is rejected at instantiation time. The only import module allowed is `"notepadrs"`.
- **Hard Resource Ceilings**:
  - **Linear Memory**: Default 16 MB, strictly clamped to a hard host ceiling of **32 MB** (`HOST_MAX_MEMORY_MB`).
  - **CPU Fuel Metering**: Default 10,000,000 instructions, strictly clamped to **50,000,000** (`HOST_MAX_FUEL`). Both WASM execution and host-copy operations consume fuel so infinite loops and memory-copy bombs terminate deterministically.
  - **Off-UI-Thread Execution**: Plugins run on a background worker thread so a heavy plugin never freezes the editor. If you edit the tab while a plugin is running, its stale text replacement is safely discarded.

### 2. Full-Envelope Ed25519 Signatures (`notepadrs-plugin-v3`)
Every distributed plugin must be signed with Ed25519 (verified using `ed25519-dalek`'s `verify_strict` to reject malleable/weak signatures). The signed payload binds **all security- and identity-critical metadata**, not just the binary hash:
- Plugin `id`, `name`, `version`, `author`, `description`, and `wasm` filename
- SHA-256 digest of `plugin.wasm`
- Sorted list of requested `capabilities`
- Declared `commands` (`id`, `title`, `export`)
- Resource `limits` (`max_memory_mb`, `max_fuel`)

Changing even one display field, capability, command export, or byte of `plugin.wasm` invalidates the signature immediately.

### 3. Lockfile Pinning (`plugins.lock.json`) & Anti-Privilege-Escalation
Installing a plugin **never** auto-enables it. Every newly installed plugin starts in **`PendingApproval`** until you review its capabilities and click **Approve** in **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`).

Once approved, NotepadRS pins the plugin's SHA-256, signer public key, and approved capabilities in `plugins.lock.json` (written atomically with `0600` permissions on Unix). On every reload and **again immediately before every command execution (TOCTOU protection)**, NotepadRS re-reads both `plugin.toml` and `plugin.wasm` from disk and blocks execution if:
- The `.wasm` hash changed (binary tampering)
- The signer Ed25519 public key changed (account takeover / key swap)
- The plugin requests any capability not previously approved (silent privilege escalation)
- The folder name does not exactly match `manifest.id` (prevents folder shadowing)

### 4. Capability System (Default-Deny)

| Capability | Risk | What It Allows |
|---|---|---|
| `document:read_active` | Low | Read the text of the currently active tab |
| `document:edit_active` | Medium | Replace the text of the currently active tab (always undoable via `Ctrl+Z`) |
| `document:read_metadata` | Low | Read **basename-only** filename, syntax language, and cursor line/column (never full host paths) |
| `selection:read` | Low | Read the currently selected text in the active tab |
| `selection:replace` | Medium | Replace the currently selected text in the active tab |
| `ui:status_notice` | Low | Show a short (≤256 byte) control/BiDi-sanitized notice in the status bar |
| `ui:diagnostics` | Low | Emit up to 256 clickable `(line, col)` diagnostics to the Diagnostics panel |

Notice what is **not** in this table: no filesystem read/write, no arbitrary network access, no shell execution, no clipboard theft, and no access to other open tabs.

---

## Built-in Starter Plugins

NotepadRS ships with four reference plugins under `plugins/`:

### 1. Text Tools (`io.notepadrs.text-tools`)
- **Sort Lines (A -> Z)** and **Sort Lines (Z -> A)**
- **Deduplicate Lines**
- **Remove Blank Lines**
- **Convert to UPPERCASE** and **Convert to lowercase**
- **Show Word & Line Stats**

### 2. JSON & Base64 Tools (`io.notepadrs.json-base64-tools`)
- **Validate JSON (Diagnostics)** — parses JSON and emits clickable `ERROR` (with exact line/column) or `INFO` diagnostics into the bottom Diagnostics panel
- **Pretty-Print JSON** — formats valid JSON with 2-space indentation (reports parse errors in the status notice on invalid JSON)
- **Minify JSON** — strips unnecessary whitespace from valid JSON (reports parse errors in the status notice on invalid JSON)
- **Base64 Encode** / **Base64 Decode**

### 3. Hash, UUID & Encoding Tools (`io.notepadrs.hash-uuid-tools`, zero external deps)
- **Compute SHA-256 Digest** (pure-Rust FIPS 180-4 SHA-256)
- **Compute FNV-1a 64-bit Hash**
- **Generate Deterministic UUIDv5 (DNS)** (RFC 4122 deterministic derivation with zero WASI entropy)
- **Hex Encode** / **Hex Decode**
- **URL Percent-Encode** / **URL Percent-Decode** (RFC 3986)

### 4. Markdown & CSV Tools (`io.notepadrs.markdown-csv-tools`, zero external deps)
- **Generate Markdown Table of Contents** — extracts headings outside fenced code blocks and generates GitHub-style anchor links
- **Align Markdown Tables** — formats GFM pipe tables cleanly while preserving left/center/right alignment markers
- **Convert CSV to Markdown Table** — parses RFC 4180 CSV into an aligned GFM pipe table
- **Validate CSV Columns (Diagnostics)** — checks quote syntax and row column counts, emitting clickable `(line, col)` diagnostics into the Diagnostics panel

*(Tip: When you select text before running a transform command, the plugin operates only on your selection!)*

---

## Managing Plugins in the UI

Open **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`):
- **Install Plugin Folder...**: Copy a local plugin folder (`plugin.toml` + `plugin.wasm`) into NotepadRS's plugin store, inspect its verification status and capability badges, and click **Approve & Enable**.
- **Side-by-Side Upgrade Diff Viewer**: Whenever an already-pinned plugin changes on disk (`BINARY CHANGED`, `SIGNER KEY CHANGED`, or `CAPABILITY ESCALATION`), NotepadRS renders a **Side-by-Side Upgrade Diff (Pinned vs New)** comparing Version, SHA-256 hash, Signer Key (highlighted in red if changed), and `+ added` / `- removed` / `= unchanged` capabilities right above **Re-Approve & Pin**.
- **Signed Registries tab**: Subscribe to remote HTTPS or air-gapped local signed plugin catalogs, check for updates across feeds, and review inline capability diffs before downloading (see [[Signed Registries & Distribution|Signed-Registries-and-Distribution]]).
- **Enable / Disable / Revoke Trust**: Toggle approved plugins off temporarily or click **Revoke Trust** to remove their lockfile pin.
- **Developer Mode (allow unsigned local WASM)**: Disabled by default. Enable it *only* when developing your own unsigned local `.wasm` plugins—every local unsigned plugin still requires explicit per-hash approval and re-approval whenever you recompile it.
- **Safe Mode (`--safe-mode`)**: Launch `notepadrs --safe-mode` to block all plugin execution immediately without deleting any installed plugins.
