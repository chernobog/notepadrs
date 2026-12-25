# Signed Registries & Distribution ("Plugin Admin")

NotepadRS includes a built-in **Signed Registries** catalog (inside **Plugin Manager -> Signed Registries**, `Ctrl+Shift+X`) inspired by Notepad++'s Plugin Admin and hardened with **TUF (The Update Framework)** security properties.

---

## Decentralized by Design (No Central Gatekeeper)

NotepadRS **does not** force every plugin through a single centralized approval queue:
- An **official registry** only needs to list CI-built first-party plugins (such as `text-tools` and `json-base64-tools`).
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
    Note over User: Verify Author Ed25519 signature (notepadrs-plugin-v2)<br/>Verify Author public key == registry entry's author_public_key<br/>Verify WASM SHA-256 == registry entry's wasm_sha256<br/>Verify manifest capabilities == registry entry's capabilities
    User->>User: Install into PendingApproval<br/>(User inspects capabilities & clicks Approve)
```

### Security Properties Enforced Automatically

1. **Dual-Key Separation (Registry Key ≠ Author Key)**:
   - The **Registry Key** signs `registry.json` (payload prefix `notepadrs-registry-v1`).
   - Each **Author Key** signs their own `plugin.toml` + `plugin.wasm` (`notepadrs-plugin-v2`).
   - Even if a registry server is compromised, an attacker **cannot** forge a malicious `.wasm` update or escalate a plugin's capabilities without also stealing that plugin author's private Ed25519 key.
2. **Anti-Rollback (`sequence`)**:
   - Every registry update increments a monotonic integer `sequence`. NotepadRS records `last_sequence` in `registries.json` and rejects any catalog with a lower sequence number (blocking downgrade attacks to old vulnerable versions).
3. **Anti-Freeze (`expires_at_unix`)**:
   - Every signed catalog has an expiration timestamp (strictly capped at **≤ 90 days** from `issued_at_unix`). Expired catalogs are refused.
4. **HTTPS-Only & Bounded Downloads**:
   - Plain `http://` URLs and arbitrary local paths are rejected for remote registries and plugin artifacts. Download sizes are strictly capped (`registry.json` ≤ 2 MB, `plugin.toml` ≤ 128 KB, `plugin.wasm` ≤ 16 MB).
5. **Mandatory Local Capability Review**:
   - Installing or updating from a registry **always** places the plugin in `PendingApproval` so you explicitly review its capabilities (and any capability diff on updates) before clicking **Approve**.

---

## For Users: Subscribing to a Signed Registry

1. Open **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`).
2. Switch to the **Signed Registries** tab.
3. Expand **Add Signed Registry**, enter:
   - **Name** (e.g., `My Team Plugins`)
   - **HTTPS URL** pointing to `registry.json`
   - **Pinned Ed25519 Public Key** (64 hex characters provided by the registry maintainer)
4. Click **Add Registry**, then click **Refresh Signed Catalogs**.
5. Browse verified listings and click **Download & Review** (or **Download Update & Review**).
6. Switch to the **Installed** tab, inspect the capability badges, and click **Approve & Pin**.

---

## For Maintainers: Publishing Your Own Signed Registry

You can host a signed registry on any static HTTPS server (like GitHub Pages or a GitHub repo's raw/release assets) using the bundled `notepadrs-plugin-sign` CLI.

### Step 1: Generate Separate Keys (Once)

Keep your **author key** (for signing plugins) and **registry key** (for signing the catalog) separate, stored safely offline or in CI secrets:

```bash
notepadrs-plugin-sign keygen author.key
notepadrs-plugin-sign keygen registry.key
```

*(Both key files are created with `0600` owner-only permissions; never commit `.key` files to git!)*

### Step 2: Build & Sign Your Plugin

```bash
notepadrs-plugin-sign sign path/to/my-plugin author.key
notepadrs-plugin-sign verify path/to/my-plugin
```

Note the printed `SHA-256` and `Public Key` (the author's public key). Upload `plugin.toml` and `plugin.wasm` to an HTTPS URL (for example, a GitHub Release).

### Step 3: Author `registry.json`

Create `registry.json` (set `issued_at_unix` to current Unix time and `expires_at_unix` up to 90 days ahead; increment `sequence` on every publish):

```json
{
  "schema_version": 1,
  "registry_id": "com.example.plugins",
  "name": "Example NotepadRS Plugins",
  "sequence": 1,
  "issued_at_unix": 1766670000,
  "expires_at_unix": 1771854000,
  "entries": [
    {
      "id": "com.example.my-plugin",
      "name": "My Plugin",
      "version": "1.0.0",
      "description": "Transforms text safely inside WASM.",
      "author": "Example Author",
      "manifest_url": "https://example.com/plugins/my-plugin/plugin.toml",
      "wasm_url": "https://example.com/plugins/my-plugin/plugin.wasm",
      "wasm_sha256": "<64-hex-sha256-of-plugin.wasm>",
      "author_public_key": "<64-hex-author-ed25519-pubkey>",
      "capabilities": [
        "document:read_active",
        "document:edit_active",
        "ui:status_notice"
      ],
      "source_repo": "https://github.com/example/my-plugin"
    }
  ]
}
```

### Step 4: Sign & Verify `registry.json`

```bash
notepadrs-plugin-sign sign-registry registry.json registry.key
notepadrs-plugin-sign verify-registry registry.json <registry-public-key-hex>
```

Host the signed `registry.json` over HTTPS and publish the **Registry Public Key** on your README or website so users can subscribe and pin it in NotepadRS.
