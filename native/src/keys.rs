//! Text and keys a terminal accepts from Workbench. Only fixed, known byte
//! sequences leave this module.
use gtk::gdk::{Key, ModifierType as Mods};

/// The most bytes one paste or input method commit may send.
pub const MAX_TEXT: usize = 1024;

/// One line of plain text: not empty, at most `MAX_TEXT` bytes, and free of
/// control characters and line or paragraph separators, so it can never press Enter
/// or start an escape sequence.
pub fn single_line(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_TEXT
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

/// The bytes for a special key, or `None` when the key is ordinary text or unknown.
/// Ctrl with a letter sends its control code; other Ctrl chords send nothing.
pub fn control_key(key: Key, mods: Mods) -> Option<Vec<u8>> {
    if mods.contains(Mods::CONTROL_MASK) {
        let c = key.to_lower().to_unicode()?;
        return c.is_ascii_lowercase().then(|| vec![c as u8 - b'a' + 1]);
    }
    let seq: &[u8] = match key {
        Key::Return | Key::KP_Enter => b"\r",
        Key::BackSpace => b"\x7f",
        // Shift + Tab arrives as ISO_Left_Tab on most layouts.
        Key::ISO_Left_Tab => b"\x1b[Z",
        Key::Tab if mods.contains(Mods::SHIFT_MASK) => b"\x1b[Z",
        Key::Tab => b"\t",
        Key::Escape => b"\x1b",
        Key::Up => b"\x1b[A",
        Key::Down => b"\x1b[B",
        Key::Right => b"\x1b[C",
        Key::Left => b"\x1b[D",
        Key::Home => b"\x1b[H",
        Key::End => b"\x1b[F",
        Key::Page_Up => b"\x1b[5~",
        Key::Page_Down => b"\x1b[6~",
        Key::Delete => b"\x1b[3~",
        _ => return None,
    };
    Some(seq.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_never_includes_an_enter_or_a_terminal_control() {
        assert!(single_line("echo 'ğüşiİçÖ'"));
        assert!(single_line(&"a".repeat(MAX_TEXT)));
        assert!(single_line(&"ş".repeat(MAX_TEXT / 2)));
        for text in [
            "",
            "test\n",
            "a\rb",
            "a\tb",
            "\x1b[3~",
            "\x7f",
            "\u{85}",
            "\u{2028}",
            "\u{2029}",
            &"a".repeat(1025),
            &"ş".repeat(MAX_TEXT),
        ] {
            assert!(!single_line(text), "{text:?}");
        }
    }

    #[test]
    fn special_keys_send_fixed_sequences() {
        let (none, shift, ctrl) = (Mods::empty(), Mods::SHIFT_MASK, Mods::CONTROL_MASK);
        for (key, mods, bytes) in [
            (Key::Return, none, &b"\r"[..]),
            (Key::KP_Enter, none, b"\r"),
            (Key::BackSpace, none, b"\x7f"),
            (Key::Tab, none, b"\t"),
            (Key::ISO_Left_Tab, shift, b"\x1b[Z"),
            (Key::Tab, shift, b"\x1b[Z"),
            (Key::Escape, none, b"\x1b"),
            (Key::Up, none, b"\x1b[A"),
            (Key::Down, none, b"\x1b[B"),
            (Key::Right, none, b"\x1b[C"),
            (Key::Left, none, b"\x1b[D"),
            (Key::Home, none, b"\x1b[H"),
            (Key::End, none, b"\x1b[F"),
            (Key::Page_Up, none, b"\x1b[5~"),
            (Key::Page_Down, shift, b"\x1b[6~"),
            (Key::Delete, none, b"\x1b[3~"),
            (Key::c, ctrl, b"\x03"),
            (Key::C, ctrl | shift, b"\x03"),
            (Key::a, ctrl, b"\x01"),
            (Key::z, ctrl, b"\x1a"),
        ] {
            assert_eq!(control_key(key, mods).as_deref(), Some(bytes), "{key:?}");
        }
    }

    #[test]
    fn text_and_unknown_keys_send_nothing() {
        for (key, mods) in [
            (Key::a, Mods::empty()),
            (Key::A, Mods::SHIFT_MASK),
            (Key::space, Mods::empty()),
            (Key::Insert, Mods::empty()),
            (Key::F1, Mods::empty()),
            (Key::KP_Page_Up, Mods::empty()),
            (Key::_1, Mods::CONTROL_MASK),
            (Key::Page_Up, Mods::CONTROL_MASK),
            (Key::Tab, Mods::CONTROL_MASK),
            (Key::ISO_Left_Tab, Mods::CONTROL_MASK | Mods::SHIFT_MASK),
        ] {
            assert_eq!(control_key(key, mods), None, "{key:?}");
        }
    }
}
