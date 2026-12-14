//! Quick-connect palette (⌘K / Ctrl+Shift+K).
use uuid::Uuid;

use egui::FontId;
use rust_i18n::t;

use super::sidebar::modal_frame;
use super::{GraphitApp, filter_sessions};
use crate::config::Session;
use crate::i18n::Language;
use crate::ssh::target::parse_address;
use crate::theme::{GRAPHIT, ON_ACCENT};

#[derive(Clone, Debug, PartialEq)]
pub enum PaletteItem {
    Session(Uuid),
    /// A typed `user@host:port`.
    Connect(String),
    Command(Command),
}

/// App commands offered when the query matches their name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    CheckUpdates,
    ToggleAutoUpdate,
    Language(Language),
}

impl Command {
    const ALL: [Command; 5] = [
        Command::CheckUpdates,
        Command::ToggleAutoUpdate,
        Command::Language(Language::En),
        Command::Language(Language::De),
        Command::Language(Language::Auto),
    ];

    /// The title shown in the palette (the toggle names what it will do).
    pub fn title(self, auto_on: bool) -> String {
        match self {
            Command::CheckUpdates => t!("palette.check_updates"),
            Command::ToggleAutoUpdate if auto_on => t!("palette.auto_update_off"),
            Command::ToggleAutoUpdate => t!("palette.auto_update_on"),
            Command::Language(l) => t!("palette.language", name = language_name(l)),
        }
        .into_owned()
    }

    fn matches(self, q: &str) -> bool {
        let q = q.to_lowercase();
        // Language commands also answer to both words for "language", so
        // someone who cannot read the current language still finds them.
        let extra: &[&str] = match self {
            Command::Language(_) => &["language", "sprache"],
            _ => &[],
        };
        q.len() >= 2
            && [self.title(true), self.title(false)]
                .iter()
                .map(|t| t.to_lowercase())
                .chain(extra.iter().map(|s| s.to_string()))
                .any(|t| t.contains(&q))
    }
}

/// A language's own name (never translated), or "Automatic" in the current language.
pub fn language_name(l: Language) -> String {
    match l {
        Language::En => "English".into(),
        Language::De => "Deutsch".into(),
        Language::Auto => t!("lang.auto").into_owned(),
    }
}

/// Matching sessions (at most 8), then `Connect(query)` if it parses as an address.
pub fn palette_items(query: &str, sessions: &[Session]) -> Vec<PaletteItem> {
    let q = query.trim();
    let mut v: Vec<PaletteItem> = filter_sessions(sessions, q)
        .into_iter()
        .take(8)
        .map(|s| PaletteItem::Session(s.id))
        .collect();
    // Commands before "connect to <query>": "update" is also a valid host name.
    v.extend(
        Command::ALL
            .into_iter()
            .filter(|c| c.matches(q))
            .map(PaletteItem::Command),
    );
    if !q.is_empty() && parse_address(q, "user").is_ok() {
        v.push(PaletteItem::Connect(q.to_owned()));
    }
    v
}

/// Palette input state.
#[derive(Default)]
pub struct PaletteState {
    pub query: String,
    pub selected: usize,
}

/// The palette overlay; runs only while `app.palette_open`.
pub fn show(app: &mut GraphitApp, ctx: &egui::Context) {
    if !app.palette_open {
        return;
    }
    let all = app.all_sessions();
    let items = palette_items(&app.palette.query, &all);
    if app.palette.selected >= items.len() {
        app.palette.selected = items.len().saturating_sub(1);
    }
    let mut chosen: Option<PaletteItem> = None;
    let mut close = false;
    let modal = egui::Modal::new(egui::Id::unique("palette"))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(460.0);
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.palette.query)
                    .hint_text(t!("palette.hint"))
                    .desired_width(f32::INFINITY)
                    .font(FontId::proportional(15.0)),
            );
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, t!("palette.quick_connect"))
            });
            if !r.has_focus() {
                r.request_focus();
            }
            ui.input(|i| {
                if i.key_pressed(egui::Key::ArrowDown) {
                    app.palette.selected =
                        (app.palette.selected + 1).min(items.len().saturating_sub(1));
                }
                if i.key_pressed(egui::Key::ArrowUp) {
                    app.palette.selected = app.palette.selected.saturating_sub(1);
                }
                if i.key_pressed(egui::Key::Enter) {
                    chosen = items.get(app.palette.selected).cloned();
                }
                if i.key_pressed(egui::Key::Escape) {
                    close = true;
                }
            });
            ui.add_space(8.0);
            for (n, item) in items.iter().enumerate() {
                let (title, sub) = match item {
                    PaletteItem::Session(id) => match all.iter().find(|s| s.id == *id) {
                        Some(s) => (s.name.clone(), format!("{}@{}", s.user, s.host)),
                        None => continue,
                    },
                    PaletteItem::Connect(a) => (
                        t!("palette.connect_to", address = a).into_owned(),
                        t!("palette.quick_connect").into_owned(),
                    ),
                    PaletteItem::Command(c) => (
                        c.title(app.settings.check_updates),
                        t!("palette.command").into_owned(),
                    ),
                };
                let (rect, resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 36.0),
                    egui::Sense::click(),
                );
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::ListItem, true, title.as_str())
                });
                let sel = n == app.palette.selected;
                if sel || resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        8.0,
                        if sel { GRAPHIT.accent } else { GRAPHIT.field },
                    );
                }
                let (ink, mute) = if sel {
                    (ON_ACCENT, ON_ACCENT)
                } else {
                    (GRAPHIT.ink, GRAPHIT.mute)
                };
                ui.painter().text(
                    rect.left_top() + egui::vec2(12.0, 5.0),
                    egui::Align2::LEFT_TOP,
                    title,
                    FontId::proportional(13.0),
                    ink,
                );
                ui.painter().text(
                    rect.left_top() + egui::vec2(12.0, 20.0),
                    egui::Align2::LEFT_TOP,
                    sub,
                    FontId::proportional(11.0),
                    mute,
                );
                if resp.clicked() {
                    chosen = Some(item.clone());
                }
            }
            if items.is_empty() {
                ui.label(egui::RichText::new(t!("common.no_matches")).color(GRAPHIT.mute));
            }
        });
    if modal.should_close() {
        close = true;
    }
    if let Some(item) = chosen {
        close = true;
        match item {
            PaletteItem::Session(id) => {
                if let Some(s) = all.iter().find(|s| s.id == id) {
                    app.open_session(s);
                }
            }
            PaletteItem::Connect(addr) => {
                if let Err(e) = app.open_address(&addr) {
                    app.dialogs.toast(format!("{addr}: {e}"));
                }
            }
            PaletteItem::Command(Command::CheckUpdates) => app.check_for_updates(true),
            PaletteItem::Command(Command::Language(l)) => app.set_language(l),
            PaletteItem::Command(Command::ToggleAutoUpdate) => {
                app.settings.check_updates = !app.settings.check_updates;
                app.save_settings();
            }
        }
    }
    if close {
        app.palette_open = false;
        app.palette = PaletteState::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str) -> Session {
        Session {
            id: Uuid::new_v4(),
            name: name.into(),
            group: String::new(),
            host: format!("{name}.lan"),
            port: 22,
            user: "deploy".into(),
            identity_file: None,
            color: "#e5484d".into(),
            via: vec![],
        }
    }

    #[test]
    fn palette_items_filters_and_offers_connect() {
        let all = vec![s("web-01"), s("db"), s("web-02")];
        let got = palette_items("web", &all);
        assert_eq!(
            got,
            vec![
                PaletteItem::Session(all[0].id),
                PaletteItem::Session(all[2].id),
                PaletteItem::Connect("web".into()),
            ]
        );
    }

    #[test]
    fn palette_items_offers_update_commands() {
        let want = vec![
            PaletteItem::Command(Command::CheckUpdates),
            PaletteItem::Command(Command::ToggleAutoUpdate),
        ];
        let mut with_connect = want.clone();
        with_connect.push(PaletteItem::Connect("update".into()));
        assert_eq!(palette_items("update", &[]), with_connect);
        assert_eq!(palette_items("Upd", &[])[..2], want[..]);
        assert_eq!(
            palette_items("check for", &[])[0],
            PaletteItem::Command(Command::CheckUpdates)
        );
        assert!(
            !palette_items("", &[s("a")])
                .iter()
                .any(|i| matches!(i, PaletteItem::Command(_)))
        );
    }

    #[test]
    fn palette_items_empty_query_lists_first_8() {
        let all: Vec<Session> = (0..12).map(|i| s(&format!("h{i}"))).collect();
        let got = palette_items("", &all);
        let want: Vec<PaletteItem> = all[..8]
            .iter()
            .map(|x| PaletteItem::Session(x.id))
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn palette_items_invalid_address_no_connect() {
        let got = palette_items("u@", &[s("web-01")]);
        assert!(
            !got.iter().any(|i| matches!(i, PaletteItem::Connect(_))),
            "{got:?}"
        );
    }
}
