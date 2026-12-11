//! egui widget that renders a terminal grid and turns input into bytes.
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use egui::{Color32, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use super::input::{encode_key, encode_mouse, encode_paste, encode_text};
use super::{SharedTerm, TermSize};
use crate::theme::{self, GRAPHIT};

pub const FONT_PX: f32 = 13.0;
const PAD: f32 = 10.0;

/// Pixel size of one terminal cell for the mono font at `font_px`.
pub fn cell_size(ctx: &egui::Context, font_px: f32) -> (f32, f32) {
    let font = FontId::new(font_px, FontFamily::Name(theme::MONO_FONT.into()));
    ctx.fonts_mut(|f| {
        (
            f.glyph_width(&font, 'M').max(1.0),
            (f.row_height(&font) + 2.0).round().max(1.0),
        )
    })
}

/// Terminal size that fits into `rect`.
pub fn fit(rect: Rect, cell: (f32, f32)) -> TermSize {
    let cols = ((rect.width() - 2.0 * PAD) / cell.0).floor().max(2.0) as u16;
    let rows = ((rect.height() - 2.0 * PAD) / cell.1).floor().max(1.0) as u16;
    TermSize {
        cols,
        rows,
        cell_w: cell.0,
        cell_h: cell.1,
    }
}

pub struct TermView<'a> {
    pub term: &'a SharedTerm,
    pub focused: bool,
    pub id: egui::Id,
}

#[derive(Default)]
pub struct TermResponse {
    pub input: Vec<u8>,
    pub new_size: Option<TermSize>,
    pub copied: Option<String>,
    pub clicked: bool,
}

fn rgb(c: alacritty_terminal::vte::ansi::Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

fn indexed(i: u8) -> Color32 {
    let p = theme::ansi_palette();
    match i {
        0..=15 => p[i as usize],
        16..=231 => {
            let i = i - 16;
            let step = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Color32::from_rgb(step(i / 36), step((i / 6) % 6), step(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            Color32::from_rgb(v, v, v)
        }
    }
}

fn resolve(c: Color, fg: bool, bold: bool) -> Color32 {
    match c {
        Color::Spec(rgb_) => rgb(rgb_),
        Color::Indexed(i) => indexed(if bold && i < 8 { i + 8 } else { i }),
        Color::Named(n) => {
            let idx = n as usize;
            if idx < 16 {
                let i = if bold && idx < 8 { idx + 8 } else { idx };
                theme::ansi_palette()[i]
            } else {
                match n {
                    NamedColor::Background => GRAPHIT.term,
                    NamedColor::Cursor => GRAPHIT.prompt,
                    NamedColor::BrightForeground => Color32::WHITE,
                    NamedColor::DimForeground => GRAPHIT.mute,
                    _ if fg => Color32::from_rgb(0xd5, 0xd9, 0xe0),
                    _ => GRAPHIT.term,
                }
            }
        }
    }
}

impl TermView<'_> {
    pub fn show(self, ui: &mut egui::Ui) -> TermResponse {
        let mut out = TermResponse::default();
        let rect = ui.available_rect_before_wrap();
        let resp = ui.interact(rect, self.id, Sense::click_and_drag());
        ui.advance_cursor_after_rect(rect);
        if resp.clicked() || resp.drag_started() {
            resp.request_focus();
            out.clicked = true;
        }
        let has_focus = self.focused || resp.has_focus();
        if has_focus {
            ui.memory_mut(|m| {
                m.request_focus(self.id);
                m.set_focus_lock_filter(
                    self.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                )
            });
        }
        let cell = cell_size(ui.ctx(), FONT_PX);
        let want = fit(rect, cell);
        let Ok(mut t) = self.term.lock() else {
            return out;
        };
        if t.size() != want {
            out.new_size = Some(want);
        }
        let origin = rect.min + Vec2::splat(PAD);
        let to_point =
            |pos: Pos2, display_offset: usize, cols: usize, lines: usize| -> (Point, Side) {
                let x = ((pos.x - origin.x) / cell.0).max(0.0);
                let y = ((pos.y - origin.y) / cell.1).max(0.0);
                let col = (x as usize).min(cols.saturating_sub(1));
                let row = (y as usize).min(lines.saturating_sub(1));
                let side = if x.fract() < 0.5 {
                    Side::Left
                } else {
                    Side::Right
                };
                (
                    Point::new(Line(row as i32 - display_offset as i32), Column(col)),
                    side,
                )
            };
        let mode = t.mode();
        let mods = ui.input(|i| i.modifiers);
        let mouse_mode = mode.intersects(TermMode::MOUSE_MODE) && !mods.shift;
        let display_offset = t.term.grid().display_offset();
        let (cols, lines) = (t.term.columns(), t.term.screen_lines());

        // Mouse: selection or reporting.
        if let Some(pos) = resp.interact_pointer_pos() {
            let (point, side) = to_point(pos, display_offset, cols, lines);
            if mouse_mode {
                let cell_pos = (
                    point.column.0 as u16,
                    (point.line.0 + display_offset as i32) as u16,
                );
                if resp.drag_started() || resp.clicked() {
                    if let Some(b) = encode_mouse(0, cell_pos.0, cell_pos.1, true, mode) {
                        out.input.extend(b);
                    }
                }
                if resp.drag_stopped() || resp.clicked() {
                    if let Some(b) = encode_mouse(0, cell_pos.0, cell_pos.1, false, mode) {
                        out.input.extend(b);
                    }
                }
            } else if resp.drag_started() {
                let ty = if resp.double_clicked() {
                    SelectionType::Semantic
                } else {
                    SelectionType::Simple
                };
                t.term.selection = Some(Selection::new(ty, point, side));
            } else if resp.dragged() {
                if let Some(sel) = t.term.selection.as_mut() {
                    sel.update(point, side);
                }
            } else if resp.double_clicked() {
                let mut sel = Selection::new(SelectionType::Semantic, point, side);
                sel.update(point, side);
                t.term.selection = Some(sel);
            } else if resp.clicked() {
                t.term.selection = None;
            }
        }
        if resp.secondary_clicked() {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
            resp.request_focus();
        }

        // Wheel.
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            let lines_delta = (dy / cell.1).round() as i32;
            if lines_delta != 0 {
                if mode.contains(TermMode::ALT_SCREEN) {
                    if mouse_mode {
                        let b = if lines_delta > 0 { 64 } else { 65 };
                        for _ in 0..lines_delta.unsigned_abs().min(5) {
                            if let Some(s) = encode_mouse(b, 0, 0, true, mode) {
                                out.input.extend(s);
                            }
                        }
                    } else {
                        let key = if lines_delta > 0 {
                            egui::Key::ArrowUp
                        } else {
                            egui::Key::ArrowDown
                        };
                        for _ in 0..lines_delta.unsigned_abs().min(5) {
                            out.input.extend(
                                encode_key(key, egui::Modifiers::NONE, mode).unwrap_or_default(),
                            );
                        }
                    }
                } else {
                    t.term.scroll_display(Scroll::Delta(lines_delta));
                }
            }
        }

        // Keyboard.
        if has_focus {
            let events = ui.input(|i| i.events.clone());
            for e in events {
                match e {
                    egui::Event::Text(s) => {
                        out.input.extend(encode_text(&s));
                    }
                    egui::Event::Paste(s) => out.input.extend(encode_paste(&s, mode)),
                    egui::Event::Copy => {
                        // macOS ⌘C; on other platforms Ctrl+C must reach the shell.
                        if cfg!(target_os = "macos") {
                            out.copied = t.term.selection_to_string();
                        }
                    }
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => {
                        if !cfg!(target_os = "macos")
                            && modifiers.ctrl
                            && modifiers.shift
                            && key == egui::Key::C
                        {
                            out.copied = t.term.selection_to_string();
                            continue;
                        }
                        if !cfg!(target_os = "macos")
                            && modifiers.ctrl
                            && modifiers.shift
                            && key == egui::Key::V
                        {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                            continue;
                        }
                        if modifiers.command && cfg!(target_os = "macos") {
                            continue;
                        }
                        if let Some(b) = encode_key(key, modifiers, mode) {
                            out.input.extend(b);
                        }
                    }
                    _ => {}
                }
            }
            if !out.input.is_empty() && t.term.grid().display_offset() != 0 {
                t.term.scroll_display(Scroll::Bottom);
            }
        }

        self.paint(ui, rect, origin, cell, &t, has_focus);
        out
    }

    fn paint(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        origin: Pos2,
        cell: (f32, f32),
        t: &super::TermState,
        focused: bool,
    ) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, GRAPHIT.term);
        let term = &t.term;
        let grid = term.grid();
        let offset = grid.display_offset();
        let (cols, lines) = (term.columns(), term.screen_lines());
        let font = FontId::new(FONT_PX, FontFamily::Name(theme::MONO_FONT.into()));
        let content = term.renderable_content();
        let selection = content.selection;
        let cursor = content.cursor;
        let show_cursor = term.mode().contains(TermMode::SHOW_CURSOR) && offset == 0;
        let blink_on = !focused || ui.ctx().input(|i| (i.time * 1000.0) as u64 % 1100 < 700);
        if focused {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(350));
        }
        for row in 0..lines {
            let line = Line(row as i32 - offset as i32);
            let y = origin.y + row as f32 * cell.1;
            let r = &grid[line];
            let mut col = 0;
            while col < cols {
                let c = &r[Column(col)];
                let point = Point::new(line, Column(col));
                let bold = c.flags.contains(Flags::BOLD);
                let mut fg = resolve(c.fg, true, bold);
                let mut bg = resolve(c.bg, false, false);
                if c.flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if c.flags.contains(Flags::DIM) {
                    fg = fg.gamma_multiply(0.66);
                }
                let selected = selection.is_some_and(|s| s.contains(point));
                let is_cursor = show_cursor && cursor.point == point;
                let width = if c.flags.contains(Flags::WIDE_CHAR) {
                    2.0
                } else {
                    1.0
                };
                let x = origin.x + col as f32 * cell.0;
                let cell_rect =
                    Rect::from_min_size(Pos2::new(x, y), Vec2::new(cell.0 * width, cell.1));
                if selected {
                    painter.rect_filled(cell_rect, 0.0, GRAPHIT.accent.gamma_multiply(0.35));
                } else if bg != GRAPHIT.term {
                    painter.rect_filled(cell_rect, 0.0, bg);
                }
                if is_cursor {
                    if focused && blink_on {
                        painter.rect_filled(cell_rect, 2.0, GRAPHIT.prompt);
                        fg = GRAPHIT.term;
                    } else if !focused {
                        painter.rect_stroke(
                            cell_rect.shrink(0.5),
                            2.0,
                            Stroke::new(1.0, GRAPHIT.prompt),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                if c.c != ' '
                    && c.c != '\t'
                    && !c.flags.intersects(Flags::HIDDEN | Flags::WIDE_CHAR_SPACER)
                {
                    let mut s = String::new();
                    s.push(c.c);
                    if let Some(z) = c.zerowidth() {
                        s.extend(z);
                    }
                    painter.text(
                        Pos2::new(x, y + 1.0),
                        egui::Align2::LEFT_TOP,
                        s,
                        font.clone(),
                        fg,
                    );
                }
                if c.flags.intersects(Flags::ALL_UNDERLINES) {
                    let uy = y + cell.1 - 2.0;
                    painter.line_segment(
                        [Pos2::new(x, uy), Pos2::new(x + cell.0 * width, uy)],
                        Stroke::new(1.0, fg),
                    );
                }
                if c.flags.contains(Flags::STRIKEOUT) {
                    let sy = y + cell.1 / 2.0;
                    painter.line_segment(
                        [Pos2::new(x, sy), Pos2::new(x + cell.0 * width, sy)],
                        Stroke::new(1.0, fg),
                    );
                }
                col += width as usize;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_size_positive() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let (w, h) = cell_size(&ctx, FONT_PX);
        assert!(w > 4.0 && w < 14.0, "w={w}");
        assert!(h > 10.0 && h < 24.0, "h={h}");
    }

    #[test]
    fn fit_computes_cells() {
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(820.0, 404.0));
        let s = fit(r, (8.0, 16.0));
        assert_eq!((s.cols, s.rows), (100, 24));
    }

    #[test]
    fn color_cube() {
        assert_eq!(indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(indexed(231), Color32::from_rgb(255, 255, 255));
        assert_eq!(indexed(232), Color32::from_rgb(8, 8, 8));
    }
}
