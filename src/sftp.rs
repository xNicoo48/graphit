//! SFTP backend: directory listings, file operations and background transfers.
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use russh::client::Handle;
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::ssh::connect::GraphitHandler;
use crate::tab::Repaint;

#[derive(Clone, Debug, PartialEq)]
pub struct DirEntry {
    /// Display name (lossy for non-UTF-8 names).
    pub name: String,
    /// Original bytes of the name; use these for operations.
    pub raw: Vec<u8>,
    pub is_dir: bool,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

#[derive(Debug)]
pub enum SftpCmd {
    List(String),
    Upload { local: PathBuf, remote_dir: String },
    Download { remote: Vec<u8>, local: PathBuf },
    Rename { from: Vec<u8>, to: Vec<u8> },
    Delete { path: Vec<u8>, is_dir: bool },
    Mkdir(Vec<u8>),
    Cancel(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SftpEvent {
    Ready {
        home: String,
    },
    Listing {
        dir: String,
        entries: Vec<DirEntry>,
    },
    Error(String),
    TransferStarted {
        id: u64,
        name: String,
        total: u64,
        upload: bool,
    },
    TransferProgress {
        id: u64,
        done: u64,
    },
    TransferDone {
        id: u64,
        result: Result<(), String>,
    },
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
                        s.push(c);
                        it.next();
                    }
                    s
                };
                let (na, nb) = (take(&mut a), take(&mut b));
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Directories first, then case-insensitive natural order.
pub fn sort_entries(v: &mut [DirEntry]) {
    v.sort_by(|x, y| {
        y.is_dir
            .cmp(&x.is_dir)
            .then_with(|| natural_cmp(&x.name, &y.name))
    });
}

pub fn join_remote(dir: &str, name: &[u8]) -> Vec<u8> {
    join_raw(dir.as_bytes(), name)
}

/// `join_remote` for a directory path that may not be UTF-8.
fn join_raw(dir: &[u8], name: &[u8]) -> Vec<u8> {
    let end = dir.iter().rposition(|b| *b != b'/').map_or(0, |i| i + 1);
    let mut v = dir[..end].to_vec();
    v.push(b'/');
    v.extend_from_slice(name);
    v
}

pub fn parent_remote(dir: &str) -> String {
    let t = dir.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => t[..i].into(),
    }
}

/// Size with 1024 steps in the current language: `812 B`, `1.2 KB` / `1,2 KB`, `48 MB`.
pub fn format_size(n: u64) -> String {
    format_size_in(n, &crate::i18n::current())
}

/// [`format_size`] for language `lang` (`de`: decimal comma).
pub fn format_size_in(n: u64, lang: &str) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    let s = if v < 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.0}")
    };
    let s = if lang == "de" { s.replace('.', ",") } else { s };
    format!("{s} {}", UNITS[u])
}

struct Inner {
    rt: tokio::runtime::Handle,
    repaint: Repaint,
    tx: Mutex<Option<mpsc::UnboundedSender<SftpCmd>>>,
    events: Arc<Mutex<Vec<SftpEvent>>>,
}

/// Handle to the SFTP side of a tab. Cheap to clone.
#[derive(Clone)]
pub struct SftpHandle(Arc<Inner>);

impl SftpHandle {
    pub fn new(rt: tokio::runtime::Handle, repaint: Repaint) -> Self {
        Self(Arc::new(Inner {
            rt,
            repaint,
            tx: Mutex::new(None),
            events: Arc::new(Mutex::new(Vec::new())),
        }))
    }

    /// Open an SFTP channel on `conn` and start serving commands.
    pub async fn attach(&self, conn: &Handle<GraphitHandler>) {
        let emit = Emitter {
            events: self.0.events.clone(),
            repaint: self.0.repaint.clone(),
        };
        let session = async {
            let ch = conn
                .channel_open_session()
                .await
                .map_err(|e| e.to_string())?;
            ch.request_subsystem(true, "sftp")
                .await
                .map_err(|e| e.to_string())?;
            SftpSession::new(ch.into_stream())
                .await
                .map_err(|e| e.to_string())
        }
        .await;
        let session = match session {
            Ok(s) => Arc::new(s),
            Err(e) => {
                return emit.send(SftpEvent::Error(
                    rust_i18n::t!("sftp.unavailable", error = e).into_owned(),
                ));
            }
        };
        match session.canonicalize(".").await {
            Ok(home) => emit.send(SftpEvent::Ready {
                home: home.to_string_lossy().into_owned(),
            }),
            Err(e) => emit.send(SftpEvent::Error(e.to_string())),
        }
        let (tx, rx) = mpsc::unbounded_channel();
        *self.0.tx.lock().expect("lock") = Some(tx);
        self.0.rt.spawn(worker(session, rx, emit));
    }

    pub fn detach(&self) {
        *self.0.tx.lock().expect("lock") = None;
    }

    pub fn is_attached(&self) -> bool {
        self.0.tx.lock().map(|t| t.is_some()).unwrap_or(false)
    }

    pub fn send(&self, cmd: SftpCmd) {
        match self.0.tx.lock().expect("lock").as_ref() {
            Some(tx) => {
                let _ = tx.send(cmd);
            }
            None => Emitter {
                events: self.0.events.clone(),
                repaint: self.0.repaint.clone(),
            }
            .send(SftpEvent::Error(
                rust_i18n::t!("sftp.no_connection").into_owned(),
            )),
        }
    }

    pub fn drain(&self) -> Vec<SftpEvent> {
        std::mem::take(&mut *self.0.events.lock().expect("lock"))
    }
}

#[derive(Clone)]
struct Emitter {
    events: Arc<Mutex<Vec<SftpEvent>>>,
    repaint: Repaint,
}

impl Emitter {
    fn send(&self, e: SftpEvent) {
        if let Ok(mut v) = self.events.lock() {
            v.push(e);
        }
        (self.repaint)();
    }
}

static NEXT_TRANSFER: AtomicU64 = AtomicU64::new(1);
const CHUNK: usize = 32 * 1024;

async fn worker(s: Arc<SftpSession>, mut rx: mpsc::UnboundedReceiver<SftpCmd>, emit: Emitter) {
    let cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>> = Arc::default();
    while let Some(cmd) = rx.recv().await {
        let res: Result<(), String> = match cmd {
            SftpCmd::List(dir) => list(&s, &dir)
                .await
                .map(|entries| emit.send(SftpEvent::Listing { dir, entries })),
            SftpCmd::Rename { from, to } => s.rename(from, to).await.map_err(|e| e.to_string()),
            SftpCmd::Mkdir(p) => s.create_dir(p).await.map_err(|e| e.to_string()),
            SftpCmd::Delete {
                path,
                is_dir: false,
            } => s.remove_file(path).await.map_err(|e| e.to_string()),
            SftpCmd::Delete { path, is_dir: true } => remove_tree(&s, path).await,
            SftpCmd::Cancel(id) => {
                if let Some(f) = cancels.lock().expect("lock").get(&id) {
                    f.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Ok(())
            }
            SftpCmd::Upload { local, remote_dir } => {
                spawn_transfer(&s, &emit, &cancels, Transfer::Up { local, remote_dir });
                Ok(())
            }
            SftpCmd::Download { remote, local } => {
                spawn_transfer(&s, &emit, &cancels, Transfer::Down { remote, local });
                Ok(())
            }
        };
        if let Err(e) = res {
            emit.send(SftpEvent::Error(e));
        }
    }
}

async fn list(s: &SftpSession, dir: &str) -> Result<Vec<DirEntry>, String> {
    let rd = s.read_dir(dir).await.map_err(|e| format!("{dir}: {e}"))?;
    let mut v: Vec<DirEntry> = rd
        .filter_map(|e| {
            let raw = e.file_name().into_bytes();
            if raw == b"." || raw == b".." {
                return None;
            }
            let m = e.metadata();
            Some(DirEntry {
                name: String::from_utf8_lossy(&raw).into_owned(),
                raw,
                is_dir: m.is_dir(),
                size: m.len(),
                mtime: m.modified().ok(),
            })
        })
        .collect();
    sort_entries(&mut v);
    Ok(v)
}

async fn remove_tree(s: &SftpSession, root: Vec<u8>) -> Result<(), String> {
    let err = |e: russh_sftp::client::error::Error| e.to_string();
    let mut dirs = vec![root];
    let mut i = 0;
    while i < dirs.len() {
        let rd = s.read_dir(dirs[i].clone()).await.map_err(err)?;
        for e in rd {
            let name = e.file_name().into_bytes();
            if name == b"." || name == b".." {
                continue;
            }
            let p = join_raw(&dirs[i], &name);
            if e.metadata().is_dir() {
                dirs.push(p);
            } else {
                s.remove_file(p).await.map_err(err)?;
            }
        }
        i += 1;
    }
    for d in dirs.into_iter().rev() {
        s.remove_dir(d).await.map_err(err)?;
    }
    Ok(())
}

enum Transfer {
    Up { local: PathBuf, remote_dir: String },
    Down { remote: Vec<u8>, local: PathBuf },
}

fn spawn_transfer(
    s: &Arc<SftpSession>,
    emit: &Emitter,
    cancels: &Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
    t: Transfer,
) {
    let id = NEXT_TRANSFER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let flag = Arc::new(AtomicBool::new(false));
    cancels.lock().expect("lock").insert(id, flag.clone());
    let (s, emit, cancels) = (s.clone(), emit.clone(), cancels.clone());
    tokio::spawn(async move {
        let result = match t {
            Transfer::Up { local, remote_dir } => {
                upload(&s, &emit, id, &flag, local, &remote_dir).await
            }
            Transfer::Down { remote, local } => download(&s, &emit, id, &flag, remote, local).await,
        };
        cancels.lock().expect("lock").remove(&id);
        emit.send(SftpEvent::TransferDone { id, result });
    });
}

struct Progress<'a> {
    emit: &'a Emitter,
    id: u64,
    last: Instant,
}

impl Progress<'_> {
    fn tick(&mut self, done: u64, force: bool) {
        if force || self.last.elapsed() >= Duration::from_millis(100) {
            self.last = Instant::now();
            self.emit
                .send(SftpEvent::TransferProgress { id: self.id, done });
        }
    }
}

/// Error text of a transfer the user cancelled. A fixed marker, not shown as is:
/// the file panel recognises it in any language and shows "Cancelled".
pub const CANCELLED: &str = "cancelled";

async fn upload(
    s: &SftpSession,
    emit: &Emitter,
    id: u64,
    cancel: &AtomicBool,
    local: PathBuf,
    remote_dir: &str,
) -> Result<(), String> {
    let name = local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(unix)]
    let raw_name = {
        use std::os::unix::ffi::OsStrExt;
        local
            .file_name()
            .map(|n| n.as_bytes().to_vec())
            .unwrap_or_default()
    };
    #[cfg(not(unix))]
    let raw_name = name.clone().into_bytes();
    let mut f = tokio::fs::File::open(&local)
        .await
        .map_err(|e| e.to_string())?;
    let total = f.metadata().await.map_err(|e| e.to_string())?.len();
    emit.send(SftpEvent::TransferStarted {
        id,
        name,
        total,
        upload: true,
    });
    let remote = join_remote(remote_dir, &raw_name);
    let mut rf = s.create(remote.clone()).await.map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut p = Progress {
        emit,
        id,
        last: Instant::now(),
    };
    let res: Result<(), String> = async {
        loop {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(CANCELLED.to_owned());
            }
            let n = f.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            rf.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
            done += n as u64;
            p.tick(done, false);
        }
        rf.shutdown().await.map_err(|e| e.to_string())?;
        p.tick(done, true);
        Ok(())
    }
    .await;
    if res.is_err() {
        drop(rf);
        let _ = tokio::time::timeout(Duration::from_secs(5), s.remove_file(remote)).await;
    }
    res
}

async fn download(
    s: &SftpSession,
    emit: &Emitter,
    id: u64,
    cancel: &AtomicBool,
    remote: Vec<u8>,
    local: PathBuf,
) -> Result<(), String> {
    let name = String::from_utf8_lossy(remote.rsplit(|b| *b == b'/').next().unwrap_or(&remote))
        .into_owned();
    let mut rf = s.open(remote).await.map_err(|e| e.to_string())?;
    let total = rf.metadata().await.map(|m| m.len()).unwrap_or(0);
    emit.send(SftpEvent::TransferStarted {
        id,
        name,
        total,
        upload: false,
    });
    let mut f = tokio::fs::File::create(&local)
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut p = Progress {
        emit,
        id,
        last: Instant::now(),
    };
    let res: Result<(), String> = async {
        loop {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(CANCELLED.to_owned());
            }
            let n = rf.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
            done += n as u64;
            p.tick(done, false);
        }
        f.flush().await.map_err(|e| e.to_string())?;
        p.tick(done, true);
        Ok(())
    }
    .await;
    if res.is_err() {
        drop(f);
        let _ = tokio::fs::remove_file(&local).await;
    }
    res
}
