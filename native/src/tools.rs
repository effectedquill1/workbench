use std::fs;
use std::path::Path;

/// Built-in terminal and coding-agent launcher presets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tool {
    Claude,
    Codex,
    Fish,
    Gemini,
    Agy,
    OpenCode,
}

/// Launcher presets in display order.
pub const TOOLS: [Tool; 6] = [
    Tool::Claude,
    Tool::Codex,
    Tool::Fish,
    Tool::Gemini,
    Tool::Agy,
    Tool::OpenCode,
];

impl Tool {
    /// Friendly display name for the launcher UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::Fish => "Fish",
            Self::Gemini => "Gemini",
            Self::Agy => "Antigravity",
            Self::OpenCode => "OpenCode",
        }
    }

    /// Exact executable binary name (no shell or interpolation).
    pub fn executable(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Fish => "fish",
            Self::Gemini => "gemini",
            Self::Agy => "agy",
            Self::OpenCode => "opencode",
        }
    }

    /// Agent kind matching the executable, or `None` for the Fish shell.
    pub fn agent_kind(self) -> Option<&'static str> {
        match self {
            Self::Fish => None,
            _ => Some(self.executable()),
        }
    }
}

/// Accepts an existing absolute local UTF-8 directory path with no control characters.
pub fn checked_folder(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let text = path.to_str()?;
    if text.is_empty() || text.starts_with("//") || text.chars().any(char::is_control) {
        return None;
    }
    if !fs::metadata(path).ok()?.is_dir() {
        return None;
    }
    Some(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("wb-tools-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn presets_order_labels_executables_and_agent_kinds() {
        assert_eq!(
            TOOLS,
            [
                Tool::Claude,
                Tool::Codex,
                Tool::Fish,
                Tool::Gemini,
                Tool::Agy,
                Tool::OpenCode,
            ]
        );
        let expected = [
            (Tool::Claude, "Claude Code", "claude", Some("claude")),
            (Tool::Codex, "Codex", "codex", Some("codex")),
            (Tool::Fish, "Fish", "fish", None),
            (Tool::Gemini, "Gemini", "gemini", Some("gemini")),
            (Tool::Agy, "Antigravity", "agy", Some("agy")),
            (Tool::OpenCode, "OpenCode", "opencode", Some("opencode")),
        ];
        for (tool, label, exe, kind) in expected {
            assert_eq!(tool.label(), label);
            assert_eq!(tool.executable(), exe);
            assert_eq!(tool.agent_kind(), kind);
        }
    }

    #[test]
    fn checked_folder_accepts_unicode_and_spaces_and_rejects_invalid() {
        let root = scratch_dir("ok");
        let valid = root.join("Campus Portal ğ ş ı İ");
        fs::create_dir(&valid).unwrap();
        assert_eq!(
            checked_folder(&valid),
            Some(valid.to_str().unwrap().to_owned())
        );

        let file = root.join("note.md");
        fs::write(&file, "sample").unwrap();
        assert_eq!(checked_folder(&file), None);
        assert_eq!(checked_folder(&root.join("missing")), None);
        assert_eq!(checked_folder(Path::new("relative/dir")), None);
        assert_eq!(checked_folder(Path::new(".")), None);
        assert_eq!(checked_folder(Path::new("")), None);
        assert_eq!(checked_folder(Path::new("//remote/share")), None);

        let ctrl = root.join("bad\ndir");
        let _ = fs::create_dir(&ctrl);
        assert_eq!(checked_folder(&ctrl), None);

        #[cfg(unix)]
        {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;
            let raw = root.join(OsStr::from_bytes(b"dir-\xff"));
            fs::create_dir(&raw).unwrap();
            assert_eq!(checked_folder(&raw), None);
        }

        let _ = fs::remove_dir_all(&root);
    }
}
