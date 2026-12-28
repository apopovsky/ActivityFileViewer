#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod export;
mod model;
mod parser;
mod ui;

use std::path::PathBuf;

use app::ActivityViewerApp;

fn main() -> eframe::Result<()> {
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Activity File Viewer — FIT & GPX")
            .with_inner_size([1400.0, 880.0])
            .with_min_inner_size([900.0, 600.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "Activity File Viewer",
        options,
        Box::new(move |cc| Ok(Box::new(ActivityViewerApp::new(cc, initial_file)))),
    )
}
