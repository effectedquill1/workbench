//! What an observed agent is doing, read from Herdr protocol 22, and the pane filter.

/// An agent's activity as the observer shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Working,
    Blocked,
    Done,
    Unknown,
    Disconnected,
}

impl Activity {
    /// Reads a protocol 22 `agent_status`. Only the exact values count and anything
    /// else is `Unknown`. A lost connection is `Disconnected` whatever the status says.
    pub fn from_herdr(raw: &str, connected: bool) -> Self {
        if !connected {
            return Self::Disconnected;
        }
        match raw {
            "idle" => Self::Idle,
            "working" => Self::Working,
            "blocked" => Self::Blocked,
            "done" => Self::Done,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Working => "Working",
            Self::Blocked => "Needs you",
            Self::Done => "Done",
            Self::Unknown => "Unknown",
            Self::Disconnected => "Disconnected",
        }
    }

    /// One of the status classes in style.css.
    pub fn css(self) -> &'static str {
        match self {
            Self::Working | Self::Done => "working",
            Self::Blocked => "attention",
            Self::Idle | Self::Unknown | Self::Disconnected => "idle",
        }
    }

    pub fn needs_you(self) -> bool {
        self == Self::Blocked
    }
}

/// True when the trimmed query is empty or occurs, ignoring case, inside one field.
pub fn matches(query: &str, tab: &str, agent: &str, pane_id: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let query = fold(query.trim());
    [tab, agent, pane_id]
        .iter()
        .any(|field| fold(field).contains(&query))
}

/// Lowercases, treating Turkish İ, I, ı and i as one letter so either spelling finds the other.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|&c| c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Activity::*, *};

    #[test]
    fn reads_exact_protocol_values_and_fails_closed() {
        for (raw, want) in [
            ("idle", Idle),
            ("working", Working),
            ("blocked", Blocked),
            ("done", Done),
            ("unknown", Unknown),
        ] {
            assert_eq!(Activity::from_herdr(raw, true), want, "{raw}");
            assert_eq!(Activity::from_herdr(raw, false), Disconnected, "{raw}");
        }
        for raw in [
            "",
            "Working",
            " idle",
            "done\n",
            "running",
            "blocked\0",
            "needs you",
        ] {
            assert_eq!(Activity::from_herdr(raw, true), Unknown, "{raw:?}");
            assert_eq!(Activity::from_herdr(raw, false), Disconnected, "{raw:?}");
        }
    }

    #[test]
    fn labels_classes_and_attention() {
        for (activity, label, css, needs_you) in [
            (Idle, "Idle", "idle", false),
            (Working, "Working", "working", false),
            (Blocked, "Needs you", "attention", true),
            (Done, "Done", "working", false),
            (Unknown, "Unknown", "idle", false),
            (Disconnected, "Disconnected", "idle", false),
        ] {
            assert_eq!(activity.label(), label);
            assert_eq!(activity.css(), css);
            assert_eq!(activity.needs_you(), needs_you, "{activity:?}");
        }
    }

    #[test]
    fn filters_any_field_ignoring_case_and_outer_space() {
        let hit = |q| matches(q, "Orchard API", "Codex", "w1:p7");
        for q in [
            "", "   ", "orchard", " API ", "chard a", "CODEX", "dex", "W1:P", "p7",
        ] {
            assert!(hit(q), "{q:?}");
        }
        for q in ["claude", "api codex", "p8", "orchard  api"] {
            assert!(!hit(q), "{q:?}");
        }
        for (q, tab) in [
            ("istanbul", "İstanbul"),
            ("İSTANBUL", "istanbul"),
            ("ÇALIŞ", "çalışma"),
        ] {
            assert!(matches(q, tab, "", ""), "{q:?}");
        }
    }
}
