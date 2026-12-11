#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use graphit::app::{AppPaths, GraphitApp};
use graphit::config::Settings;
use graphit::ssh::secrets::KeyringStore;

fn main() -> eframe::Result {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let paths = AppPaths::system();
    let settings = Settings::load(&paths.config_dir.join("settings.toml"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Graphit")
            .with_app_id("graphit")
            .with_inner_size(settings.window_size)
            .with_min_inner_size([720.0, 420.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "Graphit",
        options,
        Box::new(move |_cc| {
            tracing::info!("window created");
            Ok(Box::new(GraphitApp::new(paths, Arc::new(KeyringStore))))
        }),
    )
}
