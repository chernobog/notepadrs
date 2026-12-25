#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use notepadrs::plugins::manager::PluginManager;
use notepadrs::session::SessionStore;
use notepadrs::ui::NotepadRsApp;

fn main() -> eframe::Result {
    let mut safe_mode = false;
    let mut initial_files: Vec<PathBuf> = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if arg == "--safe-mode" {
            safe_mode = true;
        } else {
            initial_files.push(PathBuf::from(arg));
        }
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NotepadRS")
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([520.0, 340.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "NotepadRS",
        native_options,
        Box::new(move |_cc| {
            Ok(Box::new(NotepadRsApp::with_plugin_manager(
                initial_files,
                SessionStore::default_location(),
                PluginManager::default_location(safe_mode),
            )))
        }),
    )
}
