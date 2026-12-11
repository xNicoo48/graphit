//! Encoding of keyboard, paste and mouse input into terminal byte sequences.
pub use alacritty_terminal::term::TermMode;
use egui::{Key, Modifiers};

/// xterm modifier parameter (1 + shift + 2*alt + 4*ctrl), `None` without modifiers.
fn mod_param(m: Modifiers) -> Option<u8> {
    let v = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    (v > 1).then_some(v)
}

/// Encode a key press that has no text of its own (or a Ctrl/Alt combo).
pub fn encode_key(key: Key, mods: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let app = mode.contains(TermMode::APP_CURSOR);
    let csi_letter = |c: char| -> Vec<u8> {
        match mod_param(mods) {
            Some(m) => format!("\x1b[1;{m}{c}").into_bytes(),
            None if app => format!("\x1bO{c}").into_bytes(),
            None => format!("\x1b[{c}").into_bytes(),
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        match mod_param(mods) {
            Some(m) => format!("\x1b[{n};{m}~").into_bytes(),
            None => format!("\x1b[{n}~").into_bytes(),
        }
    };
    let ss3 = |c: char| -> Vec<u8> {
        match mod_param(mods) {
            Some(m) => format!("\x1b[1;{m}{c}").into_bytes(),
            None => format!("\x1bO{c}").into_bytes(),
        }
    };
    let bytes = match key {
        Key::Enter => b"\r".to_vec(),
        Key::Backspace if mods.ctrl => vec![0x08],
        Key::Backspace => b"\x7f".to_vec(),
        Key::Tab if mods.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => b"\x1b".to_vec(),
        Key::ArrowUp => csi_letter('A'),
        Key::ArrowDown => csi_letter('B'),
        Key::ArrowRight => csi_letter('C'),
        Key::ArrowLeft => csi_letter('D'),
        Key::Home => csi_letter('H'),
        Key::End => csi_letter('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => ss3('P'),
        Key::F2 => ss3('Q'),
        Key::F3 => ss3('R'),
        Key::F4 => ss3('S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ => {
            let name = key.symbol_or_name();
            let mut chars = name.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            if mods.ctrl && !mods.alt {
                return ctrl_byte(c).map(|b| vec![b]);
            }
            if mods.alt && !mods.ctrl {
                let c = if mods.shift {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
                let mut v = vec![0x1b];
                v.extend(c.to_string().as_bytes());
                return Some(v);
            }
            return None;
        }
    };
    Some(bytes)
}

fn ctrl_byte(c: char) -> Option<u8> {
    let c = c.to_ascii_lowercase();
    match c {
        'a'..='z' => Some(c as u8 - b'a' + 1),
        '@' | ' ' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '6' => Some(0x1e),
        '/' | '-' | '7' => Some(0x1f),
        '8' => Some(0x7f),
        _ => None,
    }
}

/// Typed text.
pub fn encode_text(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

/// Pasted text: newlines become CR; bracketed when the remote asked for it.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    let clean = text
        .replace("\x1b[201~", "")
        .replace("\r\n", "\r")
        .replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.into_bytes()
    }
}

/// Mouse button event (0=left, 1=middle, 2=right, 64/65=wheel) at a 0-based cell.
pub fn encode_mouse(
    button: u8,
    col: u16,
    row: u16,
    pressed: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{button};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // Legacy X10 encoding (limited to 223 columns/rows).
    let b = if pressed { button } else { 3 };
    let enc = |v: u16| (v.min(222) as u8) + 33;
    Some(vec![0x1b, b'[', b'M', 32 + b, enc(col), enc(row)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers};

    const N: TermMode = TermMode::empty();

    fn k(key: Key) -> Option<Vec<u8>> {
        encode_key(key, Modifiers::NONE, N)
    }

    #[test]
    fn special_keys() {
        assert_eq!(k(Key::Enter).unwrap(), b"\r");
        assert_eq!(k(Key::Backspace).unwrap(), b"\x7f");
        assert_eq!(k(Key::Tab).unwrap(), b"\t");
        assert_eq!(k(Key::Escape).unwrap(), b"\x1b");
        assert_eq!(k(Key::ArrowUp).unwrap(), b"\x1b[A");
        assert_eq!(
            encode_key(Key::ArrowUp, Modifiers::NONE, TermMode::APP_CURSOR).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(k(Key::Home).unwrap(), b"\x1b[H");
        assert_eq!(k(Key::End).unwrap(), b"\x1b[F");
        assert_eq!(k(Key::PageUp).unwrap(), b"\x1b[5~");
        assert_eq!(k(Key::PageDown).unwrap(), b"\x1b[6~");
        assert_eq!(k(Key::Delete).unwrap(), b"\x1b[3~");
        assert_eq!(k(Key::F1).unwrap(), b"\x1bOP");
        assert_eq!(k(Key::F5).unwrap(), b"\x1b[15~");
        assert_eq!(k(Key::F12).unwrap(), b"\x1b[24~");
        assert_eq!(
            encode_key(Key::Tab, Modifiers::SHIFT, N).unwrap(),
            b"\x1b[Z"
        );
        assert_eq!(
            encode_key(Key::ArrowRight, Modifiers::CTRL, N).unwrap(),
            b"\x1b[1;5C"
        );
    }

    #[test]
    fn ctrl_and_alt_combos() {
        assert_eq!(encode_key(Key::C, Modifiers::CTRL, N).unwrap(), [0x03]);
        assert_eq!(encode_key(Key::D, Modifiers::CTRL, N).unwrap(), [0x04]);
        assert_eq!(encode_key(Key::B, Modifiers::ALT, N).unwrap(), b"\x1bb");
        assert_eq!(k(Key::A), None, "plain letters come as text events");
    }

    #[test]
    fn text_and_paste() {
        assert_eq!(encode_text("äb"), "äb".as_bytes());
        assert_eq!(encode_paste("a\nb", N), b"a\rb");
        assert_eq!(
            encode_paste("a\x1b[201~b", TermMode::BRACKETED_PASTE),
            b"\x1b[200~ab\x1b[201~"
        );
    }

    #[test]
    fn sgr_mouse() {
        let m = TermMode::SGR_MOUSE | TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(encode_mouse(0, 3, 4, true, m).unwrap(), b"\x1b[<0;4;5M");
        assert_eq!(encode_mouse(0, 3, 4, false, m).unwrap(), b"\x1b[<0;4;5m");
        assert_eq!(encode_mouse(0, 3, 4, true, N), None);
    }
}
