//! One terminal tab: its connection task, status and terminal.
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use russh::ChannelMsg;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::sftp::SftpHandle;
use crate::ssh::connect::{ConnInfo, ConnectCtx, ConnectError, Connection, connect_chain};
use crate::ssh::target::HopSpec;
use crate::term::{EventProxy, SharedTerm, TermEvent, TermSize, TermState};

#[derive(Clone, Debug, PartialEq)]
pub enum TabStatus {
    Connecting,
    Connected,
    Disconnected(String),
}

#[derive(Debug)]
pub enum TabCmd {
    Input(Vec<u8>),
    Resize(TermSize),
    Reconnect,
    Close,
}

#[derive(Debug)]
pub enum TabEvent {
    Status(TabStatus),
    Info(ConnInfo),
    Latency(Duration),
    Title(String),
    Bell,
    /// The last connect failed because this hop's host key changed.
    HostKeyChanged(String),
}

pub type Repaint = Arc<dyn Fn() + Send + Sync>;
type Proxy = Arc<Mutex<std::sync::mpsc::Receiver<TermEvent>>>;

pub struct Tab {
    pub id: u64,
    pub title: String,
    pub session_id: Option<Uuid>,
    pub color: String,
    pub hops: Vec<HopSpec>,
    pub term: SharedTerm,
    pub status: TabStatus,
    pub info: Option<ConnInfo>,
    pub latency: Option<Duration>,
    pub remote_title: Option<String>,
    pub bell: bool,
    /// Set when the last connect was blocked by a changed host key of this hop
    /// (independent of the language of the error text).
    pub host_key_changed: Option<String>,
    pub cmd: mpsc::UnboundedSender<TabCmd>,
    pub events: std::sync::mpsc::Receiver<TabEvent>,
    pub sftp: SftpHandle,
}

static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Grey line written into the terminal when the connection ends.
fn disconnect_mark() -> String {
    format!(
        "\r\n\x1b[90m[{}]\x1b[0m\r\n",
        rust_i18n::t!("tab.disconnected_mark")
    )
}

/// Create a tab and start connecting immediately.
pub fn spawn_tab(
    rt: &tokio::runtime::Handle,
    title: String,
    hops: Vec<HopSpec>,
    ctx: ConnectCtx,
    size: TermSize,
    scrollback: usize,
    repaint: Repaint,
) -> Tab {
    let (proxy_tx, proxy_rx) = std::sync::mpsc::channel();
    let term = Arc::new(Mutex::new(TermState::new(
        size,
        scrollback,
        EventProxy(proxy_tx),
    )));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = std::sync::mpsc::channel();
    let sftp = SftpHandle::new(rt.clone(), repaint.clone());
    let task = TabTask {
        hops: hops.clone(),
        ctx,
        term: term.clone(),
        events: ev_tx,
        repaint,
        sftp: sftp.clone(),
    };
    rt.spawn(task.run(cmd_rx, Arc::new(Mutex::new(proxy_rx))));
    Tab {
        id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        title,
        session_id: None,
        color: crate::config::SESSION_COLORS[5].to_owned(),
        hops,
        term,
        status: TabStatus::Connecting,
        info: None,
        latency: None,
        remote_title: None,
        bell: false,
        host_key_changed: None,
        cmd: cmd_tx,
        events: ev_rx,
        sftp,
    }
}

impl Tab {
    /// Apply pending events from the connection task.
    pub fn poll(&mut self) {
        while let Ok(e) = self.events.try_recv() {
            match e {
                TabEvent::Status(s) => {
                    if s != TabStatus::Connected {
                        self.latency = None;
                    }
                    if s == TabStatus::Connecting {
                        self.host_key_changed = None;
                    }
                    self.status = s;
                }
                TabEvent::Info(i) => self.info = Some(i),
                TabEvent::Latency(l) => self.latency = Some(l),
                TabEvent::Title(t) => self.remote_title = Some(t),
                TabEvent::Bell => self.bell = true,
                TabEvent::HostKeyChanged(hop) => self.host_key_changed = Some(hop),
            }
        }
    }

    pub fn send(&self, cmd: TabCmd) {
        let _ = self.cmd.send(cmd);
    }
}

const LOCALE_VARS: [&str; 14] = [
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LC_NUMERIC",
    "LC_TIME",
    "LC_COLLATE",
    "LC_MONETARY",
    "LC_MESSAGES",
    "LC_PAPER",
    "LC_NAME",
    "LC_ADDRESS",
    "LC_TELEPHONE",
    "LC_MEASUREMENT",
    "LC_IDENTIFICATION",
];

/// Locale variables to send to the server, like OpenSSH's `SendEnv LANG LC_*`.
/// With no locale set at all (a GUI app started from the macOS Finder) it sends
/// `LANG=C.UTF-8`, so remote programs don't fall back to ASCII.
pub fn locale_env(var: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let found: Vec<(String, String)> = LOCALE_VARS
        .iter()
        .filter_map(|k| var(k).filter(|v| !v.is_empty()).map(|v| (k.to_string(), v)))
        .collect();
    if found.is_empty() {
        vec![("LANG".into(), "C.UTF-8".into())]
    } else {
        found
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        let _ = self.cmd.send(TabCmd::Close);
    }
}

struct TabTask {
    hops: Vec<HopSpec>,
    ctx: ConnectCtx,
    term: SharedTerm,
    events: std::sync::mpsc::Sender<TabEvent>,
    repaint: Repaint,
    sftp: SftpHandle,
}

enum End {
    Closed,
    Lost(String),
}

impl TabTask {
    fn emit(&self, e: TabEvent) {
        let _ = self.events.send(e);
        (self.repaint)();
    }

    fn feed(&self, bytes: &[u8]) {
        if let Ok(mut t) = self.term.lock() {
            t.feed(bytes);
        }
        (self.repaint)();
    }

    async fn run(self, mut cmds: mpsc::UnboundedReceiver<TabCmd>, proxy: Proxy) {
        loop {
            self.emit(TabEvent::Status(TabStatus::Connecting));
            let reason = match connect_chain(&self.hops, &self.ctx).await {
                Err(e) => {
                    if let ConnectError::HostKeyChanged { hop, .. } = &e {
                        self.emit(TabEvent::HostKeyChanged(hop.clone()));
                    }
                    e.to_string()
                }
                Ok(conn) => {
                    let end = self.session(conn, &mut cmds, proxy.clone()).await;
                    self.sftp.detach();
                    match end {
                        End::Closed => return,
                        End::Lost(r) => r,
                    }
                }
            };
            self.feed(disconnect_mark().as_bytes());
            self.emit(TabEvent::Status(TabStatus::Disconnected(reason)));
            // Wait for the user to reconnect or close the tab.
            loop {
                match cmds.recv().await {
                    None | Some(TabCmd::Close) => return,
                    Some(TabCmd::Reconnect) => break,
                    Some(TabCmd::Resize(s)) => {
                        if let Ok(mut t) = self.term.lock() {
                            t.resize(s);
                        }
                    }
                    Some(TabCmd::Input(_)) => {}
                }
            }
        }
    }

    /// Run one shell session; returns why it ended.
    async fn session(
        &self,
        conn: Connection,
        cmds: &mut mpsc::UnboundedReceiver<TabCmd>,
        proxy: Proxy,
    ) -> End {
        let lost = |e: russh::Error| End::Lost(e.to_string());
        let size = self.term.lock().map(|t| t.size()).unwrap_or(TermSize {
            cols: 80,
            rows: 24,
            cell_w: 8.0,
            cell_h: 16.0,
        });
        let channel = match conn.handle.channel_open_session().await {
            Ok(c) => c,
            Err(e) => return lost(e),
        };
        let px = |n: u16, cell: f32| (n as f32 * cell) as u32;
        if let Err(e) = channel
            .request_pty(
                false,
                "xterm-256color",
                size.cols as u32,
                size.rows as u32,
                px(size.cols, size.cell_w),
                px(size.rows, size.cell_h),
                &[],
            )
            .await
        {
            return lost(e);
        }
        for (k, v) in locale_env(|k| std::env::var(k).ok()) {
            // Servers without `AcceptEnv` refuse this; that's fine.
            let _ = channel.set_env(false, k, v).await;
        }
        if let Err(e) = channel.request_shell(false).await {
            return lost(e);
        }
        self.emit(TabEvent::Info(conn.info.clone()));
        self.emit(TabEvent::Status(TabStatus::Connected));
        self.sftp.attach(&conn.handle).await;

        let (mut read, write) = channel.split();
        let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let term = self.term.clone();
        let events = self.events.clone();
        let repaint = self.repaint.clone();
        // Reader: remote output -> terminal. Runs separately so floods never block input.
        let mut reader = tokio::spawn(async move {
            loop {
                match read.wait().await {
                    Some(ChannelMsg::Data { data })
                    | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if let Ok(mut t) = term.lock() {
                            t.feed(&data);
                        }
                        let pending: Vec<TermEvent> = proxy
                            .lock()
                            .map(|p| p.try_iter().collect())
                            .unwrap_or_default();
                        for e in pending {
                            match e {
                                TermEvent::PtyWrite(b) => {
                                    let _ = reply_tx.send(b);
                                }
                                TermEvent::Title(t) => {
                                    let _ = events.send(TabEvent::Title(t));
                                }
                                TermEvent::Bell => {
                                    let _ = events.send(TabEvent::Bell);
                                }
                                TermEvent::ClipboardStore(_) => {}
                            }
                        }
                        repaint();
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        tracing::debug!("exit status {exit_status}");
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        break rust_i18n::t!("tab.session_ended").into_owned();
                    }
                    Some(_) => {}
                }
            }
        });
        let mut ping = tokio::time::interval(Duration::from_secs(5));
        ping.tick().await;
        let handle = Arc::new(conn.handle);
        let _jumps = conn.jumps;
        let (lat_tx, mut lat_rx) = mpsc::unbounded_channel::<Duration>();
        let end = loop {
            tokio::select! {
                r = &mut reader => {
                    break End::Lost(r.unwrap_or_else(|_| rust_i18n::t!("tab.internal_error").into_owned()));
                }
                c = cmds.recv() => match c {
                    None | Some(TabCmd::Close) => break End::Closed,
                    Some(TabCmd::Input(b)) => {
                        if let Err(e) = write.data_bytes(b).await { break lost(e); }
                    }
                    Some(TabCmd::Resize(s)) => {
                        if let Ok(mut t) = self.term.lock() { t.resize(s); }
                        let _ = write
                            .window_change(s.cols as u32, s.rows as u32, px(s.cols, s.cell_w), px(s.rows, s.cell_h))
                            .await;
                    }
                    Some(TabCmd::Reconnect) => {}
                },
                Some(b) = reply_rx.recv() => {
                    if let Err(e) = write.data_bytes(b).await { break lost(e); }
                }
                _ = ping.tick() => {
                    let h = handle.clone();
                    let tx = lat_tx.clone();
                    tokio::spawn(async move {
                        let t0 = Instant::now();
                        if h.send_ping().await.is_ok() {
                            let _ = tx.send(t0.elapsed());
                        }
                    });
                }
                Some(l) = lat_rx.recv() => self.emit(TabEvent::Latency(l)),
            }
        };
        reader.abort();
        let _ = handle
            .disconnect(russh::Disconnect::ByApplication, "", "de")
            .await;
        end
    }
}

#[cfg(test)]
mod locale_tests {
    use super::locale_env;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn forwards_lang_and_lc_vars() {
        let got = locale_env(env(&[
            ("LANG", "de_DE.UTF-8"),
            ("LC_TIME", "en_GB.UTF-8"),
            ("HOME", "/x"),
        ]));
        assert_eq!(
            got,
            vec![
                ("LANG".to_string(), "de_DE.UTF-8".to_string()),
                ("LC_TIME".to_string(), "en_GB.UTF-8".to_string())
            ]
        );
    }

    #[test]
    fn falls_back_to_utf8_when_nothing_set() {
        // GUI apps started from the macOS Finder get no LANG at all.
        assert_eq!(
            locale_env(env(&[])),
            vec![("LANG".to_string(), "C.UTF-8".to_string())]
        );
    }

    #[test]
    fn lc_all_alone_still_gets_no_lang_fallback() {
        let got = locale_env(env(&[("LC_ALL", "de_DE.UTF-8")]));
        assert_eq!(got, vec![("LC_ALL".to_string(), "de_DE.UTF-8".to_string())]);
    }
}
