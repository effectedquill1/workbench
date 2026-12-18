use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

const MAX_ID_LEN: usize = 128;
const MAX_NOTE_PATH_BYTES: usize = 4096;

/// Usage and option reference for the Workbench read-only observer CLI.
pub const HELP: &str = "\
Workbench — terminal and note workspace

Usage:
  workbench-preview
  workbench-preview --observe [--session NAME] [--pane ID] [--note PATH]
  workbench-preview --shell-lab
  workbench-preview --help | -h

Modes:
  (no arguments)      Start the offline sample preview.
  --observe           Start live read-only observation (sends no keys or resize).
  --shell-lab         Start a disposable local Bash in Bubblewrap (use alone).
  -h, --help          Show this help text (must be used alone).

Observe options (require --observe):
  --session NAME      Session name (default: \"default\"; ASCII alphanumeric,
                      '_', '.', '-', max 128 chars, no leading '-' or '.', no '..').
  --pane ID           Pane ID to observe (for example, w2:pA).
  --note PATH         Markdown note file path to watch.
";

/// Configuration for live read-only observation mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub session: String,
    pub pane: Option<String>,
    pub note: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            session: String::from("default"),
            pane: None,
            note: None,
        }
    }
}

/// Startup mode selected by command-line arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Sample,
    Observe(Options),
    ShellLab,
    Help,
}

/// Validates a conservative session name.
///
/// Accepts 1..=128 ASCII alphanumeric characters plus `_`, `.`, and `-`,
/// rejecting leading `-` or `.` and any `..` path traversal sequence.
pub fn valid_session(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_ID_LEN {
        return false;
    }
    if matches!(bytes[0], b'-' | b'.') {
        return false;
    }
    if name.contains("..") {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn valid_pane(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_ID_LEN {
        return false;
    }
    if matches!(bytes[0], b'-' | b'.' | b':') || bytes[bytes.len() - 1] == b':' {
        return false;
    }
    if id.contains("..") || id.contains("::") {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'.' | b'-'))
}

fn valid_note_path(path: &OsStr) -> bool {
    let bytes = path.as_encoded_bytes();
    if bytes.is_empty() || bytes.len() > MAX_NOTE_PATH_BYTES {
        return false;
    }
    // Reject leading '-' to avoid flag confusion; callers can pass "./-name.md".
    if bytes[0] == b'-' {
        return false;
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return false;
    }
    if bytes.iter().any(|&b| b < 0x20 || b == 0x7f) {
        return false;
    }
    if let Some(text) = path.to_str()
        && text.chars().any(char::is_control)
    {
        return false;
    }
    if bytes.ends_with(b"/") || bytes.ends_with(b"/.") || bytes.ends_with(b"/..") {
        return false;
    }
    Path::new(path).file_name().is_some()
}

fn parse_session_value(val: &OsStr) -> Result<String, &'static str> {
    if val.is_empty() {
        return Err("empty --session value");
    }
    let text = val.to_str().ok_or("invalid --session value")?;
    if !valid_session(text) {
        return Err("invalid --session value");
    }
    Ok(text.to_owned())
}

fn parse_pane_value(val: &OsStr) -> Result<String, &'static str> {
    if val.is_empty() {
        return Err("empty --pane value");
    }
    let text = val.to_str().ok_or("invalid --pane value")?;
    if !valid_pane(text) {
        return Err("invalid --pane value");
    }
    Ok(text.to_owned())
}

fn parse_note_value(val: OsString) -> Result<PathBuf, &'static str> {
    if val.is_empty() {
        return Err("empty --note path");
    }
    if !valid_note_path(&val) {
        return Err("invalid --note path");
    }
    Ok(PathBuf::from(val))
}

/// Parses command-line arguments (excluding the program name).
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Start, &'static str> {
    let mut iter = args.into_iter();
    let Some(first) = iter.next() else {
        return Ok(Start::Sample);
    };

    if first == "--shell-lab" {
        return if iter.next().is_none() {
            Ok(Start::ShellLab)
        } else {
            Err("--shell-lab must be used alone")
        };
    }

    if first == "--help" || first == "-h" {
        return if iter.next().is_none() {
            Ok(Start::Help)
        } else {
            Err("--help and -h must be used alone")
        };
    }

    let mut observe = false;
    let mut session: Option<String> = None;
    let mut pane: Option<String> = None;
    let mut note: Option<PathBuf> = None;

    let mut iter = std::iter::once(first).chain(iter);
    while let Some(arg) = iter.next() {
        if arg.is_empty() {
            return Err("empty argument");
        }

        if arg == "--observe" {
            if observe {
                return Err("duplicate --observe option");
            }
            observe = true;
            continue;
        }

        if arg == "--help" || arg == "-h" {
            return Err("--help and -h must be used alone");
        }

        // Accept both --flag value and --flag=value. Only the flag name has
        // to be UTF-8, so a Linux note path keeps its original bytes.
        use std::os::unix::ffi::OsStrExt;
        let mut fields = arg.as_bytes().splitn(2, |&b| b == b'=');
        let key = fields.next().unwrap();
        let mut value = || {
            fields
                .next()
                .map(|bytes| OsStr::from_bytes(bytes).to_owned())
                .or_else(|| iter.next())
                .ok_or("missing option value")
        };
        match key {
            b"--session" if session.is_none() => session = Some(parse_session_value(&value()?)?),
            b"--pane" if pane.is_none() => pane = Some(parse_pane_value(&value()?)?),
            b"--note" if note.is_none() => note = Some(parse_note_value(value()?)?),
            b"--session" | b"--pane" | b"--note" => return Err("duplicate option"),
            _ => return Err("unknown argument"),
        }
    }

    if !observe {
        return Err("live options require --observe");
    }

    let mut options = Options::default();
    if let Some(name) = session {
        options.session = name;
    }
    options.pane = pane;
    options.note = note;
    Ok(Start::Observe(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os_args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn lab_is_explicit_and_cannot_target_a_session() {
        assert_eq!(parse(os_args(&["--shell-lab"])), Ok(Start::ShellLab));
        for args in [
            &["--shell-lab", "--session", "demo"][..],
            &["--observe", "--shell-lab"][..],
            &["--shell-lab", "--pane", "w2:pA"][..],
            &["--shell-lab", "--note", "Example.md"][..],
            &["--shell-lab", "--shell-lab"][..],
        ] {
            assert!(parse(os_args(args)).is_err());
        }
    }

    #[test]
    fn defaults_and_no_args() {
        assert_eq!(
            Options::default(),
            Options {
                session: String::from("default"),
                pane: None,
                note: None,
            }
        );
        assert_eq!(parse(Vec::<OsString>::new()), Ok(Start::Sample));
    }

    #[test]
    fn help_alone_and_help_text() {
        assert_eq!(parse(os_args(&["--help"])), Ok(Start::Help));
        assert_eq!(parse(os_args(&["-h"])), Ok(Start::Help));
        assert!(HELP.contains("--observe"));
        assert!(HELP.contains("--session"));
        assert!(HELP.contains("--pane"));
        assert!(HELP.contains("--note"));
        assert!(HELP.contains("--help"));
        assert!(HELP.contains("-h"));
        assert!(HELP.contains("w2:pA"));
    }

    #[test]
    fn help_with_other_args_is_rejected() {
        for case in [
            &["--help", "--help"][..],
            &["-h", "-h"][..],
            &["-h", "--help"][..],
            &["--help", "--observe"][..],
            &["--observe", "--help"][..],
            &["--observe", "-h"][..],
            &["--session", "work", "--help"][..],
            &["--help", "extra"][..],
            &["--help=1"][..],
            &["-h=1"][..],
        ] {
            assert!(parse(os_args(case)).is_err(), "expected err for {case:?}");
        }
    }

    #[test]
    fn observe_defaults_and_any_order() {
        assert_eq!(
            parse(os_args(&["--observe"])),
            Ok(Start::Observe(Options::default()))
        );

        let expected = Start::Observe(Options {
            session: String::from("work_1.2-beta"),
            pane: Some(String::from("w2:pA")),
            note: Some(PathBuf::from("vault/Campus Portal/1842.md")),
        });

        assert_eq!(
            parse(os_args(&[
                "--observe",
                "--session",
                "work_1.2-beta",
                "--pane",
                "w2:pA",
                "--note",
                "vault/Campus Portal/1842.md",
            ])),
            Ok(expected.clone())
        );

        assert_eq!(
            parse(os_args(&[
                "--note",
                "vault/Campus Portal/1842.md",
                "--pane",
                "w2:pA",
                "--observe",
                "--session",
                "work_1.2-beta",
            ])),
            Ok(expected.clone())
        );

        assert_eq!(
            parse(os_args(&[
                "--pane=w2:pA",
                "--note=vault/Campus Portal/1842.md",
                "--session=work_1.2-beta",
                "--observe",
            ])),
            Ok(expected)
        );
    }

    #[test]
    fn live_options_without_observe_are_rejected() {
        for case in [
            &["--session", "work"][..],
            &["--session", "default"][..],
            &["--session=work"][..],
            &["--pane", "w2:pA"][..],
            &["--pane=w2:pA"][..],
            &["--note", "notes/1842.md"][..],
            &["--note=notes/1842.md"][..],
            &[
                "--session",
                "work",
                "--pane",
                "w2:pA",
                "--note",
                "notes/1842.md",
            ][..],
        ] {
            assert!(parse(os_args(case)).is_err(), "expected err for {case:?}");
        }
    }

    #[test]
    fn duplicates_are_rejected() {
        for case in [
            &["--observe", "--observe"][..],
            &["--observe", "--session", "a", "--session", "b"][..],
            &["--observe", "--session", "a", "--session", "a"][..],
            &["--observe", "--session=a", "--session", "b"][..],
            &["--observe", "--session", "a", "--session=b"][..],
            &["--observe", "--pane", "w2:pA", "--pane", "w1:p2"][..],
            &["--observe", "--pane=w2:pA", "--pane=w2:pA"][..],
            &["--observe", "--note", "a.md", "--note", "b.md"][..],
            &["--observe", "--note=a.md", "--note", "a.md"][..],
        ] {
            assert!(parse(os_args(case)).is_err(), "expected err for {case:?}");
        }
    }

    #[test]
    fn missing_empty_and_unknown_args_are_rejected() {
        for case in [
            &[""][..],
            &["--observe", ""][..],
            &["--observe", "--session"][..],
            &["--observe", "--session", ""][..],
            &["--observe", "--session="][..],
            &["--observe", "--pane"][..],
            &["--observe", "--pane", ""][..],
            &["--observe", "--pane="][..],
            &["--observe", "--note"][..],
            &["--observe", "--note", ""][..],
            &["--observe", "--note="][..],
            &["--observe", "--session", "--pane", "w2:pA"][..],
            &["--observe", "--pane", "--note", "notes/1842.md"][..],
            &["--observe", "--note", "--pane", "w2:pA"][..],
            &["--observe", "--note", "--observe"][..],
            &["--observe", "--note", "-h"][..],
            &["--observe=true"][..],
            &["--observe="][..],
            &["sample"][..],
            &["--observe", "extra"][..],
            &["--observe", "--"][..],
            &["--observe", "-"][..],
            &["--control"][..],
            &["-o"][..],
        ] {
            assert!(parse(os_args(case)).is_err(), "expected err for {case:?}");
        }
    }

    #[test]
    fn session_validation_rules() {
        let max_len = "a".repeat(MAX_ID_LEN);
        let too_long = "a".repeat(MAX_ID_LEN + 1);

        for good in [
            "default",
            "a",
            "0",
            "_",
            "_work",
            "A-Z_0.9",
            "work.1-2_3",
            &max_len,
        ] {
            assert!(valid_session(good), "expected valid session {good:?}");
            assert_eq!(
                parse(os_args(&["--observe", "--session", good])),
                Ok(Start::Observe(Options {
                    session: good.to_owned(),
                    pane: None,
                    note: None,
                }))
            );
        }

        for bad in [
            "",
            "-",
            "-lead",
            "--observe",
            ".",
            "..",
            ".hidden",
            "a..b",
            "a..",
            "../other",
            "a/b",
            "a\\b",
            "w2:pA",
            "has space",
            "has\ttab",
            "has\nnewline",
            "has\0nul",
            "has\x1besc",
            "semi;colon",
            "türkçe",
            &too_long,
        ] {
            assert!(!valid_session(bad), "expected invalid session {bad:?}");
            assert!(
                parse(os_args(&["--observe", "--session", bad])).is_err(),
                "expected parse err for session {bad:?}"
            );
        }
    }

    #[test]
    fn pane_validation_rules() {
        let max_len = "p".repeat(MAX_ID_LEN);
        let too_long = "p".repeat(MAX_ID_LEN + 1);

        for good in [
            "w2:pA", "w0:p0", "w12:p34", "0:1.0", "pH", "pane-1", "pane_1", "s1:w2:pA", &max_len,
        ] {
            assert_eq!(
                parse(os_args(&["--observe", "--pane", good])),
                Ok(Start::Observe(Options {
                    session: String::from("default"),
                    pane: Some(good.to_owned()),
                    note: None,
                })),
                "expected valid pane {good:?}"
            );
        }

        for bad in [
            "",
            "-",
            "-h",
            "--note",
            "-w2:pA",
            ".",
            "..",
            ".pH",
            "w1:..",
            "w1:p..H",
            ":",
            ":pH",
            "w1:",
            "w1::pH",
            "w1/pH",
            "w1\\pH",
            "w1: pH",
            "w2:pA\n",
            "w2:pA\0",
            "w2:pA\x1b[31m",
            "w2:pA;id",
            "w1:pĞ",
            &too_long,
        ] {
            assert!(
                parse(os_args(&["--observe", "--pane", bad])).is_err(),
                "expected parse err for pane {bad:?}"
            );
        }
    }

    #[test]
    fn note_path_validation_rules() {
        let max_path = "a".repeat(MAX_NOTE_PATH_BYTES);
        let too_long = "a".repeat(MAX_NOTE_PATH_BYTES + 1);

        for good in [
            "note.md",
            "./note.md",
            "../notes/1842.md",
            "/vault/notes/1842.md",
            "Campus Portal/issue 1842.md",
            "notlar/ğ ş ı İ.md",
            ".hidden.md",
            "./-leading-dash.md",
            "/vault/-leading-dash.md",
            &max_path,
        ] {
            assert_eq!(
                parse(os_args(&["--observe", "--note", good])),
                Ok(Start::Observe(Options {
                    session: String::from("default"),
                    pane: None,
                    note: Some(PathBuf::from(good)),
                })),
                "expected valid note path {good:?}"
            );
        }

        for bad in [
            "",
            "   ",
            "\t",
            "-",
            "-note.md",
            "--pane",
            ".",
            "..",
            "/",
            "notes/",
            "notes/.",
            "notes/..",
            "notes/a\0b.md",
            "notes/a\nb.md",
            "notes/a\rb.md",
            "notes/a\tb.md",
            "notes/a\x1b[31m.md",
            "notes/a\x7f.md",
            "notes/a\u{009b}31m.md",
            &too_long,
        ] {
            assert!(
                parse(os_args(&["--observe", "--note", bad])).is_err(),
                "expected parse err for note path {bad:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_handling() {
        use std::os::unix::ffi::OsStringExt;

        let raw_note = OsString::from_vec(b"/vault/not\xff\xfe.md".to_vec());
        assert_eq!(
            parse(vec![
                OsString::from("--observe"),
                OsString::from("--note"),
                raw_note.clone(),
            ]),
            Ok(Start::Observe(Options {
                session: String::from("default"),
                pane: None,
                note: Some(PathBuf::from(&raw_note)),
            }))
        );

        let inline_note = OsString::from_vec(b"--note=/vault/not\xff\xfe.md".to_vec());
        assert_eq!(
            parse(vec![OsString::from("--observe"), inline_note]),
            Ok(Start::Observe(Options {
                session: String::from("default"),
                pane: None,
                note: Some(PathBuf::from(raw_note)),
            }))
        );

        // Reject unsafe non-UTF8 note paths (NUL, newline, leading dash, trailing slash).
        for bad_bytes in [
            &b"/vault/not\xff\0.md"[..],
            &b"/vault/not\xff\n.md"[..],
            &b"-not\xff.md"[..],
            &b"/vault/dir\xff/"[..],
        ] {
            let bad = OsString::from_vec(bad_bytes.to_vec());
            assert!(
                parse(vec![
                    OsString::from("--observe"),
                    OsString::from("--note"),
                    bad,
                ])
                .is_err()
            );
        }

        // Reject non-UTF8 session names, pane IDs, and unknown flags.
        let bad_session = OsString::from_vec(b"work\xff".to_vec());
        assert!(
            parse(vec![
                OsString::from("--observe"),
                OsString::from("--session"),
                bad_session,
            ])
            .is_err()
        );

        let bad_inline_session = OsString::from_vec(b"--session=work\xff".to_vec());
        assert!(parse(vec![OsString::from("--observe"), bad_inline_session]).is_err());

        let bad_pane = OsString::from_vec(b"w1:p\xff".to_vec());
        assert!(
            parse(vec![
                OsString::from("--observe"),
                OsString::from("--pane"),
                bad_pane,
            ])
            .is_err()
        );

        let bad_inline_pane = OsString::from_vec(b"--pane=w1:p\xff".to_vec());
        assert!(parse(vec![OsString::from("--observe"), bad_inline_pane]).is_err());

        let bad_flag = OsString::from_vec(b"--\xff".to_vec());
        assert!(parse(vec![bad_flag]).is_err());
    }
}
