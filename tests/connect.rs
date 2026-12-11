mod support;

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use graphit::ssh::connect::{ConnectCtx, ConnectError, connect_chain};
use graphit::ssh::prompt::{PromptRequest, SecretAnswer};
use graphit::ssh::secrets::{MemoryStore, SecretStore, passphrase_account};
use graphit::ssh::target::HopSpec;
use support::sshd::{KEY_PASSPHRASE, TestSshd};

const WRONG_KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIMtvYiGG4lXnSpipUR6aU5vyxF1dcI2ZbEkxjwRnPkkT";

/// Scripted answers for prompts; records what was asked.
#[derive(Default)]
struct Script {
    trust: bool,
    passphrases: VecDeque<Option<SecretAnswer>>,
    asked: Vec<String>,
}

fn responder(script: Script) -> (graphit::ssh::prompt::PromptTx, Arc<Mutex<Script>>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PromptRequest>();
    let s = Arc::new(Mutex::new(script));
    let s2 = s.clone();
    tokio::spawn(async move {
        while let Some(req) = rx.recv().await {
            let mut s = s2.lock().unwrap();
            match req {
                PromptRequest::HostKeyUnknown { hop, reply, .. } => {
                    s.asked.push(format!("hostkey:{hop}"));
                    let _ = reply.send(s.trust);
                }
                PromptRequest::Passphrase { reply, .. } => {
                    s.asked.push("passphrase".into());
                    let a = s.passphrases.pop_front().flatten();
                    let _ = reply.send(a);
                }
                PromptRequest::Password { reply, .. } => {
                    s.asked.push("password".into());
                    let _ = reply.send(None);
                }
                PromptRequest::KeyboardInteractive { reply, .. } => {
                    s.asked.push("kbd".into());
                    let _ = reply.send(None);
                }
            }
        }
    });
    (tx, s)
}

fn hop(sshd: &TestSshd, host: &str, key: &std::path::Path) -> HopSpec {
    HopSpec::new(
        sshd.user.clone(),
        host.into(),
        sshd.port,
        Some(key.to_path_buf()),
    )
}

fn ctx(
    known_hosts: PathBuf,
    tx: graphit::ssh::prompt::PromptTx,
    secrets: Arc<dyn SecretStore>,
) -> ConnectCtx {
    ConnectCtx {
        known_hosts,
        prompts: tx,
        secrets,
        use_agent: false,
    }
}

fn secret(v: &str, remember: bool) -> Option<SecretAnswer> {
    Some(SecretAnswer {
        value: v.into(),
        remember,
    })
}

async fn timed<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), f)
        .await
        .expect("timed out")
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_host_prompts_then_learns() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let kh = sshd.dir.path().join("kh");
    let (tx, s) = responder(Script {
        trust: true,
        ..Default::default()
    });
    let c = ctx(kh.clone(), tx, Arc::new(MemoryStore::default()));
    let hops = [hop(&sshd, "127.0.0.1", &sshd.client_key)];
    let conn = timed(connect_chain(&hops, &c)).await.expect("connect");
    assert_eq!(conn.info.hops, 1);
    assert_eq!(conn.info.key_type, "ed25519");
    assert!(
        std::fs::read_to_string(&kh)
            .unwrap()
            .contains(&format!("[127.0.0.1]:{}", sshd.port))
    );
    assert_eq!(s.lock().unwrap().asked.len(), 1);
    timed(connect_chain(&hops, &c))
        .await
        .expect("second connect");
    assert_eq!(
        s.lock().unwrap().asked.len(),
        1,
        "no second host key prompt"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rejected_host_key() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (tx, _s) = responder(Script {
        trust: false,
        ..Default::default()
    });
    let c = ctx(
        sshd.dir.path().join("kh"),
        tx,
        Arc::new(MemoryStore::default()),
    );
    let r = timed(connect_chain(
        &[hop(&sshd, "127.0.0.1", &sshd.client_key)],
        &c,
    ))
    .await;
    assert!(
        matches!(r, Err(ConnectError::HostKeyRejected(_))),
        "{:?}",
        r.err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_key_blocks() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let kh = sshd.dir.path().join("kh");
    std::fs::write(&kh, format!("[127.0.0.1]:{} {WRONG_KEY}\n", sshd.port)).unwrap();
    let (tx, s) = responder(Script {
        trust: true,
        ..Default::default()
    });
    let c = ctx(kh, tx, Arc::new(MemoryStore::default()));
    let r = timed(connect_chain(
        &[hop(&sshd, "127.0.0.1", &sshd.client_key)],
        &c,
    ))
    .await;
    assert!(
        matches!(r, Err(ConnectError::HostKeyChanged { line: 1, .. })),
        "{:?}",
        r.err()
    );
    assert!(s.lock().unwrap().asked.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn key_auth_without_passphrase() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (tx, s) = responder(Script::default());
    let c = ctx(
        sshd.trusted_known_hosts(),
        tx,
        Arc::new(MemoryStore::default()),
    );
    timed(connect_chain(
        &[hop(&sshd, "127.0.0.1", &sshd.client_key)],
        &c,
    ))
    .await
    .expect("connect");
    assert!(s.lock().unwrap().asked.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn passphrase_prompt_and_remember() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let store = Arc::new(MemoryStore::default());
    let (tx, s) = responder(Script {
        passphrases: [secret(KEY_PASSPHRASE, true)].into(),
        ..Default::default()
    });
    let c = ctx(sshd.trusted_known_hosts(), tx, store.clone());
    let hops = [hop(&sshd, "127.0.0.1", &sshd.client_key_pw)];
    timed(connect_chain(&hops, &c)).await.expect("connect");
    assert_eq!(
        store
            .get(&passphrase_account(&sshd.client_key_pw))
            .as_deref(),
        Some(KEY_PASSPHRASE)
    );
    timed(connect_chain(&hops, &c))
        .await
        .expect("second connect");
    assert_eq!(s.lock().unwrap().asked, ["passphrase"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_passphrase_then_cancel() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (tx, s) = responder(Script {
        passphrases: [secret("nope", false), None].into(),
        ..Default::default()
    });
    let c = ctx(
        sshd.trusted_known_hosts(),
        tx,
        Arc::new(MemoryStore::default()),
    );
    let r = timed(connect_chain(
        &[hop(&sshd, "127.0.0.1", &sshd.client_key_pw)],
        &c,
    ))
    .await;
    assert!(
        matches!(
            r,
            Err(ConnectError::Cancelled | ConnectError::AuthFailed(_))
        ),
        "{:?}",
        r.err()
    );
    assert_eq!(s.lock().unwrap().asked, ["passphrase", "passphrase"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_remembered_passphrase_is_dropped() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let store = Arc::new(MemoryStore::default());
    store
        .set(&passphrase_account(&sshd.client_key_pw), "old")
        .unwrap();
    let (tx, s) = responder(Script {
        passphrases: [secret(KEY_PASSPHRASE, false)].into(),
        ..Default::default()
    });
    let c = ctx(sshd.trusted_known_hosts(), tx, store.clone());
    timed(connect_chain(
        &[hop(&sshd, "127.0.0.1", &sshd.client_key_pw)],
        &c,
    ))
    .await
    .expect("connect");
    assert_eq!(s.lock().unwrap().asked, ["passphrase"]);
    assert_eq!(store.get(&passphrase_account(&sshd.client_key_pw)), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_hop_chain_through_same_sshd() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (tx, _s) = responder(Script::default());
    let c = ctx(
        sshd.trusted_known_hosts(),
        tx,
        Arc::new(MemoryStore::default()),
    );
    let hops = [
        hop(&sshd, "127.0.0.1", &sshd.client_key),
        hop(&sshd, "127.0.0.1", &sshd.client_key),
    ];
    let conn = timed(connect_chain(&hops, &c)).await.expect("connect");
    assert_eq!(conn.info.hops, 2);
    assert_eq!(conn.jumps.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_key_on_jump_hop_blocks() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let kh = sshd.dir.path().join("kh");
    graphit::ssh::known_hosts::learn_host_key(&kh, "localhost", sshd.port, &sshd.host_pubkey)
        .unwrap();
    let mut text = std::fs::read_to_string(&kh).unwrap();
    text.push_str(&format!("[127.0.0.1]:{} {WRONG_KEY}\n", sshd.port));
    std::fs::write(&kh, text).unwrap();
    let (tx, s) = responder(Script {
        trust: true,
        ..Default::default()
    });
    let c = ctx(kh, tx, Arc::new(MemoryStore::default()));
    let hops = [
        hop(&sshd, "127.0.0.1", &sshd.client_key),
        hop(&sshd, "localhost", &sshd.client_key),
    ];
    let r = timed(connect_chain(&hops, &c)).await;
    match r {
        Err(ConnectError::HostKeyChanged { hop, .. }) => assert_eq!(hop, hops[0].label),
        other => panic!("expected HostKeyChanged, got {:?}", other.err()),
    }
    assert!(s.lock().unwrap().asked.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn closed_port_is_io_error() {
    let (tx, _s) = responder(Script::default());
    let d = tempfile::tempdir().unwrap();
    let c = ctx(d.path().join("kh"), tx, Arc::new(MemoryStore::default()));
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let h = HopSpec::new("u".into(), "127.0.0.1".into(), port, None);
    let r = timed(connect_chain(&[h], &c)).await;
    assert!(matches!(r, Err(ConnectError::Io { .. })), "{:?}", r.err());
}

/// Needs an account password: run with `GRAPHIT_TEST_PASSWORD=<pw of $USER> cargo test -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn password_auth_and_remember() {
    let Ok(pw) = std::env::var("GRAPHIT_TEST_PASSWORD") else {
        return;
    };
    let Some(sshd) = TestSshd::start_with_password() else {
        return;
    };
    let store = Arc::new(MemoryStore::default());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<PromptRequest>();
    let asked = Arc::new(Mutex::new(0));
    let a2 = asked.clone();
    tokio::spawn(async move {
        while let Some(req) = rx.recv().await {
            if let PromptRequest::Password { reply, .. } = req {
                *a2.lock().unwrap() += 1;
                let _ = reply.send(Some(SecretAnswer {
                    value: pw.clone(),
                    remember: true,
                }));
            }
        }
    });
    let c = ctx(sshd.trusted_known_hosts(), tx, store.clone());
    let h = HopSpec::new(
        sshd.user.clone(),
        "127.0.0.1".into(),
        sshd.port,
        Some("/nonexistent".into()),
    );
    timed(connect_chain(std::slice::from_ref(&h), &c))
        .await
        .expect("connect");
    assert!(
        store
            .get(&graphit::ssh::secrets::password_account(&h))
            .is_some()
    );
    timed(connect_chain(&[h], &c))
        .await
        .expect("second connect");
    assert_eq!(*asked.lock().unwrap(), 1);
}
