#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;

use notepadrs::icon::app_icon;
use notepadrs::ipc;
use notepadrs::plugins::manager::PluginManager;
use notepadrs::session::SessionStore;
use notepadrs::ui::NotepadRsApp;

fn main() -> eframe::Result {
    let mut safe_mode = false;
    let mut new_instance = false;
    let mut initial_files: Vec<PathBuf> = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if arg == "--safe-mode" {
            safe_mode = true;
        } else if arg == "--new-instance" {
            new_instance = true;
        } else {
            initial_files.push(PathBuf::from(arg));
        }
    }

    let session_store = SessionStore::default_location();
    let ipc_server = if !new_instance {
        if ipc::try_forward_to_existing(session_store.root_dir(), &initial_files) {
            // Existing NotepadRS instance accepted our paths & will raise its window.
            return Ok(());
        }
        ipc::start_server(session_store.root_dir()).ok()
    } else {
        None
    };

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NotepadRS")
            .with_icon(Arc::new(app_icon()))
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([520.0, 340.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "NotepadRS",
        native_options,
        Box::new(move |cc| {
            let mut app = NotepadRsApp::with_plugin_manager(
                initial_files,
                session_store,
                PluginManager::default_location(safe_mode),
            );
            if let Some(server) = ipc_server {
                let repaint_ctx = cc.egui_ctx.clone();
                server.set_on_request(move || repaint_ctx.request_repaint());
                app.set_ipc_server(server);
            }
            Ok(Box::new(app))
        }),
    )
}
