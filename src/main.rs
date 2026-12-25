#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;

use notepadrs::session::SessionStore;
use notepadrs::ui::NotepadRsApp;

fn main() -> eframe::Result {
    let initial_files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();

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
            Ok(Box::new(NotepadRsApp::new(
                initial_files,
                SessionStore::default_location(),
            )))
        }),
    )
}
