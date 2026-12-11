use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use graphit::app::{AppPaths, GraphitApp};
use graphit::config::{Session, SessionStore};
use graphit::ssh::secrets::MemoryStore;
use uuid::Uuid;

pub fn paths(dir: &std::path::Path) -> AppPaths {
    AppPaths {
        config_dir: dir.join("config"),
        known_hosts: dir.join("known_hosts"),
        ssh_config: dir.join("ssh_config"),
        home: dir.to_path_buf(),
    }
}

fn seed(dir: &std::path::Path) {
    let mut store = SessionStore::load(&dir.join("config").join("sessions.toml")).store;
    for (name, group) in [("web-01", "Produktion"), ("pi-nas", "Homelab")] {
        store.upsert(Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group: group.into(),
            host: format!("{name}.lan"),
            port: 22,
            user: "deploy".into(),
            identity_file: None,
            color: "#e5484d".into(),
            via: vec![],
        });
    }
    store.save().unwrap();
}

fn harness(dir: &std::path::Path) -> Harness<'static, GraphitApp> {
    let app = GraphitApp::new(paths(dir), Arc::new(MemoryStore::default()));
    let mut h = Harness::builder()
        .with_size([1200.0, 760.0])
        .build_ui_state(|ui, app: &mut GraphitApp| app.frame_ui(ui), app);
    h.run_steps(3);
    h
}

#[test]
fn renders_with_two_sessions() {
    let d = tempfile::tempdir().unwrap();
    seed(d.path());
    let h = harness(d.path());
    h.get_by_label("web-01");
    h.get_by_label("pi-nas");
    h.get_by_label("Produktion");
    h.get_by_label("Homelab");
    h.get_by_label("Neuer Tab");
}

#[test]
fn search_filters_sidebar() {
    let d = tempfile::tempdir().unwrap();
    seed(d.path());
    let mut h = harness(d.path());
    h.state_mut().set_search("nas");
    h.run_steps(2);
    assert!(h.query_by_label("web-01").is_none());
    h.get_by_label("pi-nas");
}

#[test]
fn sidebar_keeps_its_width() {
    let d = tempfile::tempdir().unwrap();
    seed(d.path());
    let mut h = harness(d.path());
    let w0 = h.get_by_label("web-01").rect().width();
    h.run_steps(30);
    let w1 = h.get_by_label("web-01").rect().width();
    assert!(w1 <= 220.0, "row width {w0} -> {w1}");
    assert!((w1 - w0).abs() < 1.0, "row width {w0} -> {w1}");
}

#[test]
fn terminal_gets_keys_after_clicking_a_session() {
    use graphit::tab::TabStatus;
    let d = tempfile::tempdir().unwrap();
    seed(d.path());
    let mut h = harness(d.path());
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    h.state_mut()
        .open_address(&format!("u@127.0.0.1:{port}"))
        .unwrap();
    for _ in 0..100 {
        h.run_steps(1);
        if matches!(h.state().tab_status(0), Some(TabStatus::Disconnected(_))) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(matches!(
        h.state().tab_status(0),
        Some(TabStatus::Disconnected(_))
    ));
    h.get_by_label("web-01").click();
    h.run_steps(2);
    h.event(egui::Event::Text("r".into()));
    h.run_steps(1);
    let mut reconnecting = false;
    for _ in 0..50 {
        h.run_steps(1);
        let marks = h
            .state()
            .tab_screen(0)
            .iter()
            .filter(|l| l.contains("[Verbindung getrennt]"))
            .count();
        if marks >= 2 {
            reconnecting = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(reconnecting, "typed R did not reach the terminal");
}
