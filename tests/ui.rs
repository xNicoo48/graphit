mod support;

use std::sync::Arc;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use graphit::app::{AppPaths, GraphitApp};
use graphit::config::{Session, SessionStore, Settings};
use graphit::ssh::secrets::MemoryStore;
use uuid::Uuid;

pub fn paths(dir: &std::path::Path) -> AppPaths {
    AppPaths {
        config_dir: dir.join("config"),
        known_hosts: dir.join("known_hosts"),
        ssh_config: dir.join("ssh_config"),
        home: dir.to_path_buf(),
        // Nothing listens here: tests never ask the real GitHub.
        update_url: "http://127.0.0.1:1/latest".into(),
        // Fixed, so tests never depend on the machine's language.
        system_locale: "en-US".into(),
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
    harness_with(paths(dir))
}

fn harness_with(paths: AppPaths) -> Harness<'static, GraphitApp> {
    let app = GraphitApp::new(paths, Arc::new(MemoryStore::default()));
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
    // Generous deadlines: Windows retries a refused connection for ~2 s.
    let deadline = || std::time::Instant::now() + std::time::Duration::from_secs(15);
    let until = deadline();
    while std::time::Instant::now() < until {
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
    let until = deadline();
    while std::time::Instant::now() < until {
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

#[test]
fn host_key_dialog_shows_fingerprint() {
    use graphit::ssh::prompt::PromptRequest;
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    h.state_mut().push_prompt(PromptRequest::HostKeyUnknown {
        hop: "deploy@web-01.lan:22".into(),
        key_type: "ed25519".into(),
        fingerprint: "SHA256:abcdefFINGERPRINT".into(),
        reply: tx,
    });
    h.run_steps(3);
    h.get_by_label("Unbekannter Host");
    assert!(
        h.query_by_label_contains("SHA256:abcdefFINGERPRINT")
            .is_some()
    );
    h.get_by_label("Vertrauen").click();
    h.run_steps(3);
    assert_eq!(rx.try_recv(), Ok(true));
    assert!(h.query_by_label("Vertrauen").is_none(), "dialog stays open");
}

#[test]
fn passphrase_dialog_returns_secret_and_remember() {
    use graphit::ssh::prompt::PromptRequest;
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    h.state_mut().push_prompt(PromptRequest::Passphrase {
        key_path: "/home/x/.ssh/id_ed25519".into(),
        reply: tx,
    });
    h.run_steps(3);
    h.get_by_label("Merken").click();
    h.run_steps(1);
    h.event(egui::Event::Text("hunter2".into()));
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let a = rx.try_recv().expect("answered").expect("not cancelled");
    assert_eq!(a.value, "hunter2");
    assert!(a.remember);
}

fn wait(
    h: &mut Harness<'static, GraphitApp>,
    what: &str,
    mut f: impl FnMut(&Harness<'static, GraphitApp>) -> bool,
) {
    for _ in 0..300 {
        h.run_steps(1);
        if f(h) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn files_panel_browses_hides_dotfiles_and_uploads_drops() {
    let Some(sshd) = support::sshd::TestSshd::start() else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let p = paths(d.path());
    std::fs::copy(sshd.trusted_known_hosts(), &p.known_hosts).unwrap();
    let remote = sshd.dir.path().join("remote");
    std::fs::create_dir(&remote).unwrap();
    std::fs::write(remote.join("hello.txt"), b"hi").unwrap();
    std::fs::write(remote.join(".secret"), b"x").unwrap();
    let session = Session {
        id: Uuid::new_v4(),
        name: "fixture".into(),
        group: String::new(),
        host: "127.0.0.1".into(),
        port: sshd.port,
        user: sshd.user.clone(),
        identity_file: Some(sshd.client_key.clone()),
        color: "#e5484d".into(),
        via: vec![],
    };
    let mut h = harness(d.path());
    h.state_mut().open_session(&session);
    wait(&mut h, "path field", |h| h.query_by_label("Pfad").is_some());

    let lines = |h: &Harness<'static, GraphitApp>| {
        h.state()
            .tab_screen(0)
            .iter()
            .filter(|l| !l.trim().is_empty())
            .count()
    };
    wait(&mut h, "shell prompt", |h| lines(h) > 0);
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.run_steps(2);
    let before = lines(&h);
    h.get_by_label("Pfad").click();
    h.run_steps(1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text(remote.display().to_string()));
    h.run_steps(1);
    h.key_press(egui::Key::Enter);
    wait(&mut h, "hello.txt listed", |h| {
        h.query_by_label("hello.txt").is_some()
    });
    assert!(
        h.query_by_label(".secret").is_none(),
        "dotfile shown by default"
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    h.run_steps(2);
    assert_eq!(
        lines(&h),
        before,
        "Enter in the path field reached the shell: {:?}",
        h.state().tab_screen(0)
    );

    h.get_by_label("Versteckte Dateien").click();
    wait(&mut h, ".secret listed", |h| {
        h.query_by_label(".secret").is_some()
    });

    let local = d.path().join("up.bin");
    std::fs::write(&local, vec![7u8; 100_000]).unwrap();
    h.input_mut()
        .dropped_files
        .push(Arc::new(Dropped(local.clone())));
    wait(&mut h, "upload listed", |h| {
        h.query_by_label("up.bin").is_some()
    });
    assert_eq!(std::fs::read(remote.join("up.bin")).unwrap().len(), 100_000);

    // macOS reports no pointer position while a file is dragged in from the
    // Finder, so egui still has the last position – here over the terminal.
    // The drop must upload anyway.
    h.input_mut()
        .events
        .push(egui::Event::PointerMoved(egui::pos2(300.0, 300.0)));
    h.run_steps(1);
    let local2 = d.path().join("stale.bin");
    std::fs::write(&local2, b"stale pointer").unwrap();
    h.input_mut()
        .dropped_files
        .push(Arc::new(Dropped(local2.clone())));
    wait(&mut h, "upload with stale pointer listed", |h| {
        h.query_by_label("stale.bin").is_some()
    });
    assert_eq!(
        std::fs::read(remote.join("stale.bin")).unwrap(),
        b"stale pointer"
    );
}

#[test]
fn changed_host_key_blocks_with_hint_and_no_bypass() {
    let Some(sshd) = support::sshd::TestSshd::start() else {
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let p = paths(d.path());
    std::fs::write(
        &p.known_hosts,
        format!(
            "[127.0.0.1]:{} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMtvYiGG4lXnSpipUR6aU5vyxF1dcI2ZbEkxjwRnPkkT\n",
            sshd.port
        ),
    )
    .unwrap();
    let mut h = harness(d.path());
    h.state_mut()
        .open_address(&format!("{}@127.0.0.1:{}", sshd.user, sshd.port))
        .unwrap();
    wait(&mut h, "warning", |h| {
        h.query_by_label("Achtung: Host-Key hat sich geändert")
            .is_some()
    });
    let hint = format!("ssh-keygen -R \"[127.0.0.1]:{}\"", sshd.port);
    h.get_by_label(&hint);
    assert!(h.query_by_label("Vertrauen").is_none());
    let before = std::fs::read_to_string(&p.known_hosts).unwrap();
    // R reconnects, but is blocked again: the stored key is never replaced.
    h.event(egui::Event::Text("r".into()));
    h.run_steps(20);
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.run_steps(5);
    h.get_by_label("Achtung: Host-Key hat sich geändert");
    assert_eq!(std::fs::read_to_string(&p.known_hosts).unwrap(), before);
}

#[test]
fn layout_roundtrip() {
    let d = tempfile::tempdir().unwrap();
    seed(d.path());
    let mut h = harness(d.path());
    let base = h.get_by_label("web-01").rect().width();
    h.state_mut().settings_mut().sidebar_width = 260.0;
    h.state_mut().settings_mut().files_visible = false;
    let ctx = h.ctx.clone();
    h.state_mut().save_layout(&ctx);

    let h2 = harness(d.path());
    assert_eq!(h2.state().settings().sidebar_width, 260.0);
    assert!(!h2.state().settings().files_visible);
    // The new window really uses the stored width: rows fill sidebar minus padding.
    let row = h2.get_by_label("web-01").rect().width();
    assert!(
        (row - (base + 40.0)).abs() < 2.0,
        "row width {row}, base {base}"
    );
    assert!(
        h2.query_by_label("Dateien").is_none(),
        "files panel still shown"
    );
}

#[test]
fn panel_resize_is_saved_after_debounce() {
    let d = tempfile::tempdir().unwrap();
    seed(d.path());
    let mut h = harness(d.path());
    let settings = d.path().join("config").join("settings.toml");
    // Drag the sidebar edge 60 px to the right.
    let row = h.get_by_label("web-01").rect();
    let edge = egui::pos2(row.max.x + 10.5, 400.0);
    h.event(egui::Event::PointerMoved(edge));
    h.run_steps(2);
    h.event(egui::Event::PointerButton {
        pos: edge,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    });
    h.run_steps(1);
    let to = edge + egui::vec2(60.0, 0.0);
    h.event(egui::Event::PointerMoved(to));
    h.run_steps(1);
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    });
    h.run_steps(2);
    let w = h.state().settings().sidebar_width;
    assert!((w - 280.0).abs() < 3.0, "sidebar width {w}");
    std::thread::sleep(std::time::Duration::from_millis(600));
    h.run_steps(2);
    let text = std::fs::read_to_string(&settings).expect("settings.toml written");
    assert!(text.contains("sidebar_width = 2"), "{text}");
}

#[test]
fn ssh_config_group_listed_read_only() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(
        d.path().join("ssh_config"),
        "Host lab\n  HostName 10.0.0.5\n  User pi\n",
    )
    .unwrap();
    let mut h = harness(d.path());
    h.get_by_label("SSH-Config");
    h.get_by_label("lab").click_secondary();
    h.run_steps(3);
    h.get_by_label("Verbinden");
    assert!(h.query_by_label("Bearbeiten").is_none());
    assert!(h.query_by_label("Duplizieren").is_none());
    assert!(h.query_by_label("Löschen").is_none());
}

#[cfg(not(target_os = "macos"))]
/// Presses `key` inside a single frame and reports whether that frame asked the
/// platform for the clipboard. (kittest's own key helpers spread the events over
/// several passes and only the last pass's output is visible.)
fn press_requests_paste(
    h: &mut Harness<'static, GraphitApp>,
    modifiers: egui::Modifiers,
    key: egui::Key,
) -> bool {
    h.input_mut().events.push(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    h.run_steps(1);
    h.output()
        .viewport_output
        .values()
        .any(|v| v.commands.contains(&egui::ViewportCommand::RequestPaste))
}

#[cfg(not(target_os = "macos"))]
#[test]
fn ctrl_shift_v_in_terminal_requests_paste() {
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    h.state_mut()
        .open_address(&format!("u@127.0.0.1:{port}"))
        .unwrap();
    h.run_steps(3);
    assert!(press_requests_paste(
        &mut h,
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        egui::Key::V
    ));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn ctrl_v_in_text_field_requests_paste() {
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    h.state_mut().open_palette();
    h.run_steps(3);
    assert!(press_requests_paste(
        &mut h,
        egui::Modifiers::CTRL,
        egui::Key::V
    ));
}

#[test]
fn remaining_tab_gets_keys_after_closing_the_active_one() {
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    let closed = || {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    };
    let (p0, p1) = (closed(), closed());
    h.state_mut()
        .open_address(&format!("u@127.0.0.1:{p0}"))
        .unwrap();
    h.state_mut()
        .open_address(&format!("u@127.0.0.1:{p1}"))
        .unwrap();
    let marks = |h: &Harness<'static, GraphitApp>, i: usize| {
        h.state()
            .tab_screen(i)
            .iter()
            .filter(|l| l.contains("[Verbindung getrennt]"))
            .count()
    };
    wait(&mut h, "both disconnected", |h| {
        marks(h, 0) == 1 && marks(h, 1) == 1
    });
    let close = if cfg!(target_os = "macos") {
        egui::Modifiers::COMMAND
    } else {
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT
    };
    h.key_press_modifiers(close, egui::Key::W);
    h.run_steps(4);
    assert_eq!(h.state().tab_screen(1).len(), 0, "second tab not closed");
    h.event(egui::Event::Text("r".into()));
    wait(&mut h, "reconnect of remaining tab", |h| marks(h, 0) >= 2);
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn update_notice_appears_and_the_check_is_remembered() {
    let srv = support::http::TestHttp::start(200, r#"{"tag_name":"v9.9.9"}"#);
    let d = tempfile::tempdir().unwrap();
    let mut p = paths(d.path());
    p.update_url = srv.url.clone();
    let mut h = harness_with(p);
    wait(&mut h, "update notice", |h| {
        h.query_by_label("Update 9.9.9 verfügbar").is_some()
    });
    assert_eq!(srv.hits(), 1);
    let last = h.state().settings().last_update_check;
    assert!(now_secs() - last < 60, "last check not recorded: {last}");
    let saved = Settings::load(&d.path().join("config").join("settings.toml"));
    assert_eq!(saved.last_update_check, last, "check time not saved");
}

#[test]
fn no_automatic_check_when_not_due_or_switched_off() {
    let srv = support::http::TestHttp::start(200, r#"{"tag_name":"v9.9.9"}"#);
    for settings in [
        Settings {
            last_update_check: now_secs(),
            ..Settings::default()
        },
        Settings {
            check_updates: false,
            ..Settings::default()
        },
    ] {
        let d = tempfile::tempdir().unwrap();
        settings
            .save(&d.path().join("config").join("settings.toml"))
            .unwrap();
        let mut p = paths(d.path());
        p.update_url = srv.url.clone();
        let mut h = harness_with(p);
        for _ in 0..20 {
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(h.query_by_label("Update 9.9.9 verfügbar").is_none());
    }
    assert_eq!(srv.hits(), 0);
}

#[test]
fn manual_check_from_the_palette_reports_up_to_date() {
    let srv = support::http::TestHttp::start(
        200,
        &format!(r#"{{"tag_name":"v{}"}}"#, env!("CARGO_PKG_VERSION")),
    );
    let d = tempfile::tempdir().unwrap();
    Settings {
        check_updates: false,
        ..Settings::default()
    }
    .save(&d.path().join("config").join("settings.toml"))
    .unwrap();
    let mut p = paths(d.path());
    p.update_url = srv.url.clone();
    let mut h = harness_with(p);
    h.state_mut().open_palette();
    h.run_steps(2);
    h.event(egui::Event::Text("updates suchen".into()));
    h.run_steps(6);
    h.get_by_label("Nach Updates suchen").click();
    let msg = format!("Graphit ist aktuell ({})", env!("CARGO_PKG_VERSION"));
    wait(&mut h, "up-to-date toast", |h| {
        h.query_by_label(&msg).is_some()
    });
    assert_eq!(srv.hits(), 1);
}

#[test]
fn palette_switches_the_automatic_check_off() {
    let d = tempfile::tempdir().unwrap();
    let mut h = harness(d.path());
    assert!(h.state().settings().check_updates);
    h.state_mut().open_palette();
    h.run_steps(2);
    h.event(egui::Event::Text("update".into()));
    // The palette re-centres over a few frames as rows appear; click once it is still.
    h.run_steps(6);
    h.get_by_label("Automatische Update-Prüfung ausschalten")
        .click();
    h.run_steps(2);
    assert!(!h.state().settings().check_updates);
    assert!(h.state().tab_status(0).is_none(), "clicked the wrong row");
    let saved = Settings::load(&d.path().join("config").join("settings.toml"));
    assert!(!saved.check_updates, "switch not saved");
}
