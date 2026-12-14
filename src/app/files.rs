//! SFTP file panel on the right: browse, transfer, rename, delete.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2,
};

use rust_i18n::t;

use super::GraphitApp;
use super::sidebar::modal_frame;
use crate::sftp::{
    CANCELLED, DirEntry, SftpCmd, SftpEvent, SftpHandle, format_size, join_remote, parent_remote,
};
use crate::tab::TabStatus;
use crate::theme::{self, GRAPHIT};

const FADE_AFTER: Duration = Duration::from_secs(4);
const ROW_H: f32 = 26.0;

/// One running or finished transfer.
#[derive(Clone, Debug)]
pub struct TransferRow {
    pub id: u64,
    pub name: String,
    pub total: u64,
    pub done: u64,
    pub upload: bool,
    pub finished: Option<(Instant, Result<(), String>)>,
}

/// Per-tab state of the panel.
#[derive(Default)]
pub struct FilesState {
    pub cwd: String,
    path_edit: String,
    pub entries: Vec<DirEntry>,
    pub ready: bool,
    pub error: Option<String>,
    renaming: Option<(Vec<u8>, String)>,
    confirm_delete: Option<DirEntry>,
    new_folder: Option<String>,
    pub transfers: Vec<TransferRow>,
}

impl FilesState {
    /// Fold one backend event into the panel state.
    pub fn apply(&mut self, ev: SftpEvent, sftp: &SftpHandle) {
        match ev {
            SftpEvent::Ready { home } => {
                self.ready = true;
                // After a reconnect stay in the directory the user was in.
                if self.cwd.is_empty() {
                    self.cwd = home;
                }
                self.path_edit = self.cwd.clone();
                sftp.send(SftpCmd::List(self.cwd.clone()));
            }
            SftpEvent::Listing { dir, entries } => {
                self.cwd = dir;
                self.path_edit = self.cwd.clone();
                self.entries = entries;
                self.error = None;
            }
            SftpEvent::Error(e) => self.error = Some(e),
            SftpEvent::TransferStarted {
                id,
                name,
                total,
                upload,
            } => self.transfers.push(TransferRow {
                id,
                name,
                total,
                done: 0,
                upload,
                finished: None,
            }),
            SftpEvent::TransferProgress { id, done } => {
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    t.done = done;
                }
            }
            SftpEvent::TransferDone { id, result } => {
                let mut relist = false;
                if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
                    relist = t.upload && result.is_ok();
                    if result.is_ok() {
                        t.done = t.total;
                    }
                    t.finished = Some((Instant::now(), result));
                }
                if relist {
                    sftp.send(SftpCmd::List(self.cwd.clone()));
                }
            }
        }
    }

    fn go(&mut self, sftp: &SftpHandle, dir: String) {
        self.renaming = None;
        self.new_folder = None;
        sftp.send(SftpCmd::List(dir));
    }

    /// Drop finished rows after they faded; errors stay until dismissed.
    fn expire(&mut self, now: Instant) {
        self.transfers.retain(|t| match &t.finished {
            Some((at, r)) if r.is_ok() || r.as_ref().is_err_and(|e| e == CANCELLED) => {
                now.duration_since(*at) < FADE_AFTER
            }
            _ => true,
        });
    }
}

/// `YYYY-MM-DD HH:MM` (UTC) for the modification-time tooltip.
pub fn format_mtime(t: SystemTime) -> String {
    let secs = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => return "—".into(),
    };
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

#[derive(Clone, Copy)]
enum Icon {
    Up,
    Refresh,
    Eye { open: bool },
    NewFolder,
}

fn icon_button(ui: &mut egui::Ui, icon: Icon, label: &str, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let resp = resp.on_hover_text(label);
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 6.0, GRAPHIT.field);
    }
    let c = rect.center();
    let col = if active { GRAPHIT.accent } else { GRAPHIT.mute };
    let st = Stroke::new(1.5, col);
    match icon {
        Icon::Up => {
            p.line_segment([c + Vec2::new(0.0, 6.0), c + Vec2::new(0.0, -6.0)], st);
            p.line_segment([c + Vec2::new(-5.0, -1.0), c + Vec2::new(0.0, -6.0)], st);
            p.line_segment([c + Vec2::new(5.0, -1.0), c + Vec2::new(0.0, -6.0)], st);
        }
        Icon::Refresh => {
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = 0.6 + i as f32 / 20.0 * 5.0;
                    c + Vec2::angled(a) * 6.0
                })
                .collect();
            let end = *pts.last().unwrap_or(&c);
            p.add(Shape::line(pts, st));
            p.line_segment([end, end + Vec2::new(0.0, -4.0)], st);
            p.line_segment([end, end + Vec2::new(4.0, 0.5)], st);
        }
        Icon::Eye { open } => {
            let top: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0;
                    let x = -7.0 + 14.0 * t;
                    c + Vec2::new(x, -4.5 * (1.0 - (2.0 * t - 1.0).powi(2)))
                })
                .collect();
            let bottom: Vec<Pos2> = top
                .iter()
                .map(|q| Pos2::new(q.x, 2.0 * c.y - q.y))
                .collect();
            p.add(Shape::line(top, st));
            p.add(Shape::line(bottom, st));
            p.circle_stroke(c, 2.0, st);
            if !open {
                p.line_segment([c + Vec2::new(-6.0, 6.0), c + Vec2::new(6.0, -6.0)], st);
            }
        }
        Icon::NewFolder => {
            folder_shape(p, c + Vec2::new(-1.0, 1.0), col, false);
            p.line_segment([c + Vec2::new(5.0, -7.0), c + Vec2::new(5.0, -1.0)], st);
            p.line_segment([c + Vec2::new(2.0, -4.0), c + Vec2::new(8.0, -4.0)], st);
        }
    }
    resp
}

fn folder_shape(p: &egui::Painter, c: Pos2, col: Color32, filled: bool) {
    let body = Rect::from_center_size(c + Vec2::new(0.0, 1.0), Vec2::new(14.0, 10.0));
    let tab = Rect::from_min_size(body.min - Vec2::new(0.0, 2.5), Vec2::new(6.0, 3.0));
    if filled {
        p.rect_filled(tab, 1.0, col);
        p.rect_filled(body, 2.0, col);
    } else {
        p.rect_stroke(body, 2.0, Stroke::new(1.3, col), egui::StrokeKind::Inside);
    }
}

fn file_shape(p: &egui::Painter, c: Pos2) {
    let r = Rect::from_center_size(c, Vec2::new(11.0, 14.0));
    p.rect_filled(r, 2.0, theme::FILE_ICON);
}

/// What a row asked for this frame.
enum RowAction {
    Open,
    Download,
    Rename,
    Delete,
    NewFolder,
}

/// The panel for the active tab.
pub fn show(app: &mut GraphitApp, ui: &mut egui::Ui) {
    let Some(tab) = app.tabs.get(app.active) else {
        mute_center(ui, &t!("sftp.no_connection"));
        return;
    };
    let sftp = tab.sftp.clone();
    let connected = tab.status == TabStatus::Connected && sftp.is_attached();
    let show_hidden = &mut app.settings.show_hidden;
    let st = app.files.entry(tab.id).or_default();
    st.expire(Instant::now());

    // Header.
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(t!("files.title"))
                .family(egui::FontFamily::Name(theme::UI_FONT_BOLD.into()))
                .color(GRAPHIT.ink),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let hidden_label = t!("files.hidden");
            if icon_button(
                ui,
                Icon::Eye { open: *show_hidden },
                &hidden_label,
                *show_hidden,
            )
            .clicked()
            {
                *show_hidden = !*show_hidden;
            }
            if !connected || !st.ready {
                return;
            }
            if icon_button(ui, Icon::NewFolder, &t!("files.new_folder"), false).clicked() {
                st.new_folder = Some(String::new());
            }
            if icon_button(ui, Icon::Refresh, &t!("files.refresh"), false).clicked() {
                let d = st.cwd.clone();
                st.go(&sftp, d);
            }
            if icon_button(ui, Icon::Up, &t!("files.parent"), false).clicked() {
                let d = parent_remote(&st.cwd);
                st.go(&sftp, d);
            }
        });
    });
    ui.add_space(6.0);

    if !connected || !st.ready {
        if !connected {
            st.ready = false;
        }
        mute_center(ui, &t!("sftp.no_connection"));
        return;
    }

    // Path field.
    let path = ui.add(
        egui::TextEdit::singleline(&mut st.path_edit)
            .font(FontId::monospace(12.0))
            .desired_width(f32::INFINITY),
    );
    path.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, t!("files.path")));
    if path.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let d = st.path_edit.trim().to_owned();
        if !d.is_empty() {
            st.go(&sftp, d);
        }
    }
    if let Some(e) = &st.error {
        ui.add_space(4.0);
        ui.label(RichText::new(e).color(theme::DANGER).size(12.0));
    }
    ui.add_space(6.0);

    // Drag & drop from the OS.
    let (hovering, dropped) = ui.input(|i| {
        (
            !i.raw.hovered_files.is_empty(),
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect::<Vec<_>>(),
        )
    });
    // A drop anywhere in the window goes to the folder shown here: it is the
    // only place a file can go. The pointer position is no guide, because
    // macOS reports none while a file is dragged in from the Finder.
    let mut dir_dropped = false;
    for local in dropped {
        if local.is_dir() {
            dir_dropped = true;
            continue;
        }
        sftp.send(SftpCmd::Upload {
            local,
            remote_dir: st.cwd.clone(),
        });
    }
    if dir_dropped {
        st.error = Some(t!("files.no_folders").into_owned());
    }

    let transfers_h = st.transfers.len() as f32 * 40.0;
    let list_h = (ui.available_height() - transfers_h - 70.0).max(60.0);
    let mut action: Option<(RowAction, DirEntry)> = None;
    egui::ScrollArea::vertical()
        .max_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if let Some(name) = st.new_folder.as_mut() {
                let r = ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text(t!("files.new_folder"))
                        .desired_width(f32::INFINITY),
                );
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    st.new_folder = None;
                } else if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let n = name.trim().to_owned();
                    st.new_folder = None;
                    if !n.is_empty() && !n.contains('/') {
                        sftp.send(SftpCmd::Mkdir(join_remote(&st.cwd, n.as_bytes())));
                        sftp.send(SftpCmd::List(st.cwd.clone()));
                    }
                }
            }
            let visible: Vec<DirEntry> = st
                .entries
                .iter()
                .filter(|e| *show_hidden || !e.name.starts_with('.'))
                .cloned()
                .collect();
            let empty_view = visible.is_empty();
            for (n, e) in visible.into_iter().enumerate() {
                if let Some((raw, text)) = st.renaming.as_mut()
                    && *raw == e.raw
                {
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                    if !r.has_focus() && !r.lost_focus() {
                        r.request_focus();
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        st.renaming = None;
                    } else if r.lost_focus() {
                        let new = text.trim().to_owned();
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        st.renaming = None;
                        if enter && !new.is_empty() && !new.contains('/') && new != e.name {
                            sftp.send(SftpCmd::Rename {
                                from: join_remote(&st.cwd, &e.raw),
                                to: join_remote(&st.cwd, new.as_bytes()),
                            });
                            sftp.send(SftpCmd::List(st.cwd.clone()));
                        }
                    }
                    continue;
                }
                if let Some(a) = entry_row(ui, &e, n % 2 == 0) {
                    action = Some((a, e));
                }
            }
            if empty_view {
                let text = if st.entries.is_empty() {
                    t!("files.empty")
                } else {
                    t!("files.only_hidden")
                };
                ui.add_space(8.0);
                ui.label(RichText::new(text).color(GRAPHIT.mute).size(12.0));
            }
        });

    if let Some((a, e)) = action {
        match a {
            RowAction::Open if e.is_dir => {
                let d = String::from_utf8_lossy(&join_remote(&st.cwd, &e.raw)).into_owned();
                st.go(&sftp, d);
            }
            RowAction::Open | RowAction::Download => download(&sftp, &st.cwd, &e),
            RowAction::Rename => st.renaming = Some((e.raw.clone(), e.name.clone())),
            RowAction::Delete => st.confirm_delete = Some(e),
            RowAction::NewFolder => st.new_folder = Some(String::new()),
        }
    }

    ui.add_space(6.0);
    drop_hint(ui, hovering);
    transfers(ui, st, &sftp);
    confirm_delete(ui.ctx(), st, &sftp);
}

fn mute_center(ui: &mut egui::Ui, text: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(text).color(GRAPHIT.mute));
    });
}

fn entry_row(ui: &mut egui::Ui, e: &DirEntry, zebra: bool) -> Option<RowAction> {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ListItem, true, e.name.as_str()));
    let resp = match e.mtime {
        Some(t) => resp.on_hover_text(t!("files.modified", time = format_mtime(t))),
        None => resp,
    };
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 6.0, GRAPHIT.field);
    } else if zebra {
        p.rect_filled(rect, 0.0, theme::ZEBRA);
    }
    let icon_c = Pos2::new(rect.min.x + 14.0, rect.center().y);
    if e.is_dir {
        folder_shape(p, icon_c, GRAPHIT.info, true);
    } else {
        file_shape(p, icon_c);
    }
    let size = if e.is_dir {
        "—".to_owned()
    } else {
        format_size(e.size)
    };
    let size_font = FontId::monospace(11.0);
    let size_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(size.clone(), size_font.clone(), GRAPHIT.mute)
            .size()
            .x
    });
    p.text(
        Pos2::new(rect.max.x - 8.0, rect.center().y),
        Align2::RIGHT_CENTER,
        &size,
        size_font,
        GRAPHIT.mute,
    );
    let name_clip = Rect::from_min_max(rect.min, Pos2::new(rect.max.x - size_w - 16.0, rect.max.y));
    p.with_clip_rect(name_clip).text(
        Pos2::new(rect.min.x + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        &e.name,
        FontId::proportional(12.5),
        GRAPHIT.ink,
    );

    let mut a = None;
    if resp.double_clicked() {
        a = Some(RowAction::Open);
    }
    resp.context_menu(|ui| {
        if e.is_dir && ui.button(t!("files.open")).clicked() {
            a = Some(RowAction::Open);
        }
        if !e.is_dir && ui.button(t!("files.download")).clicked() {
            a = Some(RowAction::Download);
        }
        if ui.button(t!("files.rename")).clicked() {
            a = Some(RowAction::Rename);
        }
        if ui.button(t!("common.delete")).clicked() {
            a = Some(RowAction::Delete);
        }
        ui.separator();
        if ui.button(t!("files.new_folder")).clicked() {
            a = Some(RowAction::NewFolder);
        }
    });
    a
}

fn download(sftp: &SftpHandle, cwd: &str, e: &DirEntry) {
    let mut dlg = rfd::FileDialog::new().set_file_name(&e.name);
    if let Some(d) =
        directories::UserDirs::new().and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
    {
        dlg = dlg.set_directory(d);
    }
    if let Some(local) = dlg.save_file() {
        sftp.send(SftpCmd::Download {
            remote: join_remote(cwd, &e.raw),
            local,
        });
    }
}

fn drop_hint(ui: &mut egui::Ui, hovering: bool) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
    let p = ui.painter();
    if hovering {
        p.rect_filled(rect, 8.0, GRAPHIT.accent.gamma_multiply(0.12));
        p.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.5, GRAPHIT.accent),
            egui::StrokeKind::Inside,
        );
    } else {
        // Dashed border.
        let r = rect.shrink(0.5);
        let corners = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        for w in corners.windows(2) {
            p.extend(Shape::dashed_line(
                &[w[0], w[1]],
                Stroke::new(1.5, theme::EDGE2),
                5.0,
                4.0,
            ));
        }
    }
    let col = if hovering {
        GRAPHIT.accent
    } else {
        GRAPHIT.mute
    };
    for (dy, line) in [(-7.5, t!("files.drop1")), (7.5, t!("files.drop2"))] {
        p.text(
            rect.center() + Vec2::new(0.0, dy),
            Align2::CENTER_CENTER,
            line,
            FontId::proportional(11.5),
            col,
        );
    }
}

fn transfers(ui: &mut egui::Ui, st: &mut FilesState, sftp: &SftpHandle) {
    let now = Instant::now();
    let mut remove = None;
    for t in &st.transfers {
        ui.add_space(6.0);
        let alpha = match &t.finished {
            Some((at, r)) if r.is_ok() => {
                let left = FADE_AFTER
                    .saturating_sub(now.duration_since(*at))
                    .as_secs_f32();
                left.clamp(0.0, 1.0)
            }
            _ => 1.0,
        };
        Frame::new()
            .fill(GRAPHIT.field.gamma_multiply(alpha))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let arrow = if t.upload { "↑" } else { "↓" };
                    ui.label(
                        RichText::new(format!("{arrow} {}", t.name))
                            .size(11.5)
                            .color(GRAPHIT.ink.gamma_multiply(alpha)),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = ui
                            .add(egui::Button::new(RichText::new("×").size(13.0)).frame(false))
                            .on_hover_text(if t.finished.is_none() {
                                t!("common.cancel")
                            } else {
                                t!("files.remove")
                            });
                        if close.clicked() {
                            if t.finished.is_none() {
                                sftp.send(SftpCmd::Cancel(t.id));
                            } else {
                                remove = Some(t.id);
                            }
                        }
                        let frac = if t.total == 0 {
                            1.0
                        } else {
                            t.done as f32 / t.total as f32
                        };
                        match &t.finished {
                            Some((_, Err(e))) => {
                                let e = if e == CANCELLED {
                                    t!("common.cancelled").into_owned()
                                } else {
                                    e.clone()
                                };
                                ui.label(RichText::new(e).size(11.0).color(theme::DANGER));
                            }
                            _ => {
                                ui.label(
                                    RichText::new(format!("{:>3.0} %", frac * 100.0))
                                        .font(FontId::monospace(11.0))
                                        .color(GRAPHIT.mute.gamma_multiply(alpha)),
                                );
                            }
                        }
                    });
                });
                let frac = if t.total == 0 {
                    1.0
                } else {
                    (t.done as f32 / t.total as f32).clamp(0.0, 1.0)
                };
                let (bar, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
                ui.painter()
                    .rect_filled(bar, 2.0, GRAPHIT.edge.gamma_multiply(alpha));
                let mut fill = bar;
                fill.set_width(bar.width() * frac);
                ui.painter()
                    .rect_filled(fill, 2.0, GRAPHIT.accent.gamma_multiply(alpha));
            });
    }
    if let Some(id) = remove {
        st.transfers.retain(|t| t.id != id);
    }
    if st
        .transfers
        .iter()
        .any(|t| t.finished.as_ref().is_some_and(|(_, r)| r.is_ok()))
    {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

fn confirm_delete(ctx: &egui::Context, st: &mut FilesState, sftp: &SftpHandle) {
    let Some(e) = st.confirm_delete.clone() else {
        return;
    };
    let mut close = false;
    egui::Modal::new(egui::Id::unique("files_delete"))
        .frame(modal_frame())
        .show(ctx, |ui| {
            let text = if e.is_dir {
                t!("files.delete_dir", name = e.name)
            } else {
                t!("files.delete_file", name = e.name)
            };
            ui.label(RichText::new(text).size(15.0).color(GRAPHIT.ink));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new(t!("common.delete")).color(Color32::WHITE))
                            .fill(theme::DANGER),
                    )
                    .clicked()
                {
                    sftp.send(SftpCmd::Delete {
                        path: join_remote(&st.cwd, &e.raw),
                        is_dir: e.is_dir,
                    });
                    sftp.send(SftpCmd::List(st.cwd.clone()));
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
        st.confirm_delete = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_mtime_known_dates() {
        let t = |s: u64| UNIX_EPOCH + Duration::from_secs(s);
        assert_eq!(format_mtime(t(0)), "1970-01-01 00:00 UTC");
        assert_eq!(format_mtime(t(951_782_400)), "2000-02-29 00:00 UTC");
        assert_eq!(format_mtime(t(1_796_990_000)), "2026-12-11 11:53 UTC");
    }
}
