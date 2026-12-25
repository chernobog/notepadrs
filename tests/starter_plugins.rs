use std::path::PathBuf;

use notepadrs::plugins::manager::PluginManager;
use notepadrs::plugins::runtime::PluginInput;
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
            },
        )
        .unwrap();
    assert_eq!(out.replacement.unwrap().1, "a\nb\nc\n");

    // 2. Direct PluginManager execution: JSON pretty-print & Base64 round-trip
    let pretty = mgr
        .run_command(
            &json_id,
            "json_pretty",
            &PluginInput {
                document_text: r#"{"b":2,"a":1}"#.to_owned(),
                selection_text: None,
            },
        )
        .unwrap();
    assert!(pretty.replacement.unwrap().1.contains("\n  \"a\": 1"));

    let b64 = mgr
        .run_command(
            &json_id,
            "base64_encode",
            &PluginInput {
                document_text: "NotepadRS!".to_owned(),
                selection_text: None,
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
            },
        )
        .unwrap();
    assert_eq!(decoded.replacement.unwrap().1, "NotepadRS!");

    // 3. Full NotepadRsApp integration with selection-only replacement
    let mut app = NotepadRsApp::with_plugin_manager(vec![], store, mgr);
    app.active_doc_mut().content = "hello world!".to_owned();
    app.active_doc_mut().selection_char_range = Some((6, 11)); // "world"
    app.run_plugin_command(&text_id, "uppercase");
    assert_eq!(app.active_doc().content, "hello WORLD!");
}
