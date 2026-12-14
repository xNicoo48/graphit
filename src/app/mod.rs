//! The main window.
mod dialogs;
mod files;
mod palette;
mod sidebar;
mod statusbar;
mod tabbar;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use egui::{Color32, CornerRadius, Frame, Margin};
use uuid::Uuid;

pub use sidebar::filter_sessions;

use crate::config::ssh_config::{SshConfigHost, load_ssh_config_from};
use crate::config::{Session, SessionStore, Settings};
use crate::ssh::connect::ConnectCtx;
use crate::ssh::prompt::{PromptRequest, PromptRx, PromptTx};
use crate::ssh::secrets::SecretStore;
use crate::ssh::target::{ResolveError, local_user, resolve_address, resolve_chain};
use crate::tab::{Tab, TabCmd, TabStatus, spawn_tab};
use crate::term::TermSize;
use crate::term::widget::{FONT_PX, TermView, cell_size};
use crate::theme::{self, GRAPHIT};

/// Where the app reads and writes its files. Tests point these at temp dirs.
#[derive(Clone, Debug)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub known_hosts: PathBuf,
    pub ssh_config: PathBuf,
    pub home: PathBuf,
    /// Where the update check asks for the latest release.
    pub update_url: String,
    /// The system's language (e.g. `de-DE`), used when the setting is `auto`.
    pub system_locale: String,
}

impl AppPaths {
    /// The real locations on this machine.
    pub fn system() -> Self {
        let home = directories::BaseDirs::new()
            .map(|d| d.home_dir().to_path_buf())
            .unwrap_or_else(|| ".".into());
        Self {
            config_dir: crate::config::config_dir(),
            known_hosts: crate::ssh::known_hosts::default_known_hosts(),
            ssh_config: home.join(".ssh").join("config"),
            home,
            update_url: crate::update::RELEASES_API.into(),
            system_locale: crate::i18n::system_locale(),
        }
    }
}

pub struct GraphitApp {
    pub(crate) paths: AppPaths,
    pub(crate) store: SessionStore,
    pub(crate) settings: Settings,
    pub(crate) ssh_hosts: Vec<SshConfigHost>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    rt: tokio::runtime::Runtime,
    prompts_tx: PromptTx,
    prompts_rx: PromptRx,
    pub(crate) dialogs: dialogs::Dialogs,
    pub(crate) files: HashMap<u64, files::FilesState>,
    pub(crate) palette: palette::PaletteState,
    secrets: Arc<dyn SecretStore>,
    ctx: Arc<OnceLock<egui::Context>>,
    themed: bool,
    pub(crate) side: sidebar::SidebarState,
    pub(crate) notice: Option<String>,
    pub(crate) palette_open: bool,
    focus_term: bool,
    /// No widget other than the terminal had keyboard focus when the frame began.
    kb_free_at_start: bool,
    /// When a panel width last changed and is not yet saved.
    layout_dirty: Option<std::time::Instant>,
    /// A newer release, once the update check found one.
    pub(crate) update_available: Option<crate::update::Release>,
    /// A running update check and whether the user asked for it.
    update_rx: Option<(std::sync::mpsc::Receiver<UpdateResult>, bool)>,
    /// The automatic check at start has been considered.
    update_started: bool,
}

type UpdateResult = Result<Option<crate::update::Release>, String>;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl GraphitApp {
    pub fn new(paths: AppPaths, secrets: Arc<dyn SecretStore>) -> Self {
        let outcome = SessionStore::load(&paths.config_dir.join("sessions.toml"));
        let settings = Settings::load(&paths.config_dir.join("settings.toml"));
        crate::i18n::apply(crate::i18n::resolve(
            settings.language,
            &paths.system_locale,
        ));
        let ssh_hosts = load_ssh_config_from(&paths.ssh_config, &paths.home);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("graphit-io")
            .build()
            .expect("tokio runtime");
        let (prompts_tx, prompts_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            paths,
            store: outcome.store,
            settings,
            ssh_hosts,
            tabs: Vec::new(),
            active: 0,
            rt,
            prompts_tx,
            prompts_rx,
            dialogs: dialogs::Dialogs::default(),
            files: HashMap::new(),
            palette: palette::PaletteState::default(),
            secrets,
            ctx: Arc::new(OnceLock::new()),
            themed: false,
            side: sidebar::SidebarState::default(),
            notice: outcome.notice,
            palette_open: false,
            focus_term: false,
            kb_free_at_start: true,
            layout_dirty: None,
            update_available: None,
            update_rx: None,
            update_started: false,
        }
    }

    /// Write settings.toml as it is now.
    pub fn save_settings(&self) {
        if let Err(e) = self
            .settings
            .save(&self.paths.config_dir.join("settings.toml"))
        {
            tracing::warn!("settings.toml: {e}");
        }
    }

    /// Ask GitHub for the latest release in the background. `manual`: the user
    /// asked, so the result is reported even when there is nothing new.
    pub fn check_for_updates(&mut self, manual: bool) {
        if self.update_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let url = self.paths.update_url.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            let r = crate::update::fetch_latest(&url, env!("CARGO_PKG_VERSION"));
            let _ = tx.send(r);
            if let Some(c) = ctx.get() {
                c.request_repaint();
            }
        });
        self.update_rx = Some((rx, manual));
    }

    /// Start the daily check once, and pick up a finished check's result.
    fn poll_updates(&mut self) {
        if !self.update_started {
            self.update_started = true;
            if self.settings.check_updates
                && crate::update::due(self.settings.last_update_check, unix_now())
            {
                self.check_for_updates(false);
            }
        }
        let Some((rx, manual)) = &self.update_rx else {
            return;
        };
        let manual = *manual;
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("update check stopped".into()),
        };
        self.update_rx = None;
        match r {
            Ok(found) => {
                self.settings.last_update_check = unix_now();
                self.save_settings();
                match found {
                    Some(rel) => {
                        if manual {
                            self.dialogs
                                .toast(format!("Neue Version {} verfügbar", rel.version));
                        }
                        self.update_available = Some(rel);
                    }
                    None if manual => self.dialogs.toast(format!(
                        "Graphit ist aktuell ({})",
                        env!("CARGO_PKG_VERSION")
                    )),
                    None => {}
                }
            }
            Err(e) => {
                tracing::info!("update check: {e}");
                if manual {
                    self.dialogs
                        .toast(format!("Update-Prüfung fehlgeschlagen: {e}"));
                }
            }
        }
    }

    /// Open the quick-connect palette (⌘K / Strg+Shift+K).
    pub fn open_palette(&mut self) {
        self.palette_open = true;
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    /// Write window size, panel widths and toggles to settings.toml.
    pub fn save_layout(&mut self, ctx: &egui::Context) {
        if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
            self.settings.window_size = [r.width(), r.height()];
        }
        self.layout_dirty = None;
        if let Err(e) = self
            .settings
            .save(&self.paths.config_dir.join("settings.toml"))
        {
            tracing::warn!("settings.toml: {e}");
        }
    }

    /// Note a panel width; saves 500 ms after the last change.
    fn track_width(&mut self, which: fn(&mut Settings) -> &mut f32, w: f32) {
        let slot = which(&mut self.settings);
        if (*slot - w).abs() > 1.0 {
            *slot = w;
            self.layout_dirty = Some(std::time::Instant::now());
        }
    }

    /// Queue a prompt as if a connection had asked (also used by tests).
    pub fn push_prompt(&mut self, p: PromptRequest) {
        self.dialogs.push(p);
    }

    /// Status of tab `i` (for tests and the status bar).
    pub fn tab_status(&self, i: usize) -> Option<TabStatus> {
        self.tabs.get(i).map(|t| t.status.clone())
    }

    /// Visible text of tab `i` (for tests).
    pub fn tab_screen(&self, i: usize) -> Vec<String> {
        self.tabs
            .get(i)
            .and_then(|t| t.term.lock().ok().map(|t| t.text_lines()))
            .unwrap_or_default()
    }

    pub fn set_search(&mut self, q: &str) {
        self.side.search = q.to_owned();
    }

    /// Sessions from sessions.toml plus the read-only ssh-config hosts.
    pub(crate) fn all_sessions(&self) -> Vec<Session> {
        let me = local_user();
        let mut v = self.store.sessions.clone();
        v.extend(self.ssh_hosts.iter().map(|h| h.to_session(&me)));
        v
    }

    pub(crate) fn is_ssh_config(&self, id: Uuid) -> bool {
        !self.store.sessions.iter().any(|s| s.id == id)
    }

    fn connect_ctx(&self) -> ConnectCtx {
        ConnectCtx {
            known_hosts: self.paths.known_hosts.clone(),
            prompts: self.prompts_tx.clone(),
            secrets: self.secrets.clone(),
            use_agent: true,
        }
    }

    fn repaint(&self) -> crate::tab::Repaint {
        let ctx = self.ctx.clone();
        Arc::new(move || {
            if let Some(c) = ctx.get() {
                c.request_repaint();
            }
        })
    }

    fn initial_size(&self) -> TermSize {
        match self.ctx.get() {
            Some(c) => {
                let (w, h) = cell_size(c, FONT_PX);
                TermSize {
                    cols: 80,
                    rows: 24,
                    cell_w: w,
                    cell_h: h,
                }
            }
            None => TermSize {
                cols: 80,
                rows: 24,
                cell_w: 8.0,
                cell_h: 16.0,
            },
        }
    }

    fn push_tab(
        &mut self,
        title: String,
        hops: Vec<crate::ssh::target::HopSpec>,
        session: Option<&Session>,
    ) {
        let mut tab = spawn_tab(
            self.rt.handle(),
            title,
            hops,
            self.connect_ctx(),
            self.initial_size(),
            self.settings.scrollback,
            self.repaint(),
        );
        if let Some(s) = session {
            tab.session_id = Some(s.id);
            tab.color = s.color.clone();
        }
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.focus_term = true;
    }

    /// Open a new tab for a saved session.
    pub fn open_session(&mut self, s: &Session) {
        match resolve_chain(s, &self.all_sessions(), &self.ssh_hosts, &local_user()) {
            Ok(hops) => self.push_tab(s.name.clone(), hops, Some(s)),
            Err(e) => self.notice = Some(format!("{}: {e}", s.name)),
        }
    }

    /// Open a new tab for a typed `user@host:port` (or ssh-config alias).
    pub fn open_address(&mut self, addr: &str) -> Result<(), ResolveError> {
        let hops = resolve_address(addr, &self.all_sessions(), &self.ssh_hosts, &local_user())?;
        let title = hops
            .last()
            .map(|h| h.host.clone())
            .unwrap_or_else(|| addr.to_owned());
        self.push_tab(title, hops, None);
        Ok(())
    }

    pub(crate) fn close_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.tabs.remove(idx);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len().saturating_sub(1);
            }
        }
    }

    pub(crate) fn save_store(&mut self) {
        if let Err(e) = self.store.save() {
            self.notice = Some(format!("Sessions konnten nicht gespeichert werden: {e}"));
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let mac = cfg!(target_os = "macos");
        // On Linux/Windows Ctrl+K and Ctrl+W belong to the shell, so Graphit uses Ctrl+Shift.
        let primary = |m: egui::Modifiers| {
            if mac {
                m.mac_cmd || m.command
            } else {
                m.ctrl && m.shift
            }
        };
        let mut actions: Vec<egui::Key> = Vec::new();
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                {
                    let digit = matches!(
                        key,
                        egui::Key::Num1
                            | egui::Key::Num2
                            | egui::Key::Num3
                            | egui::Key::Num4
                            | egui::Key::Num5
                            | egui::Key::Num6
                            | egui::Key::Num7
                            | egui::Key::Num8
                            | egui::Key::Num9
                    );
                    let tab_switch = digit
                        && (if mac {
                            modifiers.mac_cmd || modifiers.command
                        } else {
                            modifiers.ctrl
                        });
                    if tab_switch
                        || (primary(*modifiers) && matches!(key, egui::Key::K | egui::Key::W))
                    {
                        actions.push(*key);
                    }
                }
            }
        });
        for k in actions {
            match k {
                egui::Key::K => self.palette_open = true,
                egui::Key::W => self.close_tab(self.active),
                k => {
                    let n = k.name().parse::<usize>().unwrap_or(1);
                    if n >= 1 && n <= self.tabs.len() {
                        self.active = n - 1;
                        self.focus_term = true;
                    }
                }
            }
        }
        // Swallow the handled keys so the terminal does not see them.
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key { key, modifiers, .. } => {
                    !(primary(*modifiers) && matches!(key, egui::Key::K | egui::Key::W))
                }
                _ => true,
            })
        });
    }

    /// One frame of the whole UI.
    pub fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        if !self.themed {
            theme::apply(&ctx);
            self.themed = true;
            tracing::info!("first frame");
        }
        let _ = self.ctx.set(ctx.clone());
        self.poll_updates();
        for t in &mut self.tabs {
            t.poll();
        }
        while let Ok(p) = self.prompts_rx.try_recv() {
            self.dialogs.push(p);
        }
        for t in &self.tabs {
            let st = self.files.entry(t.id).or_default();
            for ev in t.sftp.drain() {
                st.apply(ev, &t.sftp);
            }
        }
        let open: Vec<u64> = self.tabs.iter().map(|t| t.id).collect();
        self.files.retain(|id, _| open.contains(id));
        self.shortcuts(&ctx);
        // A text field that gives up focus on Enter does so mid-frame; without this
        // the terminal, drawn later, would see the same Enter.
        let term_id = self.tabs.get(self.active).map(|t| term_id(t.id));
        self.kb_free_at_start = ctx
            .memory(|m| m.focused())
            .is_none_or(|f| Some(f) == term_id);
        if !cfg!(target_os = "macos") && !self.kb_free_at_start {
            clipboard_keys(&ctx);
        }

        let toggles_before = (
            self.settings.files_visible,
            self.settings.show_hidden,
            self.settings.collapsed_groups.clone(),
        );
        let chrome = Frame::new().fill(GRAPHIT.chrome);
        egui::Panel::top("tabbar")
            .exact_size(38.0)
            .frame(chrome)
            .show_separator_line(false)
            .show(ui, |ui| {
                tabbar::show(self, ui);
            });
        egui::Panel::bottom("statusbar")
            .exact_size(26.0)
            .frame(chrome)
            .show_separator_line(false)
            .show(ui, |ui| {
                statusbar::show(self, ui);
            });
        let side = egui::Panel::left("sidebar")
            .resizable(true)
            .default_size(self.settings.sidebar_width)
            .size_range(170.0..=420.0)
            .frame(
                Frame::new()
                    .fill(GRAPHIT.side)
                    .inner_margin(Margin::symmetric(10, 12)),
            )
            .show(ui, |ui| {
                sidebar::show(self, ui);
            });
        self.track_width(|s| &mut s.sidebar_width, side.response.rect.width());
        if self.settings.files_visible {
            let files = egui::Panel::right("files")
                .resizable(true)
                .default_size(self.settings.files_width)
                .size_range(200.0..=520.0)
                .frame(
                    Frame::new()
                        .fill(GRAPHIT.side)
                        .inner_margin(Margin::symmetric(10, 12)),
                )
                .show(ui, |ui| {
                    files::show(self, ui);
                });
            self.track_width(|s| &mut s.files_width, files.response.rect.width());
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(GRAPHIT.term))
            .show(ui, |ui| {
                self.terminal_area(ui);
            });
        sidebar::dialogs(self, &ctx);
        palette::show(self, &ctx);
        let toggles_after = (
            self.settings.files_visible,
            self.settings.show_hidden,
            self.settings.collapsed_groups.clone(),
        );
        if toggles_before != toggles_after {
            self.layout_dirty = Some(std::time::Instant::now());
        }
        if let Some(t) = self.layout_dirty {
            let wait = std::time::Duration::from_millis(500);
            if t.elapsed() >= wait {
                self.save_layout(&ctx);
            } else {
                ctx.request_repaint_after(wait - t.elapsed());
            }
        }
        self.dialogs.show(&ctx);
        self.notice_toast(&ctx);
    }

    fn terminal_area(&mut self, ui: &mut egui::Ui) {
        let Some(tab) = self.tabs.get(self.active) else {
            ui.centered_and_justified(|ui| {
                let key = if cfg!(target_os = "macos") {
                    "⌘K"
                } else {
                    "Strg+Shift+K"
                };
                ui.label(
                    egui::RichText::new(format!(
                        "Doppelklick auf eine Session oder {key} für eine Schnellverbindung"
                    ))
                    .color(GRAPHIT.mute),
                );
            });
            return;
        };
        let id = term_id(tab.id);
        // The terminal is the default keyboard target whenever no other widget has focus.
        let free_now = ui.ctx().memory(|m| m.focused()).is_none_or(|f| f == id);
        let nothing_focused = self.kb_free_at_start && free_now;
        let modal_open = self.side.editor.is_some()
            || self.side.confirm_delete.is_some()
            || self.palette_open
            || self.dialogs.is_open();
        let focused = std::mem::take(&mut self.focus_term) || (nothing_focused && !modal_open);
        let resp = TermView {
            term: &tab.term,
            focused,
            id,
        }
        .show(ui);
        if let Some(s) = resp.new_size {
            tab.send(TabCmd::Resize(s));
        }
        if let Some(text) = resp.copied {
            ui.ctx().copy_text(text);
        }
        let disconnected = matches!(tab.status, TabStatus::Disconnected(_));
        if disconnected {
            let reconnect = resp.input.iter().any(|b| *b == b'r' || *b == b'R');
            if reconnect {
                tab.send(TabCmd::Reconnect);
            }
            let rect = ui.max_rect();
            let bar = egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.max.y - 36.0), rect.max);
            let reason = match &tab.status {
                TabStatus::Disconnected(r) => r.clone(),
                _ => String::new(),
            };
            let blocked = reason.contains("Host-Key") && reason.contains("geändert");
            if blocked {
                let hint = tab
                    .hops
                    .iter()
                    .find(|h| reason.contains(&h.label))
                    .map(|h| keygen_hint(&h.host, h.port));
                let known_hosts = self.paths.known_hosts.display().to_string();
                host_key_changed(ui, rect, &reason, &known_hosts, hint.as_deref());
            } else {
                ui.painter().rect_filled(bar, 0.0, GRAPHIT.chrome);
                ui.painter().text(
                    bar.left_center() + egui::vec2(14.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    format!("Getrennt – Neu verbinden (R)   ·   {reason}"),
                    egui::FontId::proportional(13.0),
                    GRAPHIT.ink,
                );
            }
        } else if !resp.input.is_empty() {
            tab.send(TabCmd::Input(resp.input));
        }
    }

    fn notice_toast(&mut self, ctx: &egui::Context) {
        let Some(msg) = self.notice.clone() else {
            return;
        };
        egui::Area::new(egui::Id::unique("notice"))
            .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -40.0))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(GRAPHIT.field)
                    .corner_radius(CornerRadius::same(10))
                    .stroke(egui::Stroke::new(1.0, GRAPHIT.edge))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&msg).color(GRAPHIT.ink));
                            if ui.button("OK").clicked() {
                                self.notice = None;
                            }
                        });
                    });
            });
    }
}

impl eframe::App for GraphitApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
    }

    fn on_exit(&mut self) {
        if let Some(ctx) = self.ctx.get().cloned() {
            self.save_layout(&ctx);
        }
    }
}

/// Red, framed warning over the terminal. Deliberately has no button that
/// would connect anyway: the user has to fix known_hosts themselves.
fn host_key_changed(
    ui: &mut egui::Ui,
    area: egui::Rect,
    reason: &str,
    known_hosts: &str,
    hint: Option<&str>,
) {
    let w = (area.width() - 48.0).clamp(240.0, 560.0);
    let rect = egui::Rect::from_center_size(area.center(), egui::vec2(w, 190.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        Frame::new()
            .fill(GRAPHIT.bg)
            .stroke(egui::Stroke::new(1.5, theme::DANGER))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                ui.set_width(w - 36.0);
                ui.label(
                    egui::RichText::new("Achtung: Host-Key hat sich geändert")
                        .size(16.0)
                        .family(egui::FontFamily::Name(theme::UI_FONT_BOLD.into()))
                        .color(theme::DANGER),
                );
                ui.add_space(6.0);
                ui.label(egui::RichText::new(reason).color(GRAPHIT.ink));
                ui.label(
                    egui::RichText::new(
                        "Das kann ein Angriff sein (Man-in-the-Middle) oder ein neu \
                         installierter Server. Prüfe den Schlüssel, bevor du den alten Eintrag entfernst.",
                    )
                    .color(GRAPHIT.mute),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(known_hosts)
                        .family(egui::FontFamily::Name(theme::MONO_FONT.into()))
                        .color(GRAPHIT.mute),
                );
                if let Some(h) = hint {
                    ui.label(
                        egui::RichText::new(h)
                            .family(egui::FontFamily::Name(theme::MONO_FONT.into()))
                            .color(GRAPHIT.ink),
                    );
                }
                ui.label(egui::RichText::new("Danach mit R neu verbinden.").color(GRAPHIT.mute));
            });
    });
}

/// Command that removes a host's entry from known_hosts, in the
/// `[host]:port` form Graphit (and OpenSSH) writes for non-22 ports.
pub(crate) fn keygen_hint(host: &str, port: u16) -> String {
    if port == 22 {
        format!("ssh-keygen -R {host}")
    } else {
        format!("ssh-keygen -R \"[{host}]:{port}\"")
    }
}

/// With `clipboard_shortcuts` off, text fields no longer get Copy/Cut/Paste from
/// Ctrl+C/X/V. Translate them back while a field (not the terminal) has focus.
fn clipboard_keys(ctx: &egui::Context) {
    let mut paste = false;
    ctx.input_mut(|i| {
        let mut out = Vec::with_capacity(i.events.len());
        for e in i.events.drain(..) {
            match &e {
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if modifiers.ctrl && !modifiers.shift && !modifiers.alt => match (key, pressed) {
                    (egui::Key::C, true) => out.push(egui::Event::Copy),
                    (egui::Key::X, true) => out.push(egui::Event::Cut),
                    (egui::Key::V, true) => paste = true,
                    (egui::Key::C | egui::Key::X | egui::Key::V, false) => {}
                    _ => out.push(e),
                },
                _ => out.push(e),
            }
        }
        i.events = out;
    });
    if paste {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
    }
}

/// The window and taskbar icon (the bundles carry their own icon files).
fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon/graphit-256.png"))
        .expect("embedded icon is a valid PNG")
}

/// Window options. Keeps Ctrl+C/X/V as plain keys on Linux/Windows so they reach
/// the shell; Graphit maps the clipboard itself (see `clipboard_keys`).
pub fn native_options(settings: &Settings) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Graphit")
            .with_app_id("graphit")
            .with_inner_size(settings.window_size)
            .with_min_inner_size([720.0, 420.0])
            .with_drag_and_drop(true)
            .with_icon(Arc::new(app_icon())),
        clipboard_shortcuts: cfg!(target_os = "macos"),
        ..Default::default()
    }
}

fn term_id(tab: u64) -> egui::Id {
    egui::Id::unique(("term", tab))
}

/// Parse `#rrggbb`, falling back to the accent colour.
pub(crate) fn hex_color(s: &str) -> Color32 {
    Color32::from_hex(s).unwrap_or(GRAPHIT.accent)
}

#[cfg(test)]
mod tests {
    use super::keygen_hint;

    #[test]
    fn window_has_the_app_icon() {
        let o = super::native_options(&crate::config::Settings::default());
        let icon = o.viewport.icon.expect("window icon set");
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }

    #[test]
    fn native_options_leave_ctrl_c_to_the_shell() {
        // egui-winit would turn Ctrl+C/X/V into Copy/Cut/Paste and swallow the key,
        // so the shell would never see Ctrl+C. Only macOS keeps them (⌘C ≠ Ctrl+C).
        let o = super::native_options(&crate::config::Settings::default());
        assert_eq!(o.clipboard_shortcuts, cfg!(target_os = "macos"));
    }

    #[test]
    fn keygen_hint_matches_known_hosts_format() {
        assert_eq!(keygen_hint("web.lan", 22), "ssh-keygen -R web.lan");
        assert_eq!(
            keygen_hint("web.lan", 2222),
            "ssh-keygen -R \"[web.lan]:2222\""
        );
        assert_eq!(keygen_hint("::1", 22), "ssh-keygen -R ::1");
    }
}
