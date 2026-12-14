//! Language switching. Its own test binary (own process), because the
//! language is global and the other UI tests expect English.
use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use graphit::app::{AppPaths, GraphitApp};
use graphit::config::Settings;
use graphit::i18n::Language;
use graphit::ssh::secrets::MemoryStore;

fn harness(dir: &std::path::Path, system_locale: &str) -> Harness<'static, GraphitApp> {
    let paths = AppPaths {
        config_dir: dir.join("config"),
        known_hosts: dir.join("known_hosts"),
        ssh_config: dir.join("ssh_config"),
        home: dir.to_path_buf(),
        update_url: "http://127.0.0.1:1/latest".into(),
        system_locale: system_locale.into(),
    };
    let app = GraphitApp::new(paths, Arc::new(MemoryStore::default()));
    let mut h = Harness::builder()
        .with_size([1200.0, 760.0])
        .build_ui_state(|ui, app: &mut GraphitApp| app.frame_ui(ui), app);
    h.run_steps(3);
    h
}

fn saved_language(dir: &std::path::Path) -> Language {
    Settings::load(&dir.join("config").join("settings.toml")).language
}

/// One test on purpose: the steps share the global language.
#[test]
fn language_follows_system_and_switches_at_runtime() {
    // A German system starts in German, any other in English.
    let d = tempfile::tempdir().unwrap();
    let h = harness(d.path(), "de_DE.UTF-8");
    h.get_by_label("Neuer Tab");
    drop(h);
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path(), "fr_FR.UTF-8");
    h.get_by_label("New tab");

    // Switch to German from the command palette: applied at once and saved.
    h.state_mut().open_palette();
    h.run_steps(2);
    h.event(egui::Event::Text("deutsch".into()));
    h.run_steps(6);
    h.get_by_label("Language: Deutsch").click();
    h.run_steps(3);
    h.get_by_label("Neuer Tab");
    assert_eq!(saved_language(d.path()), Language::De);

    // Back to English from the status bar.
    h.get_by_label("DE").click();
    h.run_steps(3);
    h.get_by_label("English").click();
    h.run_steps(3);
    h.get_by_label("New tab");
    assert_eq!(saved_language(d.path()), Language::En);

    // "Automatic" follows the system again (French → English).
    h.get_by_label("EN").click();
    h.run_steps(3);
    h.get_by_label("Automatic (system)").click();
    h.run_steps(3);
    h.get_by_label("New tab");
    assert_eq!(saved_language(d.path()), Language::Auto);
}
