//! Terminal state on top of `alacritty_terminal`.
pub mod input;
pub mod widget;

use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;

/// Terminal size in cells plus the pixel size of one cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TermSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_w: f32,
    pub cell_h: f32,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn columns(&self) -> usize {
        self.cols as usize
    }
}

/// Events the terminal emits while parsing output.
#[derive(Debug)]
pub enum TermEvent {
    /// Bytes to send back to the remote (answers to queries like DSR).
    PtyWrite(Vec<u8>),
    Title(String),
    Bell,
    ClipboardStore(String),
}

/// Forwards alacritty events into a channel.
#[derive(Clone)]
pub struct EventProxy(pub std::sync::mpsc::Sender<TermEvent>);

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        let e = match event {
            Event::PtyWrite(s) => TermEvent::PtyWrite(s.into_bytes()),
            Event::Title(t) => TermEvent::Title(t),
            Event::Bell => TermEvent::Bell,
            Event::ClipboardStore(_, s) => TermEvent::ClipboardStore(s),
            _ => return,
        };
        let _ = self.0.send(e);
    }
}

/// Terminal grid plus escape-sequence parser.
pub struct TermState {
    pub term: Term<EventProxy>,
    parser: Processor,
    size: TermSize,
}

pub type SharedTerm = Arc<Mutex<TermState>>;

impl TermState {
    pub fn new(size: TermSize, scrollback: usize, events: EventProxy) -> Self {
        let config = Config {
            scrolling_history: scrollback,
            ..Default::default()
        };
        Self {
            term: Term::new(config, &size, events),
            parser: Processor::new(),
            size,
        }
    }

    /// Parse remote output.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
    }

    pub fn resize(&mut self, size: TermSize) {
        self.size = size;
        self.term.resize(size);
    }

    pub fn size(&self) -> TermSize {
        self.size
    }

    /// Visible screen as text, trailing spaces trimmed.
    pub fn text_lines(&self) -> Vec<String> {
        let grid = self.term.grid();
        (0..grid.screen_lines())
            .map(|i| {
                let row = &grid[Line(i as i32)];
                let mut s: String = (0..grid.columns())
                    .map(|c| &row[Column(c)])
                    .filter(|cell| !cell.flags.contains(Flags::WIDE_CHAR_SPACER))
                    .map(|cell| cell.c)
                    .collect();
                s.truncate(s.trim_end().len());
                s
            })
            .collect()
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::term::cell::Flags;
    use alacritty_terminal::vte::ansi::{Color, NamedColor};

    fn term(
        cols: u16,
        rows: u16,
        scrollback: usize,
    ) -> (TermState, std::sync::mpsc::Receiver<TermEvent>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (
            TermState::new(
                TermSize {
                    cols,
                    rows,
                    cell_w: 8.0,
                    cell_h: 16.0,
                },
                scrollback,
                EventProxy(tx),
            ),
            rx,
        )
    }

    #[test]
    fn plain_text_and_newline() {
        let (mut t, _) = term(80, 24, 100);
        t.feed(b"hello\r\nworld");
        let l = t.text_lines();
        assert_eq!(l[0], "hello");
        assert_eq!(l[1], "world");
        assert_eq!(l.len(), 24);
    }

    #[test]
    fn colors_and_cursor_moves() {
        let (mut t, _) = term(80, 24, 100);
        t.feed(b"\x1b[31mred\x1b[0m\x1b[2;5HX");
        assert_eq!(t.term.grid()[Line(1)][Column(4)].c, 'X');
        assert_eq!(
            t.term.grid()[Line(0)][Column(0)].fg,
            Color::Named(NamedColor::Red)
        );
    }

    #[test]
    fn alt_screen_restores() {
        let (mut t, _) = term(80, 24, 100);
        t.feed(b"base\x1b[?1049halt\x1b[?1049l");
        assert_eq!(t.text_lines()[0], "base");
    }

    #[test]
    fn wide_chars() {
        let (mut t, _) = term(80, 24, 100);
        t.feed("日本".as_bytes());
        assert_eq!(t.text_lines()[0], "日本");
        assert!(
            t.term.grid()[Line(0)][Column(1)]
                .flags
                .contains(Flags::WIDE_CHAR_SPACER)
        );
    }

    #[test]
    fn resize_reflows() {
        let (mut t, _) = term(10, 5, 100);
        t.feed(b"abcdefghijklmno");
        t.resize(TermSize {
            cols: 20,
            rows: 5,
            cell_w: 8.0,
            cell_h: 16.0,
        });
        assert_eq!(t.text_lines()[0], "abcdefghijklmno");
    }

    #[test]
    fn dsr_reply_goes_to_pty() {
        let (mut t, rx) = term(80, 24, 100);
        t.feed(b"\x1b[6n");
        let ev = rx.try_iter().find_map(|e| match e {
            TermEvent::PtyWrite(b) => Some(b),
            _ => None,
        });
        assert_eq!(ev.as_deref(), Some(&b"\x1b[1;1R"[..]));
    }

    #[test]
    fn scrollback_capped() {
        let (mut t, _) = term(80, 24, 100);
        for i in 0..500 {
            t.feed(format!("line {i}\r\n").as_bytes());
        }
        assert_eq!(t.term.grid().history_size(), 100);
    }

    #[test]
    fn title_event() {
        let (mut t, rx) = term(80, 24, 100);
        t.feed(b"\x1b]0;mein titel\x07");
        assert!(
            rx.try_iter()
                .any(|e| matches!(e, TermEvent::Title(s) if s == "mein titel"))
        );
    }
}
