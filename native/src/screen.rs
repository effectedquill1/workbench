//! Display-only Herdr redraws. No parser state or incomplete escape can cross a frame.
use std::str::Chars;

/// Keep printable text and a small set of complete screen operations. Discard
/// unsupported controls. Reject the frame if a sequence cannot be delimited.
pub fn sanitize(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut src = std::str::from_utf8(bytes).ok()?.chars();
    let mut out = String::with_capacity(bytes.len());
    while let Some(c) = src.next() {
        match c {
            '\x1b' => match src.next()? {
                '[' => {
                    let (params, code) = csi(&mut src)?;
                    if allowed(params, code) {
                        out.push_str("\x1b[");
                        out.push_str(params);
                        out.push(code);
                    }
                }
                ']' => skip_string(&mut src, true)?,
                'P' | 'X' | '^' | '_' => skip_string(&mut src, false)?,
                // Other ESC sequences consist of intermediates and a final byte.
                mut ch => {
                    for _ in 0..8 {
                        if !(' '..='/').contains(&ch) {
                            break;
                        }
                        ch = src.next()?;
                    }
                    if !('0'..='~').contains(&ch) {
                        return None;
                    }
                }
            },
            // Also consume the payload of UTF-8 encoded C1 controls.
            '\u{9b}' => {
                csi(&mut src)?;
            }
            '\u{9d}' => skip_string(&mut src, true)?,
            '\u{90}' | '\u{98}' | '\u{9e}' | '\u{9f}' => skip_string(&mut src, false)?,
            '\r' | '\n' | '\t' => out.push(c),
            _ if !c.is_control() => out.push(c),
            _ => {}
        }
    }
    Some(out.into_bytes())
}

// OSC may end in BEL. All string controls end in ST (ESC \ or U+009C).
fn skip_string(src: &mut Chars<'_>, osc: bool) -> Option<()> {
    let mut esc = false;
    for c in src.by_ref().take(16_384) {
        if (osc && c == '\x07') || c == '\u{9c}' || (esc && c == '\\') {
            return Some(());
        }
        esc = c == '\x1b';
    }
    None
}

fn csi<'a>(src: &mut Chars<'a>) -> Option<(&'a str, char)> {
    let rest = src.as_str();
    for (index, c) in src.by_ref().take(192).enumerate() {
        match c {
            // Everything before the final byte is ASCII, so index is a byte offset.
            '@'..='~' => return Some((&rest[..index], c)),
            ' '..='?' => {}
            _ => return None,
        }
    }
    None
}

fn allowed(params: &str, code: char) -> bool {
    // No other mode changes, device queries, replies or private extensions.
    let limit = match code {
        'h' | 'l' => return params == "?25",
        'J' | 'K' => return matches!(params, "" | "0" | "1" | "2"),
        'm' => 32,            // SGR, including indexed and true-color subparameters
        'H' | 'f' | 'r' => 2, // cursor position and scroll margins
        '@'..='G' | 'L' | 'M' | 'P' | 'S' | 'T' | 'X' | 'd' => 1,
        _ => return false,
    };
    params
        .split(|c| c == ';' || (code == 'm' && c == ':'))
        .enumerate()
        .all(|(i, n)| {
            i < limit
                && (n.is_empty()
                    || (n.len() <= 4
                        && n.bytes().all(|b| b.is_ascii_digit())
                        && n.parse::<u16>().is_ok_and(|v| v <= 1024)))
        })
}

/// Herdr 0.9.1 finishes a visible cursor redraw with CUP and DECTCEM.
/// Return a zero-based cell only for an explicit, in-bounds final position.
pub fn cursor(frame: &[u8], (width, height): (u16, u16)) -> Option<(u16, u16)> {
    let prefix = frame.strip_suffix(b"H\x1b[?25h")?;
    let esc = prefix.iter().rposition(|&b| b == 0x1b)?;
    let position = prefix[esc..].strip_prefix(b"\x1b[")?;
    let (row, col) = std::str::from_utf8(position).ok()?.split_once(';')?;
    let x = col.parse::<u16>().ok()?.checked_sub(1)?;
    let y = row.parse::<u16>().ok()?.checked_sub(1)?;
    (x < width && y < height).then_some((x, y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_only_a_visible_cursor_inside_the_terminal() {
        let cell = |frame| cursor(frame, (119, 40));
        assert_eq!(cell(b"text\x1b[40;119H\x1b[?25h"), Some((118, 39)));
        assert_eq!(cell(b"\x1b[1;1H\x1b[?25h"), Some((0, 0)));
        assert_eq!(cell(b"\x1b[41;1H\x1b[?25h"), None);
        assert_eq!(cell(b"\x1b[1;0H\x1b[?25h"), None);
        assert_eq!(cell(b"\x1b[1;1H\x1b[?25l"), None);
        assert_eq!(cell(b"\x1b[1;1H"), None);
        assert_eq!(cell(b"[1;1H\x1b[?25h"), None);
    }

    fn check(input: &str, expected: &str) {
        assert_eq!(
            sanitize(input.as_bytes()).as_deref(),
            Some(expected.as_bytes())
        );
    }

    #[test]
    fn redraw_keeps_cursor_colors_and_unicode_without_locking_the_display() {
        let paint =
            "\x1b[?25l\x1b[2J\x1b[1;1H\x1b[0;39;49mİş\t📋\r\n\x1b[38:2::1:2:3mş\x1b[m\x1b[?25h";
        check(
            &format!("\x1b[?2026h\x1b]8;;\x1b\\{paint}\x1b[?2026l"),
            paint,
        );
        let scroll = "\x1b[2;40r\x1b[40;1f\x1b[2S\x1b[T\x1b[5A\x1b[K\x1b[1P\x1b[2@";
        check(scroll, scroll);
    }

    #[test]
    fn strips_control_strings_including_their_contents() {
        check(
            "a\x1b]52;c;dGVzdA==\x07b\x1b]8;;https://example.invalid\x1b\\link\x1b]8;;\x1b\\c",
            "ablinkc",
        );
        for c in ['P', 'X', '^', '_'] {
            check(&format!("a\x1b{c}hidden\x07\x1b[31mtext\x1b\\b"), "ab");
        }
        check(
            "a\u{9d}52;;data\u{9c}b\u{90}payload\x1b\\c\u{9b}2Jd",
            "abcd",
        );
    }

    #[test]
    fn drops_queries_replies_modes_and_excessive_parameters() {
        check("\x1b[+1S\x1b[1;+2H\x1b[+1m", "");
        check("\0\x07\x08\x0c\x7f\u{85}\x1b(B\x1bZ\x1bcok", "ok");
        check(
            "\x1b[6n\x1b[?1;2c\x1b[12;42R\x1b[18t\x1b[?2004h\x1b[?1049h\x1b[>4;2m",
            "",
        );
        check(
            "\x1b[99999S\x1b[0;0;0H\x1b[1:4H\x1b[?25;1000h\x1b[1 q\x1b[3Jx",
            "x",
        );
        check(&format!("\x1b[{}my", "1;".repeat(32)), "y");
    }

    #[test]
    fn only_explicit_csi_final_bytes_survive_and_only_as_complete_operations() {
        for code in '@'..='~' {
            let command = format!("\x1b[1{code}");
            let keep = "@ABCDEFGHJKLMPSTXdfmr".contains(code);
            check(&command, if keep { &command } else { "" });
            check(
                &format!("\x1b[?25{code}"),
                match code {
                    'h' => "\x1b[?25h",
                    'l' => "\x1b[?25l",
                    _ => "",
                },
            );
        }
        for command in ["\x1b[?25l", "\x1b[38;2;20;40;60m", "\x1b]52;;a\x1b\\"] {
            for i in 1..command.len() {
                assert!(sanitize(&command.as_bytes()[..i]).is_none());
            }
        }
    }

    #[test]
    fn rejects_incomplete_invalid_and_overlong_frames_without_carrying_state() {
        for raw in [
            b"\xff".as_slice(),
            b"\xc2",
            b"\x1b",
            b"\x1b(",
            b"\x1b[",
            b"\x1b[4;\x1b[2J",
            b"\x1b]52;data",
            b"\x1bPtext\x07",
        ] {
            assert!(sanitize(raw).is_none());
            check("52;c;abc\x07", "52;c;abc");
        }
        assert!(sanitize(format!("\x1b[{}m", ";".repeat(192)).as_bytes()).is_none());
        assert!(sanitize(format!("\x1b]{}\x07", "a".repeat(16_384)).as_bytes()).is_none());
        assert!(sanitize(&vec![b'x'; 4 * 1024 * 1024 + 1]).is_none());
    }
}
