use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use notepadrs::plugins::manager::PluginManager;
use notepadrs::plugins::manifest::PluginManifest;
use notepadrs::plugins::registry::{
    now_unix_secs, sign_registry_index, verify_registry_index, RegistryPluginEntry,
    SignedRegistryIndex, VerifiedRegistryBundle, REGISTRY_SCHEMA_VERSION,
};
use notepadrs::plugins::runtime::{DiagnosticSeverity, PluginInput};
use notepadrs::plugins::security::{generate_keypair, sign_plugin, TrustStatus};
use notepadrs::session::SessionStore;
use notepadrs::ui::NotepadRsApp;
use tempfile::tempdir;

/// End-to-end integration test executing the compiled starter WASM plugins inside `wasmi`
/// when `plugins/dist/` has been built and signed.
#[test]
fn starter_wasm_plugins_execute_end_to_end_when_built() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let text_tools_dir = manifest_dir.join("plugins/dist/text-tools");
    let json_tools_dir = manifest_dir.join("plugins/dist/json-base64-tools");

    if !text_tools_dir.join("plugin.wasm").is_file()
        || !json_tools_dir.join("plugin.wasm").is_file()
    {
        // Skip silently in environments that haven't run `plugins/build_plugins.sh`.
        return;
    }

    let tmp = tempdir().unwrap();
    let store = SessionStore::with_root(tmp.path().join("session"));
    let mut mgr = PluginManager::with_root(tmp.path().join("data"), false);
    // Allow local unsigned dist builds in case build_plugins.sh was run without signing.
    mgr.set_developer_mode(true);

    let text_id = mgr.install_from_folder(&text_tools_dir).unwrap();
    let json_id = mgr.install_from_folder(&json_tools_dir).unwrap();
    mgr.approve_plugin(&text_id).unwrap();
    mgr.approve_plugin(&json_id).unwrap();

    // 1. Direct PluginManager execution: sort & dedupe
    let out = mgr
        .run_command(
            &text_id,
            "sort_asc",
            &PluginInput {
                document_text: "cherry\napple\nbanana\n".to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(out.replacement.unwrap().1, "apple\nbanana\ncherry\n");

    let out = mgr
        .run_command(
            &text_id,
            "dedupe_lines",
            &PluginInput {
                document_text: "a\nb\na\nc\nb\n".to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(out.replacement.unwrap().1, "a\nb\nc\n");

    // 2. Direct PluginManager execution: JSON pretty-print, validation diagnostics & Base64 round-trip
    let pretty = mgr
        .run_command(
            &json_id,
            "json_pretty",
            &PluginInput {
                document_text: r#"{"b":2,"a":1}"#.to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(pretty.replacement.unwrap().1.contains("\n  \"a\": 1"));

    let valid_diag = mgr
        .run_command(
            &json_id,
            "json_validate",
            &PluginInput {
                document_text: r#"{"ok": true}"#.to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(valid_diag.diagnostics.len(), 1);
    assert_eq!(valid_diag.diagnostics[0].severity, DiagnosticSeverity::Info);

    let invalid_diag = mgr
        .run_command(
            &json_id,
            "json_validate",
            &PluginInput {
                document_text: "{\n  \"bad\": [1, 2, ]\n}".to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(invalid_diag.diagnostics.len(), 1);
    assert_eq!(
        invalid_diag.diagnostics[0].severity,
        DiagnosticSeverity::Error
    );
    assert_eq!(invalid_diag.diagnostics[0].line, 2);

    let b64 = mgr
        .run_command(
            &json_id,
            "base64_encode",
            &PluginInput {
                document_text: "NotepadRS!".to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    let encoded = b64.replacement.unwrap().1;
    assert_eq!(encoded, "Tm90ZXBhZFJTIQ==");

    let decoded = mgr
        .run_command(
            &json_id,
            "base64_decode",
            &PluginInput {
                document_text: encoded,
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(decoded.replacement.unwrap().1, "NotepadRS!");

    // 3. Full NotepadRsApp integration with selection-only replacement & undo support
    let mut app = NotepadRsApp::with_plugin_manager(vec![], store, mgr);
    app.active_doc_mut().content = "hello world!".to_owned();
    app.active_doc_mut().selection_char_range = Some((6, 11)); // "world"
    app.run_plugin_command(&text_id, "uppercase");
    assert_eq!(app.active_doc().content, "hello WORLD!");

    // 4. End-to-end dual-key signed registry bundle installation (strict mode, developer_mode=false)
    let author_kp = generate_keypair().unwrap();
    let registry_kp = generate_keypair().unwrap();

    let raw_toml = fs::read_to_string(json_tools_dir.join("plugin.toml")).unwrap();
    let wasm_bytes = fs::read(json_tools_dir.join("plugin.wasm")).unwrap();
    let mut manifest = PluginManifest::parse_and_validate(&raw_toml).unwrap();
    let sig_bundle = sign_plugin(&manifest, &wasm_bytes, &author_kp.secret_key_hex).unwrap();
    manifest.sha256 = Some(sig_bundle.sha256.clone());
    manifest.public_key = Some(sig_bundle.public_key.clone());
    manifest.signature = Some(sig_bundle.signature.clone());
    let signed_manifest_raw = toml::to_string_pretty(&manifest).unwrap();

    let now = now_unix_secs();
    let mut index = SignedRegistryIndex {
        schema_version: REGISTRY_SCHEMA_VERSION,
        registry_id: "io.notepadrs.official".to_owned(),
        name: "Official Test Registry".to_owned(),
        sequence: 1,
        issued_at_unix: now.saturating_sub(60),
        expires_at_unix: now + 86_400,
        entries: vec![RegistryPluginEntry {
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            description: manifest.description.clone(),
            author: manifest.author.clone(),
            manifest_url: "https://plugins.notepadrs.dev/json-base64-tools/plugin.toml".to_owned(),
            wasm_url: "https://plugins.notepadrs.dev/json-base64-tools/plugin.wasm".to_owned(),
            wasm_sha256: sig_bundle.sha256.clone(),
            author_public_key: author_kp.public_key_hex.clone(),
            capabilities: manifest
                .capabilities
                .iter()
                .copied()
                .collect::<BTreeSet<_>>(),
            source_repo: Some("https://github.com/chernobog/notepadrs".to_owned()),
        }],
        registry_public_key: None,
        registry_signature: None,
    };
    sign_registry_index(&mut index, &registry_kp.secret_key_hex).unwrap();
    verify_registry_index(&index, &registry_kp.public_key_hex, 1, now).unwrap();

    let strict_tmp = tempdir().unwrap();
    let mut strict_mgr = PluginManager::with_root(strict_tmp.path().join("strict_data"), false);
    assert!(!strict_mgr.developer_mode());

    let bundle = VerifiedRegistryBundle {
        manifest,
        manifest_raw: signed_manifest_raw,
        wasm_bytes,
    };
    let installed_id = strict_mgr.install_verified_bundle(bundle).unwrap();
    assert_eq!(installed_id, "io.notepadrs.json-base64-tools");
    // Must ALWAYS land in PendingApproval so user inspects capabilities before execution.
    assert_eq!(strict_mgr.plugins[0].trust, TrustStatus::PendingApproval);
    strict_mgr.approve_plugin(&installed_id).unwrap();
    assert_eq!(strict_mgr.plugins[0].trust, TrustStatus::Trusted);

    let diag = strict_mgr
        .run_command(
            &installed_id,
            "json_validate",
            &PluginInput {
                document_text: r#"{"signed": true}"#.to_owned(),
                selection_text: None,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(diag.diagnostics.len(), 1);
    assert_eq!(diag.diagnostics[0].severity, DiagnosticSeverity::Info);

    // 5. Hash, UUID & Encoding Tools (zero-dependency WASM)
    let hash_tools_dir = manifest_dir.join("plugins/dist/hash-uuid-tools");
    let md_csv_tools_dir = manifest_dir.join("plugins/dist/markdown-csv-tools");
    if !hash_tools_dir.join("plugin.wasm").is_file()
        || !md_csv_tools_dir.join("plugin.wasm").is_file()
    {
        return;
    }

    let tmp2 = tempdir().unwrap();
    let mut mgr2 = PluginManager::with_root(tmp2.path().join("data2"), false);
    mgr2.set_developer_mode(true);
    let hash_id = mgr2.install_from_folder(&hash_tools_dir).unwrap();
    let md_id = mgr2.install_from_folder(&md_csv_tools_dir).unwrap();
    mgr2.approve_plugin(&hash_id).unwrap();
    mgr2.approve_plugin(&md_id).unwrap();

    // FIPS 180-4 SHA-256 test vector for "abc"
    let sha_out = mgr2
        .run_command(
            &hash_id,
            "sha256",
            &PluginInput {
                document_text: "abc".to_owned(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        sha_out.replacement.unwrap().1,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    // FNV-1a 64-bit empty offset basis & "hello"
    let fnv_out = mgr2
        .run_command(
            &hash_id,
            "fnv1a_64",
            &PluginInput {
                document_text: "hello".to_owned(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(fnv_out.replacement.unwrap().1, "a430d84680aabd0b");

    // RFC 4122 UUIDv5 (DNS namespace) canonical vector for "python.org"
    let uuid_out = mgr2
        .run_command(
            &hash_id,
            "uuid_v5",
            &PluginInput {
                document_text: "python.org".to_owned(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        uuid_out.replacement.unwrap().1,
        "886313e1-3b8a-5372-9b90-0c9aee199e5d"
    );

    // Hex encode & decode round-trip
    let hex_enc = mgr2
        .run_command(
            &hash_id,
            "hex_encode",
            &PluginInput {
                document_text: "Rust!".to_owned(),
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert_eq!(hex_enc, "5275737421");
    let hex_dec = mgr2
        .run_command(
            &hash_id,
            "hex_decode",
            &PluginInput {
                document_text: hex_enc,
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert_eq!(hex_dec, "Rust!");

    // URL percent-encode & decode round-trip
    let url_enc = mgr2
        .run_command(
            &hash_id,
            "url_encode",
            &PluginInput {
                document_text: "a b/c?d=1&e=2".to_owned(),
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert_eq!(url_enc, "a%20b%2Fc%3Fd%3D1%26e%3D2");
    let url_dec = mgr2
        .run_command(
            &hash_id,
            "url_decode",
            &PluginInput {
                document_text: url_enc,
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert_eq!(url_dec, "a b/c?d=1&e=2");

    // 6. Markdown & CSV Tools (zero-dependency WASM + clickable diagnostics)
    let md_sample = "# Intro\n```bash\n# ignored comment\n```\n## Details\n## Details\n";
    let toc_out = mgr2
        .run_command(
            &md_id,
            "md_toc",
            &PluginInput {
                document_text: md_sample.to_owned(),
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert!(toc_out.contains("- [Intro](#intro)"));
    assert!(toc_out.contains("  - [Details](#details)"));
    assert!(toc_out.contains("  - [Details](#details-1)"));
    assert!(!toc_out.contains("ignored comment](#"));

    let raw_table = "| Name | Score |\n|---|---:|\n| Alice | 100 |\n| Bob | 7 |\n";
    let aligned_table = mgr2
        .run_command(
            &md_id,
            "md_format_tables",
            &PluginInput {
                document_text: raw_table.to_owned(),
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert!(aligned_table.contains("| Alice |   100 |"));
    assert!(aligned_table.contains("| Bob   |     7 |"));

    let csv_ok = "name,role,note\nAlice,Admin,\"hello, world\"\nBob,User,ok\n";
    let csv_md = mgr2
        .run_command(
            &md_id,
            "csv_to_md",
            &PluginInput {
                document_text: csv_ok.to_owned(),
                ..Default::default()
            },
        )
        .unwrap()
        .replacement
        .unwrap()
        .1;
    assert!(csv_md.contains("| Alice | Admin | hello, world |"));

    let csv_valid_diag = mgr2
        .run_command(
            &md_id,
            "csv_validate",
            &PluginInput {
                document_text: csv_ok.to_owned(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(csv_valid_diag.diagnostics.len(), 1);
    assert_eq!(
        csv_valid_diag.diagnostics[0].severity,
        DiagnosticSeverity::Info
    );

    let csv_bad = "a,b,c\n1,2,3\nonly_two,cols\n";
    let csv_bad_diag = mgr2
        .run_command(
            &md_id,
            "csv_validate",
            &PluginInput {
                document_text: csv_bad.to_owned(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(csv_bad_diag.diagnostics.len(), 1);
    assert_eq!(
        csv_bad_diag.diagnostics[0].severity,
        DiagnosticSeverity::Error
    );
    assert_eq!(csv_bad_diag.diagnostics[0].line, 3);
}
