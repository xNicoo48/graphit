mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use graphit::sftp::{DirEntry, SftpCmd, SftpEvent, SftpHandle, join_remote};
use graphit::ssh::connect::{ConnectCtx, Connection, connect_chain};
use graphit::ssh::secrets::MemoryStore;
use graphit::ssh::target::HopSpec;
use support::sshd::TestSshd;

async fn connect(sshd: &TestSshd) -> Connection {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    std::mem::forget(rx);
    let ctx = ConnectCtx {
        known_hosts: sshd.trusted_known_hosts(),
        prompts: tx,
        secrets: Arc::new(MemoryStore::default()),
        use_agent: false,
    };
    let h = HopSpec::new(
        sshd.user.clone(),
        "127.0.0.1".into(),
        sshd.port,
        Some(sshd.client_key.clone()),
    );
    connect_chain(&[h], &ctx).await.expect("connect")
}

/// Collect events until `f` returns Some or the timeout hits.
async fn wait<T>(h: &SftpHandle, secs: u64, mut f: impl FnMut(&SftpEvent) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        for e in h.drain() {
            if let Some(t) = f(&e) {
                return t;
            }
        }
        assert!(Instant::now() < deadline, "timeout waiting for sftp event");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn setup(sshd: &TestSshd) -> (Connection, SftpHandle) {
    let conn = connect(sshd).await;
    let h = SftpHandle::new(tokio::runtime::Handle::current(), Arc::new(|| {}));
    h.attach(&conn.handle).await;
    (conn, h)
}

async fn list(h: &SftpHandle, dir: &str) -> Vec<DirEntry> {
    h.send(SftpCmd::List(dir.into()));
    let d = dir.to_owned();
    wait(h, 10, |e| match e {
        SftpEvent::Listing { dir, entries } if *dir == d => Some(entries.clone()),
        SftpEvent::Error(m) => panic!("sftp error: {m}"),
        _ => None,
    })
    .await
}

async fn done(h: &SftpHandle, secs: u64) -> Result<(), String> {
    wait(h, secs, |e| match e {
        SftpEvent::TransferDone { result, .. } => Some(result.clone()),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn list_home() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let home = wait(&h, 10, |e| match e {
        SftpEvent::Ready { home } => Some(home.clone()),
        _ => None,
    })
    .await;
    assert!(home.starts_with('/'));
    let entries = list(&h, &home).await;
    assert!(entries.iter().all(|e| e.name != "." && e.name != ".."));
}

#[tokio::test(flavor = "multi_thread")]
async fn upload_then_download_identical() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let local = tempfile::tempdir().unwrap();
    let remote = sshd.dir.path().join("remote");
    std::fs::create_dir(&remote).unwrap();
    let src = local.path().join("blob.bin");
    let data: Vec<u8> = (0..1024 * 1024u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
        .collect();
    std::fs::write(&src, &data).unwrap();
    let rdir = remote.to_str().unwrap().to_owned();
    h.send(SftpCmd::Upload {
        local: src.clone(),
        remote_dir: rdir.clone(),
    });
    let mut last = 0;
    let mut total = 0;
    let result = wait(&h, 20, |e| match e {
        SftpEvent::TransferStarted {
            total: t, upload, ..
        } => {
            assert!(*upload);
            total = *t;
            None
        }
        SftpEvent::TransferProgress { done, .. } => {
            assert!(*done >= last, "progress must be monotonic");
            last = *done;
            None
        }
        SftpEvent::TransferDone { result, .. } => Some(result.clone()),
        _ => None,
    })
    .await;
    assert_eq!(result, Ok(()));
    assert_eq!(total, data.len() as u64);
    assert_eq!(std::fs::read(remote.join("blob.bin")).unwrap(), data);
    let back = local.path().join("back.bin");
    h.send(SftpCmd::Download {
        remote: join_remote(&rdir, b"blob.bin"),
        local: back.clone(),
    });
    assert_eq!(done(&h, 20).await, Ok(()));
    assert_eq!(std::fs::read(back).unwrap(), data);
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_mkdir_and_recursive_delete() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let root = sshd.dir.path().join("r");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("a.txt"), "x").unwrap();
    let r = root.to_str().unwrap();
    h.send(SftpCmd::Rename {
        from: join_remote(r, b"a.txt"),
        to: join_remote(r, b"b.txt"),
    });
    h.send(SftpCmd::Mkdir(join_remote(r, b"sub")));
    let names: Vec<String> = list(&h, r).await.into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["sub", "b.txt"]);
    std::fs::create_dir(root.join("sub").join("deep")).unwrap();
    std::fs::write(root.join("sub").join("deep").join("f"), "y").unwrap();
    h.send(SftpCmd::Delete {
        path: join_remote(r, b"sub"),
        is_dir: true,
    });
    h.send(SftpCmd::Delete {
        path: join_remote(r, b"b.txt"),
        is_dir: false,
    });
    assert!(list(&h, r).await.is_empty());
    assert!(!root.join("sub").exists());
}

// Non-UTF-8 file names: Linux file systems accept them, macOS (APFS) refuses them.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn odd_file_names_roundtrip() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let root = sshd.dir.path().join("odd");
    std::fs::create_dir(&root).unwrap();
    let names: [&[u8]; 3] = [
        b"mit leerzeichen.txt",
        "ümlaut.txt".as_bytes(),
        b"bad\xffname",
    ];
    for n in names {
        std::fs::write(root.join(OsStr::from_bytes(n)), n).unwrap();
    }
    let r = format!("{}/", root.to_str().unwrap());
    let entries = list(&h, &r).await;
    assert_eq!(entries.len(), 3);
    let local = tempfile::tempdir().unwrap();
    for n in names {
        let e = entries
            .iter()
            .find(|e| e.raw == n)
            .expect("listed with raw bytes");
        assert!(!e.name.is_empty());
        let out = local.path().join("dl");
        h.send(SftpCmd::Download {
            remote: join_remote(&r, &e.raw),
            local: out.clone(),
        });
        assert_eq!(done(&h, 10).await, Ok(()));
        assert_eq!(std::fs::read(&out).unwrap(), n);
        h.send(SftpCmd::Delete {
            path: join_remote(&r, &e.raw),
            is_dir: false,
        });
    }
    assert!(list(&h, &r).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_upload_removes_partial() {
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let local = tempfile::tempdir().unwrap();
    let src = local.path().join("big.bin");
    std::fs::write(&src, vec![7u8; 64 * 1024 * 1024]).unwrap();
    let remote = sshd.dir.path().join("c");
    std::fs::create_dir(&remote).unwrap();
    h.send(SftpCmd::Upload {
        local: src,
        remote_dir: remote.to_str().unwrap().into(),
    });
    let id = wait(&h, 10, |e| match e {
        SftpEvent::TransferStarted { id, .. } => Some(*id),
        _ => None,
    })
    .await;
    h.send(SftpCmd::Cancel(id));
    assert!(done(&h, 20).await.is_err());
    assert!(!remote.join("big.bin").exists(), "partial file removed");
}

#[tokio::test(flavor = "multi_thread")]
async fn transfer_fails_cleanly_on_drop() {
    let Some(mut sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let local = tempfile::tempdir().unwrap();
    let src = local.path().join("big.bin");
    std::fs::write(&src, vec![1u8; 50 * 1024 * 1024]).unwrap();
    let remote = sshd.dir.path().join("d");
    std::fs::create_dir(&remote).unwrap();
    h.send(SftpCmd::Upload {
        local: src,
        remote_dir: remote.to_str().unwrap().into(),
    });
    wait(&h, 10, |e| {
        matches!(e, SftpEvent::TransferProgress { .. }).then_some(())
    })
    .await;
    sshd.kill();
    assert!(done(&h, 60).await.is_err());
}

#[test]
fn helpers() {
    use graphit::sftp::{format_size_in, parent_remote, sort_entries};
    let e = |n: &str, d: bool| DirEntry {
        name: n.into(),
        raw: n.as_bytes().to_vec(),
        is_dir: d,
        size: 0,
        mtime: None,
    };
    let mut v = vec![
        e("b", false),
        e("a10", false),
        e("a2", false),
        e("Dir", true),
        e("B2", false),
    ];
    sort_entries(&mut v);
    let names: Vec<&str> = v.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["Dir", "a2", "a10", "b", "B2"]);
    assert_eq!(format_size_in(812, "de"), "812 B");
    assert_eq!(format_size_in(1229, "de"), "1,2 KB");
    assert_eq!(format_size_in(1229, "en"), "1.2 KB");
    assert_eq!(format_size_in(50_331_648, "en"), "48 MB");
    assert_eq!(format_size_in(3_328_599_655, "de"), "3,1 GB");
    assert_eq!(format_size_in(3_328_599_655, "en"), "3.1 GB");
    assert_eq!(parent_remote("/a/b/"), "/a");
    assert_eq!(parent_remote("/a"), "/");
    assert_eq!(parent_remote("/"), "/");
    assert_eq!(join_remote("/a/", b"x"), b"/a/x");
    assert_eq!(join_remote("/a", b"x"), b"/a/x");
}

// Non-UTF-8 file names: Linux file systems accept them, macOS (APFS) refuses them.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn recursive_delete_handles_non_utf8_subfolders() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let Some(sshd) = TestSshd::start() else {
        return;
    };
    let (_c, h) = setup(&sshd).await;
    let root = sshd.dir.path().join("tree");
    let sub = root.join(OsStr::from_bytes(b"bad\xffdir"));
    std::fs::create_dir_all(sub.join("inner")).unwrap();
    std::fs::write(sub.join("inner").join("f.txt"), b"x").unwrap();
    std::fs::write(sub.join(OsStr::from_bytes(b"g\xfe.txt")), b"y").unwrap();
    h.send(SftpCmd::Delete {
        path: root.to_str().unwrap().as_bytes().to_vec(),
        is_dir: true,
    });
    // The worker answers commands in order: a listing after the delete means it finished.
    let parent = sshd.dir.path().to_str().unwrap().to_owned();
    let entries = list(&h, &parent).await;
    let errors: Vec<SftpEvent> = h
        .drain()
        .into_iter()
        .filter(|e| matches!(e, SftpEvent::Error(_)))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!root.exists(), "tree still there: {entries:?}");
}
