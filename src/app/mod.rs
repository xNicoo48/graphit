//! The main window.
mod sidebar;
mod statusbar;
mod tabbar;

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
    pub(crate) pending_prompts: Vec<PromptRequest>,
    secrets: Arc<dyn SecretStore>,
    ctx: Arc<OnceLock<egui::Context>>,
    themed: bool,
    pub(crate) side: sidebar::SidebarState,
    pub(crate) notice: Option<String>,
    pub(crate) palette_open: bool,
    focus_term: bool,
}

impl GraphitApp {
    pub fn new(paths: AppPaths, secrets: Arc<dyn SecretStore>) -> Self {
        let outcome = SessionStore::load(&paths.config_dir.join("sessions.toml"));
        let settings = Settings::load(&paths.config_dir.join("settings.toml"));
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
            pending_prompts: Vec::new(),
            secrets,
            ctx: Arc::new(OnceLock::new()),
            themed: false,
            side: sidebar::SidebarState::default(),
            notice: outcome.notice,
            palette_open: false,
            focus_term: false,
        }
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
        }
        let _ = self.ctx.set(ctx.clone());
        for t in &mut self.tabs {
            t.poll();
        }
        while let Ok(p) = self.prompts_rx.try_recv() {
            self.pending_prompts.push(p);
        }
        self.shortcuts(&ctx);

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
        egui::Panel::left("sidebar")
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
        egui::CentralPanel::default()
            .frame(Frame::new().fill(GRAPHIT.term))
            .show(ui, |ui| {
                self.terminal_area(ui);
            });
        sidebar::dialogs(self, &ctx);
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
        let id = egui::Id::unique(("term", tab.id));
        // The terminal is the default keyboard target whenever no other widget has focus.
        let nothing_focused = !ui.ctx().egui_wants_keyboard_input();
        let modal_open =
            self.side.editor.is_some() || self.side.confirm_delete.is_some() || self.palette_open;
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
            ui.painter().rect_filled(
                bar,
                0.0,
                if blocked {
                    theme::DANGER.gamma_multiply(0.25)
                } else {
                    GRAPHIT.chrome
                },
            );
            let text = if blocked {
                format!("{reason}  –  prüfen und ggf. mit ssh-keygen -R entfernen")
            } else {
                format!("Getrennt – Neu verbinden (R)   ·   {reason}")
            };
            ui.painter().text(
                bar.left_center() + egui::vec2(14.0, 0.0),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(13.0),
                if blocked { theme::DANGER } else { GRAPHIT.ink },
            );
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
}

/// Parse `#rrggbb`, falling back to the accent colour.
pub(crate) fn hex_color(s: &str) -> Color32 {
    Color32::from_hex(s).unwrap_or(GRAPHIT.accent)
}
