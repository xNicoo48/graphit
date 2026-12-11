mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use graphit::ssh::connect::ConnectCtx;
use graphit::ssh::secrets::MemoryStore;
use graphit::ssh::target::HopSpec;
use graphit::tab::{Tab, TabCmd, TabStatus, spawn_tab};
use graphit::term::TermSize;
use support::sshd::TestSshd;

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn open(rt: &tokio::runtime::Runtime, sshd: &TestSshd, port: u16) -> Tab {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    std::mem::forget(_rx);
    let ctx = ConnectCtx {
        known_hosts: sshd.trusted_known_hosts(),
        prompts: tx,
        secrets: Arc::new(MemoryStore::default()),
        use_agent: false,
    };
    let hops = vec![HopSpec::new(
        sshd.user.clone(),
        "127.0.0.1".into(),
        port,
        Some(sshd.client_key.clone()),
    )];
    let size = TermSize {
        cols: 80,
        rows: 24,
        cell_w: 8.0,
        cell_h: 16.0,
    };
    spawn_tab(
        rt.handle(),
        "test".into(),
        hops,
        ctx,
        size,
        1000,
        Arc::new(|| {}),
    )
}

fn wait_for(tab: &mut Tab, secs: u64, what: &str, mut f: impl FnMut(&Tab) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        tab.poll();
        if f(tab) {
            return;
        }
        if Instant::now() > deadline {
            let screen = tab.term.lock().unwrap().text_lines().join("\n");
            panic!(
                "timeout waiting for {what}; status {:?}\n{screen}",
                tab.status
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn screen_has(tab: &Tab, line: &str) -> bool {
    tab.term
        .lock()
        .unwrap()
        .text_lines()
        .iter()
        .any(|l| l.trim() == line)
}

fn connected(tab: &mut Tab) {
    wait_for(tab, 15, "connected", |t| t.status == TabStatus::Connected);
}

#[test]
fn echo_roundtrip() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    assert_eq!(tab.info.as_ref().unwrap().key_type, "ed25519");
    tab.send(TabCmd::Input(b"echo graphit-ok\n".to_vec()));
    wait_for(&mut tab, 5, "echo", |t| screen_has(t, "graphit-ok"));
}

#[test]
fn locale_reaches_server() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    let want = graphit::tab::locale_env(|k| std::env::var(k).ok())
        .into_iter()
        .find(|(k, _)| k == "LANG")
        .map(|(_, v)| v)
        .unwrap_or_default();
    tab.send(TabCmd::Input(b"echo L=$LANG=\n".to_vec()));
    let line = format!("L={want}=");
    wait_for(&mut tab, 5, "LANG", |t| screen_has(t, &line));
}

#[test]
fn resize_reaches_server() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    tab.send(TabCmd::Resize(TermSize {
        cols: 100,
        rows: 30,
        cell_w: 8.0,
        cell_h: 16.0,
    }));
    tab.send(TabCmd::Input(b"stty size\n".to_vec()));
    wait_for(&mut tab, 5, "stty size", |t| screen_has(t, "30 100"));
}

#[test]
fn flood_does_not_starve_input() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    tab.send(TabCmd::Input(b"yes | head -n 200000\n".to_vec()));
    tab.send(TabCmd::Input(b"echo after-flood\n".to_vec()));
    wait_for(&mut tab, 15, "after-flood", |t| {
        screen_has(t, "after-flood")
    });
}

#[test]
fn exit_marks_disconnected() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    tab.send(TabCmd::Input(b"exit\n".to_vec()));
    wait_for(&mut tab, 5, "disconnect", |t| {
        matches!(t.status, TabStatus::Disconnected(_))
    });
    wait_for(&mut tab, 2, "marker", |t| {
        screen_has(t, "[Verbindung getrennt]")
    });
}

#[test]
fn reconnect_after_exit() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    tab.send(TabCmd::Input(b"exit\n".to_vec()));
    wait_for(&mut tab, 5, "disconnect", |t| {
        matches!(t.status, TabStatus::Disconnected(_))
    });
    tab.send(TabCmd::Reconnect);
    connected(&mut tab);
    tab.send(TabCmd::Input(b"echo again-ok\n".to_vec()));
    wait_for(&mut tab, 5, "echo after reconnect", |t| {
        screen_has(t, "again-ok")
    });
}

#[test]
fn latency_is_measured() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    wait_for(&mut tab, 8, "latency", |t| t.latency.is_some());
}

#[test]
fn server_kill_marks_disconnected() {
    let Some(mut sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let mut tab = open(&rt, &sshd, sshd.port);
    connected(&mut tab);
    sshd.kill();
    wait_for(&mut tab, 60, "disconnect after kill", |t| {
        matches!(t.status, TabStatus::Disconnected(_))
    });
}

#[test]
fn bad_target_reports_reason() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let rt = rt();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut tab = open(&rt, &sshd, port);
    wait_for(
        &mut tab,
        10,
        "failure",
        |t| matches!(&t.status, TabStatus::Disconnected(m) if !m.is_empty()),
    );
}
