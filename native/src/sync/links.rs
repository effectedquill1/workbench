//! Explicit pane links, scoped to one Redmine server and vault. The local file
//! contains only hashed identities, project IDs and issue IDs.
use super::{Result, location, vault};
use std::{collections::BTreeMap, fs, os::unix::fs::MetadataExt, path::PathBuf};

const LIMIT: u64 = 4 * 1024 * 1024;
const INVALID: &str = "Invalid saved agent links. Check the Workbench state folder.";
const IO: &str = "Cannot access agent links. Check the Workbench state folder and permissions.";
const CHANGED: &str = "Agent links changed in another window. Refresh the map and try again.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub project: u64,
    pub issue: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Links {
    path: PathBuf,
    revision: Option<String>,
    entries: BTreeMap<String, Target>,
}

fn valid_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn key(session: &str, pane: &str, terminal: &str) -> Option<String> {
    let parts = [session, pane, terminal];
    if parts
        .iter()
        .any(|s| s.is_empty() || s.contains(char::is_control))
    {
        return None;
    }
    Some(vault::digest(&serde_json::to_vec(&parts).ok()?))
}

pub fn load(scope: &str) -> Result<Links> {
    read(location("XDG_STATE_HOME", ".local/state")?, scope)
}

fn read(directory: PathBuf, scope: &str) -> Result<Links> {
    if !valid_digest(scope) {
        return Err(INVALID);
    }
    let path = directory.join(format!("links-{scope}.json"));
    vault::directories(&directory, false).map_err(|_| IO)?;
    for part in [&directory, &path] {
        match fs::symlink_metadata(part) {
            // SAFETY: geteuid takes no arguments and has no preconditions.
            Ok(m) if m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0 => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(IO),
        }
    }
    let mut links = Links {
        path,
        ..Links::default()
    };
    if let Some(bytes) = vault::read(&links.path, LIMIT).map_err(|_| IO)? {
        let rows: Vec<(String, u64, u64)> = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
        for (identity, project, issue) in rows {
            if !valid_digest(&identity)
                || project == 0
                || issue == 0
                || links
                    .entries
                    .insert(identity, Target { project, issue })
                    .is_some()
            {
                return Err(INVALID);
            }
        }
        links.revision = Some(vault::digest(&bytes));
    }
    Ok(links)
}

impl Links {
    pub fn get(&self, session: &str, pane: &str, terminal: &str) -> Option<Target> {
        self.entries.get(&key(session, pane, terminal)?).copied()
    }

    /// Persist on a worker thread. A failed write leaves this snapshot unchanged.
    pub fn set(
        &mut self,
        session: &str,
        pane: &str,
        terminal: &str,
        target: Option<Target>,
    ) -> Result<()> {
        let directory = self.path.parent().ok_or(IO)?;
        let identity = key(session, pane, terminal).ok_or("Choose a verified terminal.")?;
        let mut next = self.entries.clone();
        if let Some(t) = target {
            if t.project == 0 || t.issue == 0 {
                return Err("Choose a valid Redmine issue.");
            }
            next.insert(identity, t);
        } else {
            next.remove(&identity);
        }
        let rows: Vec<_> = next
            .iter()
            .map(|(id, t)| (id, t.project, t.issue))
            .collect();
        let bytes = serde_json::to_vec(&rows).map_err(|_| IO)?;
        if bytes.len() as u64 > LIMIT {
            return Err("Agent link storage is full. Remove unused links first.");
        }
        let revision = vault::digest(&bytes);
        vault::directories(directory, true).map_err(|_| IO)?;
        let change = vault::Change {
            path: self.path.clone(),
            before: self.revision.clone(),
            bytes,
        };
        vault::publish(directory, &[change]).map_err(|error| {
            if error == vault::CONFLICT {
                CHANGED
            } else {
                IO
            }
        })?;
        self.entries = next;
        self.revision = Some(revision);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, symlink};

    fn temp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("wb-links-{name}-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        root
    }

    const TARGET: Target = Target {
        project: 7,
        issue: 42,
    };

    #[test]
    fn only_the_same_scoped_terminal_resolves_and_stale_writes_fail() {
        let root = temp("links");
        let scope = vault::digest(b"server and vault");
        let open = || read(root.join("state"), &scope).unwrap();
        let mut links = open();
        let mut missing = links.clone();
        links
            .set("session", "pane", "terminal", Some(TARGET))
            .unwrap();
        assert_eq!(
            missing.set("session", "pane", "terminal", None),
            Err(CHANGED)
        );
        let bytes = fs::read_to_string(&links.path).unwrap();
        for raw in ["session", "pane", "terminal"] {
            assert!(!bytes.contains(raw));
        }
        assert_eq!(fs::metadata(&links.path).unwrap().mode() & 0o777, 0o600);
        let mut copy = open();
        assert_eq!(copy.get("session", "pane", "terminal"), Some(TARGET));
        assert_eq!(copy.get("session", "pane", "replacement"), None);
        assert_eq!(copy.get("session", "different", "terminal"), None);
        assert_eq!(copy.get("other", "pane", "terminal"), None);
        let other = read(root.join("state"), &vault::digest(b"other")).unwrap();
        assert_eq!(other.get("session", "pane", "terminal"), None);
        links.set("session", "second", "two", Some(TARGET)).unwrap();
        assert_eq!(copy.set("session", "pane", "terminal", None), Err(CHANGED));
        assert_eq!(copy.get("session", "pane", "terminal"), Some(TARGET));
        links.set("session", "pane", "terminal", None).unwrap();
        assert_eq!(open().get("session", "pane", "terminal"), None);
        assert_eq!(open().get("session", "second", "two"), Some(TARGET));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_scopes_rows_sizes_and_symlinks_are_rejected() {
        let root = temp("invalid");
        let scope = vault::digest(b"scope");
        let open = || read(root.clone(), &scope);
        assert!(read(root.clone(), "../bad").is_err());
        let path = open().unwrap().path;
        for rows in [
            serde_json::json!([["bad", 7, 42]]),
            serde_json::json!([[scope, 0, 42]]),
            serde_json::json!([[scope, 7, 42], [scope, 8, 43]]),
        ] {
            fs::write(&path, rows.to_string()).unwrap();
            assert!(open().is_err());
        }
        fs::File::create(&path).unwrap().set_len(LIMIT + 1).unwrap();
        assert!(open().is_err());
        fs::remove_file(&path).unwrap();
        let other = root.join("other");
        fs::write(&other, "[]").unwrap();
        symlink(&other, &path).unwrap();
        assert!(open().is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
