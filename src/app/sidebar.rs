//! Left sidebar: search, grouped sessions, session editor.
use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use uuid::Uuid;

use rust_i18n::t;

use super::{GraphitApp, hex_color};
use crate::config::sessions::display_group;
use crate::config::{JumpRef, SESSION_COLORS, Session, initials};
use crate::ssh::target::parse_address;
use crate::theme::{self, GRAPHIT, ON_ACCENT};

#[derive(Default)]
pub struct SidebarState {
    pub search: String,
    pub selected: Option<Uuid>,
    pub editor: Option<Editor>,
    pub confirm_delete: Option<Uuid>,
}

/// Session editor form.
pub struct Editor {
    pub session: Session,
    pub port: String,
    pub key: String,
    pub is_new: bool,
    pub error: Option<String>,
    pub new_jump: String,
}

impl Editor {
    fn new(session: Session, is_new: bool) -> Self {
        Self {
            port: session.port.to_string(),
            key: session
                .identity_file
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            session,
            is_new,
            error: None,
            new_jump: String::new(),
        }
    }
}

/// Case-insensitive match on name, host, user and group.
pub fn filter_sessions<'a>(all: &'a [Session], query: &str) -> Vec<&'a Session> {
    let q = query.trim().to_lowercase();
    all.iter()
        .filter(|s| {
            q.is_empty()
                || [&s.name, &s.host, &s.user, &s.group]
                    .iter()
                    .any(|f| f.to_lowercase().contains(&q))
        })
        .collect()
}

fn blank_session(group: &str) -> Session {
    Session {
        id: Uuid::new_v4(),
        name: String::new(),
        group: group.to_owned(),
        host: String::new(),
        port: 22,
        user: String::new(),
        identity_file: None,
        color: SESSION_COLORS[5].to_owned(),
        via: vec![],
    }
}

pub fn show(app: &mut GraphitApp, ui: &mut egui::Ui) {
    let hint = if cfg!(target_os = "macos") {
        format!("{}  ⌘K", t!("sidebar.search"))
    } else {
        t!("sidebar.search").into_owned()
    };
    let row = Vec2::new(ui.available_width(), 26.0);
    ui.allocate_ui_with_layout(
        row,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let plus = ui
                .add(egui::Button::new(RichText::new("+").size(16.0)).min_size(Vec2::splat(26.0)));
            if plus.on_hover_text(t!("sidebar.new_session")).clicked() {
                app.side.editor = Some(Editor::new(blank_session(""), true));
            }
            let w = ui.available_width().max(40.0);
            ui.add_sized(
                [w, 26.0],
                egui::TextEdit::singleline(&mut app.side.search).hint_text(hint),
            );
        },
    );
    ui.add_space(6.0);

    let all = app.all_sessions();
    let shown = filter_sessions(&all, &app.side.search);
    let mut groups: Vec<String> = shown
        .iter()
        .map(|s| display_group(&s.group).into_owned())
        .collect();
    groups.sort_by_key(|g| (g == "SSH-Config", g.to_lowercase()));
    groups.dedup();

    let mut open: Option<Session> = None;
    let mut edit: Option<Session> = None;
    let mut dup: Option<Uuid> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if shown.is_empty() {
                ui.add_space(20.0);
                let msg = if all.is_empty() {
                    t!("sidebar.empty")
                } else {
                    t!("common.no_matches")
                };
                ui.label(RichText::new(msg).color(GRAPHIT.mute));
            }
            for g in &groups {
                let collapsed =
                    app.settings.collapsed_groups.contains(g) && app.side.search.is_empty();
                let header = group_header(ui, g, collapsed);
                header.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, true, g.as_str())
                });
                if header.clicked() {
                    if collapsed {
                        app.settings.collapsed_groups.retain(|x| x != g);
                    } else {
                        app.settings.collapsed_groups.push(g.clone());
                    }
                }
                if collapsed {
                    continue;
                }
                for s in shown
                    .iter()
                    .filter(|s| display_group(&s.group) == g.as_str())
                {
                    let readonly = app.is_ssh_config(s.id);
                    let selected = app.side.selected == Some(s.id);
                    let r = session_row(ui, s, selected);
                    if r.clicked() {
                        app.side.selected = Some(s.id);
                    }
                    if r.double_clicked() {
                        open = Some((*s).clone());
                    }
                    r.context_menu(|ui| {
                        if ui.button(t!("common.connect")).clicked() {
                            open = Some((*s).clone());
                            ui.close();
                        }
                        if !readonly {
                            if ui.button(t!("common.edit")).clicked() {
                                edit = Some((*s).clone());
                                ui.close();
                            }
                            if ui.button(t!("common.duplicate")).clicked() {
                                dup = Some(s.id);
                                ui.close();
                            }
                            if ui
                                .button(RichText::new(t!("common.delete")).color(theme::DANGER))
                                .clicked()
                            {
                                app.side.confirm_delete = Some(s.id);
                                ui.close();
                            }
                        }
                    });
                }
                ui.add_space(4.0);
            }
        });
    if let Some(s) = app
        .side
        .selected
        .and_then(|id| all.iter().find(|s| s.id == id))
        .cloned()
    {
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) && !ui.ctx().egui_wants_keyboard_input() {
            open = Some(s);
        }
    }
    if let Some(s) = open {
        app.open_session(&s);
    }
    if let Some(s) = edit {
        app.side.editor = Some(Editor::new(s, false));
    }
    if let Some(id) = dup {
        app.store.duplicate(id);
        app.save_store();
    }
}

fn group_header(ui: &mut egui::Ui, g: &str, collapsed: bool) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::click());
    let c = Pos2::new(rect.min.x + 10.0, rect.center().y + 1.0);
    let tri = if collapsed {
        vec![
            c + Vec2::new(-2.5, -4.0),
            c + Vec2::new(3.0, 0.0),
            c + Vec2::new(-2.5, 4.0),
        ]
    } else {
        vec![
            c + Vec2::new(-4.0, -2.5),
            c + Vec2::new(4.0, -2.5),
            c + Vec2::new(0.0, 3.0),
        ]
    };
    let col = if resp.hovered() {
        GRAPHIT.ink
    } else {
        GRAPHIT.mute
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(tri, col, Stroke::NONE));
    ui.painter().text(
        Pos2::new(rect.min.x + 20.0, rect.center().y),
        Align2::LEFT_CENTER,
        g,
        FontId::new(11.5, egui::FontFamily::Name(theme::UI_FONT_BOLD.into())),
        col,
    );
    resp
}

fn session_row(ui: &mut egui::Ui, s: &Session, selected: bool) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, s.name.as_str()));
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, 8.0, GRAPHIT.accent);
    } else if resp.hovered() {
        p.rect_filled(rect, 8.0, GRAPHIT.field);
    }
    let badge = Rect::from_min_size(
        Pos2::new(rect.min.x + 8.0, rect.center().y - 11.0),
        Vec2::splat(22.0),
    );
    p.rect_filled(badge, 6.0, hex_color(&s.color));
    p.text(
        badge.center(),
        Align2::CENTER_CENTER,
        initials(&s.name),
        FontId::new(10.0, egui::FontFamily::Name(theme::UI_FONT_BOLD.into())),
        Color32::WHITE,
    );
    let (ink, mute) = if selected {
        (ON_ACCENT, ON_ACCENT.gamma_multiply(0.75))
    } else {
        (GRAPHIT.ink, GRAPHIT.mute)
    };
    let x = badge.max.x + 9.0;
    let clip = rect.shrink2(Vec2::new(6.0, 0.0));
    let p = p.with_clip_rect(clip);
    p.text(
        Pos2::new(x, rect.min.y + 6.0),
        Align2::LEFT_TOP,
        &s.name,
        FontId::proportional(13.0),
        ink,
    );
    let sub = if s.user.is_empty() {
        s.host.clone()
    } else {
        format!("{}@{}", s.user, s.host)
    };
    p.text(
        Pos2::new(x, rect.min.y + 22.0),
        Align2::LEFT_TOP,
        sub,
        FontId::proportional(11.0),
        mute,
    );
    resp
}

pub(crate) fn modal_frame() -> Frame {
    Frame::new()
        .fill(GRAPHIT.bg)
        .corner_radius(CornerRadius::same(12))
        .stroke(Stroke::new(1.0, GRAPHIT.edge))
        .inner_margin(Margin::same(18))
}

/// Editor and delete-confirmation modals.
pub fn dialogs(app: &mut GraphitApp, ctx: &egui::Context) {
    if let Some(id) = app.side.confirm_delete {
        let name = app
            .store
            .get(id)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let mut close = false;
        egui::Modal::new(egui::Id::unique("confirm_delete"))
            .frame(modal_frame())
            .show(ctx, |ui| {
                ui.label(RichText::new(t!("sidebar.delete_confirm", name = name)).size(16.0));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(t!("common.delete")).color(Color32::WHITE),
                            )
                            .fill(theme::DANGER),
                        )
                        .clicked()
                    {
                        app.store.remove(id);
                        app.save_store();
                        close = true;
                    }
                    if ui.button(t!("common.cancel")).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        close = true;
                    }
                });
            });
        if close {
            app.side.confirm_delete = None;
        }
    }

    let Some(mut ed) = app.side.editor.take() else {
        return;
    };
    let mut keep = true;
    let sessions = app.store.sessions.clone();
    let groups = app.store.groups();
    egui::Modal::new(egui::Id::unique("session_editor"))
        .frame(modal_frame())
        .show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(
                RichText::new(if ed.is_new {
                    t!("editor.title_new")
                } else {
                    t!("editor.title_edit")
                })
                .size(18.0),
            );
            ui.add_space(10.0);
            egui::Grid::new("editor_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(t!("editor.name"));
                    ui.add(egui::TextEdit::singleline(&mut ed.session.name).desired_width(280.0));
                    ui.end_row();
                    ui.label(t!("editor.group"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut ed.session.group)
                                .desired_width(200.0)
                                .hint_text(t!("sessions.general")),
                        );
                        egui::ComboBox::from_id_salt("group_pick")
                            .selected_text("▾")
                            .width(60.0)
                            .show_ui(ui, |ui| {
                                for g in &groups {
                                    if ui.selectable_label(false, g).clicked() {
                                        ed.session.group = if *g == display_group("") {
                                            String::new()
                                        } else {
                                            g.clone()
                                        };
                                    }
                                }
                            });
                    });
                    ui.end_row();
                    ui.label(t!("editor.host"));
                    ui.add(
                        egui::TextEdit::singleline(&mut ed.session.host)
                            .desired_width(280.0)
                            .hint_text("server.example.com"),
                    );
                    ui.end_row();
                    ui.label(t!("editor.port"));
                    ui.add(egui::TextEdit::singleline(&mut ed.port).desired_width(80.0));
                    ui.end_row();
                    ui.label(t!("editor.user"));
                    ui.add(
                        egui::TextEdit::singleline(&mut ed.session.user)
                            .desired_width(280.0)
                            .hint_text(crate::ssh::target::local_user()),
                    );
                    ui.end_row();
                    ui.label(t!("editor.key"));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut ed.key)
                                .desired_width(200.0)
                                .hint_text(t!("editor.key_auto")),
                        );
                        if ui.button(t!("editor.choose")).clicked() {
                            let start =
                                directories::BaseDirs::new().map(|d| d.home_dir().join(".ssh"));
                            let mut dlg = rfd::FileDialog::new();
                            if let Some(s) = start {
                                dlg = dlg.set_directory(s);
                            }
                            if let Some(p) = dlg.pick_file() {
                                ed.key = p.display().to_string();
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(t!("editor.color"));
                    ui.horizontal(|ui| {
                        for c in SESSION_COLORS {
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            ui.painter().rect_filled(r, 6.0, hex_color(c));
                            if ed.session.color == c {
                                ui.painter().rect_stroke(
                                    r.expand(2.0),
                                    7.0,
                                    Stroke::new(2.0, GRAPHIT.ink),
                                    egui::StrokeKind::Outside,
                                );
                            }
                            if resp.clicked() {
                                ed.session.color = c.to_owned();
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(t!("editor.via"));
                    ui.vertical(|ui| {
                        let mut remove = None;
                        let mut swap = None;
                        let n = ed.session.via.len();
                        for (i, j) in ed.session.via.iter().enumerate() {
                            ui.horizontal(|ui| {
                                let text = match j {
                                    JumpRef::Session(id) => sessions
                                        .iter()
                                        .find(|s| s.id == *id)
                                        .map(|s| {
                                            t!("editor.jump_session", name = s.name).into_owned()
                                        })
                                        .unwrap_or_else(|| t!("editor.jump_deleted").into_owned()),
                                    JumpRef::Address(a) => a.clone(),
                                };
                                ui.label(format!("{}. {text}", i + 1));
                                if i > 0 && ui.small_button("↑").clicked() {
                                    swap = Some((i, i - 1));
                                }
                                if i + 1 < n && ui.small_button("↓").clicked() {
                                    swap = Some((i, i + 1));
                                }
                                if ui.small_button("×").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some((a, b)) = swap {
                            ed.session.via.swap(a, b);
                        }
                        if let Some(i) = remove {
                            ed.session.via.remove(i);
                        }
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut ed.new_jump)
                                    .desired_width(150.0)
                                    .hint_text("user@bastion:22"),
                            );
                            if ui.button(t!("editor.add_address")).clicked()
                                && !ed.new_jump.trim().is_empty()
                            {
                                match parse_address(&ed.new_jump, "x") {
                                    Ok(_) => {
                                        ed.session
                                            .via
                                            .push(JumpRef::Address(ed.new_jump.trim().to_owned()));
                                        ed.new_jump.clear();
                                    }
                                    Err(e) => ed.error = Some(e.to_string()),
                                }
                            }
                            egui::ComboBox::from_id_salt("jump_session")
                                .selected_text("+ Session")
                                .show_ui(ui, |ui| {
                                    for s in sessions.iter().filter(|s| s.id != ed.session.id) {
                                        if ui.selectable_label(false, &s.name).clicked() {
                                            ed.session.via.push(JumpRef::Session(s.id));
                                        }
                                    }
                                });
                        });
                    });
                    ui.end_row();
                });
            if let Some(e) = &ed.error {
                ui.add_space(6.0);
                ui.label(RichText::new(e).color(theme::DANGER));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let save = ui.add(
                    egui::Button::new(RichText::new(t!("common.save")).color(ON_ACCENT))
                        .fill(GRAPHIT.accent),
                );
                if save.clicked() {
                    match validate(&mut ed) {
                        Ok(()) => {
                            app.store.upsert(ed.session.clone());
                            app.side.selected = Some(ed.session.id);
                            keep = false;
                        }
                        Err(e) => ed.error = Some(e),
                    }
                }
                if ui.button(t!("common.cancel")).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    keep = false;
                }
            });
        });
    if keep {
        app.side.editor = Some(ed);
    } else {
        app.save_store();
    }
}

fn validate(ed: &mut Editor) -> Result<(), String> {
    let s = &mut ed.session;
    s.name = s.name.trim().to_owned();
    s.host = s.host.trim().to_owned();
    s.user = s.user.trim().to_owned();
    s.group = s.group.trim().to_owned();
    if s.host.is_empty() {
        return Err(t!("editor.err_host_missing").into());
    }
    if s.host.contains(char::is_whitespace) {
        return Err(t!("editor.err_host_space").into());
    }
    s.port = ed
        .port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .ok_or_else(|| t!("editor.err_port").into_owned())?;
    if s.name.is_empty() {
        s.name = s.host.clone();
    }
    let k = ed.key.trim();
    s.identity_file = (!k.is_empty()).then(|| k.into());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(name: &str, host: &str, user: &str, group: &str) -> Session {
        Session {
            name: name.into(),
            host: host.into(),
            user: user.into(),
            group: group.into(),
            ..blank_session("")
        }
    }

    #[test]
    fn filter_sessions_matches_fields() {
        let all = vec![
            s("web-01", "10.0.4.21", "deploy", "Produktion"),
            s("pi-nas", "192.168.1.20", "nico", "Homelab"),
        ];
        assert_eq!(filter_sessions(&all, "").len(), 2);
        assert_eq!(filter_sessions(&all, "WEB")[0].name, "web-01");
        assert_eq!(filter_sessions(&all, "192.168")[0].name, "pi-nas");
        assert_eq!(filter_sessions(&all, "homelab")[0].name, "pi-nas");
        assert_eq!(filter_sessions(&all, "deploy")[0].name, "web-01");
        assert!(filter_sessions(&all, "zzz").is_empty());
    }

    #[test]
    fn validate_fills_defaults_and_rejects_bad_port() {
        let mut ed = Editor::new(s("", " host.lan ", "", ""), true);
        ed.port = "2222".into();
        validate(&mut ed).unwrap();
        assert_eq!(ed.session.name, "host.lan");
        assert_eq!(ed.session.port, 2222);
        ed.port = "0".into();
        assert!(validate(&mut ed).is_err());
        ed.port = "22".into();
        ed.session.host = String::new();
        assert!(validate(&mut ed).is_err());
    }
}
