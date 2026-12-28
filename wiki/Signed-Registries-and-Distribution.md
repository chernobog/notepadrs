# Signed Registries & Distribution ("Plugin Admin")

NotepadRS includes a built-in **Signed Registries** catalog (inside **Plugin Manager -> Signed Registries**, `Ctrl+Shift+X`) inspired by Notepad++'s Plugin Admin and hardened with **TUF (The Update Framework)** security properties.

---

## Decentralized by Design (No Central Gatekeeper)

NotepadRS **does not** force every plugin through a single centralized approval queue:
- An **official registry** only needs to list CI-built first-party plugins (such as `text-tools`, `json-base64-tools`, `hash-uuid-tools`, and `markdown-csv-tools`).
- **Any independent developer, community, or company** can host their own signed `registry.json` on GitHub Pages, GitHub Releases, or any static HTTPS host and share their `(Registry URL, Ed25519 Public Key)`.
- **Users** choose which registries to trust, pin each registry's public key locally, and still approve every installed plugin's capabilities before it can ever run.

---

## How Dual-Key Verification Works

```mermaid
sequenceDiagram
    participant User as NotepadRS User
    participant Reg as Signed Registry (HTTPS)
    participant Host as Artifact Host (HTTPS / GitHub Releases)

    User->>Reg: Fetch registry.json (HTTPS, ≤ 2 MB)
    Note over User: Verify Registry Ed25519 signature vs pinned key<br/>Verify sequence ≥ last_sequence (anti-rollback)<br/>Verify now ≤ expires_at (anti-freeze, ≤ 90d window)
    User->>Host: Download plugin.toml & plugin.wasm (HTTPS, bounded)
    Note over User: Verify Author Ed25519 signature (notepadrs-plugin-v3)<br/>Verify Author public key == registry entry's author_public_key<br/>Verify WASM SHA-256 == registry entry's wasm_sha256<br/>Verify manifest metadata & capabilities == registry entry
    User->>User: Install without auto-enabling<br/>(PendingApproval on new install, or side-by-side diff on update)
```

### Security Properties Enforced Automatically

1. **Dual-Key Separation (Registry Key ≠ Author Key)**:
   - The **Registry Key** signs `registry.json` (payload prefix `notepadrs-registry-v2`, covering every entry's identity, display metadata, URLs, SHA-256, author key, and capabilities).
   - Each **Author Key** signs their own `plugin.toml` + `plugin.wasm` (`notepadrs-plugin-v3`).
   - Even if a registry server is compromised, an attacker **cannot** forge a malicious `.wasm` update or escalate a plugin's capabilities without also stealing that plugin author's private Ed25519 key.
2. **Anti-Rollback (`sequence`)**:
   - Every registry update increments a monotonic integer `sequence`. NotepadRS records `last_sequence` in `registries.lock.json` and rejects any catalog with a lower sequence number (blocking downgrade attacks to old vulnerable versions).
3. **Anti-Freeze (`expires_at_unix`)**:
   - Every signed catalog has an expiration timestamp (strictly capped at **≤ 90 days** from `issued_at_unix`). Expired catalogs are refused.
4. **HTTPS-Only Remote Fetches & Safe Air-Gapped Local Feeds**:
   - Remote `https://` registries MUST reference **`https://`** artifact URLs only (local/relative paths, plain `http://`, `ftp://`, `file://`, and other schemes are rejected, and HTTPS is enforced across redirects with a 20s timeout).
   - For offline/air-gapped environments, a registry's **Index URL / Path** may also point to a local signed `registry.json` file whose entries reference safe normal relative POSIX paths (no leading `/`, no `\`, no drive prefixes, no `.`/`..`, and no symlinks in any intermediate directory or target) resolved strictly inside that registry's directory.
   - All reads/downloads are strictly size-bounded (`registry.json` ≤ 2 MB, `plugin.toml` ≤ 128 KB, `plugin.wasm` ≤ 16 MB).
5. **Mandatory Local Capability Review**:
   - Nothing executes automatically after downloading: a **new install** enters `PendingApproval` (**Approve & Enable**), while an **update** to an already-pinned plugin enters `BinaryChanged`, `SignerChanged`, or `CapabilityEscalation` with a **Side-by-Side Upgrade Diff** until you explicitly review and click **Re-Approve & Pin**.

---

## For Users: Subscribing to a Signed Registry

1. Open **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`).
2. Switch to the **Signed Registries** tab.
3. Expand **Add Signed Registry**:
   - **Official Starter Registry**: In signed GitHub Release builds, click **`+ Add Official Starter Registry`** (opt-in — zero network requests until clicked + refreshed) to pin `https://github.com/chernobog/notepadrs/releases/latest/download/registry.json` with its embedded Ed25519 public key. When building from source, click **Fill Official Registry URL** and paste the pinned public key from the GitHub Release notes.
   - **Any Community / Private Registry**: Enter **Name** (1–128 printable characters), **Index URL / Path** (`https://.../registry.json` or a local signed `registry.json` path; non-`https://` remote URLs and duplicates are rejected), and **Pinned Public Key** (64 hex characters).
4. Click **Add Registry**, then click **↻ Check for Updates / Refresh Catalogs**.
5. NotepadRS summarizes available updates (`Updates available: N`), flags any pre-download **signer key mismatch**, and displays inline **`+ added` / `- removed` / `= unchanged`** capability diffs on updatable cards. Click **Download & Review** (or **Download Update & Review**).
6. NotepadRS switches to the **Installed** tab—inspect the capability badges (or Side-by-Side Upgrade Diff) and click **Approve & Enable** (for new installs) or **Re-Approve & Pin** (for updates).

---

## For Maintainers: Publishing Your Own Signed Registry

You can host a signed registry on any static HTTPS server (like GitHub Releases or GitHub Pages) using the bundled `notepadrs-plugin-sign` CLI.

### Step 1: Generate Separate Keys (Once)

Keep your **author key** (for signing plugins) and **registry key** (for signing the catalog) separate, stored safely offline or in CI secrets (`PLUGIN_SIGNING_KEY` and `REGISTRY_SIGNING_KEY`):

```bash
notepadrs-plugin-sign keygen author.key
notepadrs-plugin-sign keygen registry.key
# Print the public key for an existing secret key file at any time:
notepadrs-plugin-sign pubkey registry.key
```

*(Both key files are created with `0600` owner-only permissions; never commit `.key` files to git!)*

### Step 2: Build & Sign Your Plugin(s)

```bash
notepadrs-plugin-sign sign path/to/dist/my-plugin author.key
notepadrs-plugin-sign verify path/to/dist/my-plugin
```

### Step 3: Build, Sign & Verify `registry.json` Automatically

Use `notepadrs-plugin-sign build-registry` to scan a directory of verified signed plugin folders, populate every SHA-256 hash, author public key, and capability list automatically (failing closed if any plugin is unsigned or tampered!), and sign the catalog:

```bash
notepadrs-plugin-sign build-registry \
  --registry-id com.example.plugins \
  --name "Example NotepadRS Plugins" \
  --sequence 1 \
  --base-url "https://github.com/example/my-plugins/releases/download/v1.0.0" \
  --flat-assets \
  --source-repo "https://github.com/example/my-plugins" \
  --plugins-dir path/to/dist \
  --key registry.key \
  --out registry.json

notepadrs-plugin-sign verify-registry registry.json <registry-public-key-hex>
```

- Pass `--flat-assets` when uploading flat GitHub Release assets (`<plugin>-plugin.toml` + `<plugin>-plugin.wasm`); omit it for nested static directories (`<plugin>/plugin.toml` + `<plugin>/plugin.wasm`).
- You can also manually author a `registry.json` and sign it with `notepadrs-plugin-sign sign-registry registry.json registry.key`.
- Host the signed `registry.json` over HTTPS and publish the **Registry Public Key** on your README or release notes so users can subscribe and pin it in NotepadRS.
