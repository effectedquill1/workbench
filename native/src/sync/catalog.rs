//! The offline issue catalog. The graph and the saved-note picker read the same
//! validated snapshot. Nothing here opens the API key or any note.
use super::{EMPTY, LIMIT, Result, STATE_ERROR, Settings, Storage, load, timestamp, vault};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphCatalog {
    pub scope: String,
    pub checked: String,
    pub projects: BTreeMap<u64, String>,
    pub issues: Vec<GraphIssue>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphIssue {
    pub id: u64,
    pub project: u64,
    pub subject: String,
    pub status: String,
    pub path: PathBuf,
}

/// The last successful import for the saved settings, read locally.
pub fn graph_catalog() -> Result<GraphCatalog> {
    saved(|s, snapshot| read(s, snapshot).map(GraphCatalog::from))
}

/// Runs `f` with the checked saved settings and their snapshot path.
pub(super) fn saved<T>(f: impl FnOnce(&Settings, &Path) -> Result<T>) -> Result<T> {
    let s = load()?;
    if s.vault.is_empty() {
        return Err(EMPTY);
    }
    let s = s.checked()?;
    f(&s, &Storage::for_vault(Path::new(&s.vault))?.snapshot)
}

/// One stored issue with its text as saved. `project_name` is the issue's own copy.
pub(super) struct Row {
    pub id: u64,
    pub project: u64,
    pub project_name: String,
    pub subject: String,
    pub status: String,
    pub path: PathBuf,
}

pub(super) struct Snapshot {
    pub scope: String,
    pub root: PathBuf,
    pub checked: String,
    pub projects: BTreeMap<u64, String>,
    pub issues: Vec<Row>,
}

/// Reads the snapshot of checked settings. IDs must be positive and unique, the
/// projects exactly the selected ones, and every issue inside one of them.
pub(super) fn read(s: &Settings, snapshot: &Path) -> Result<Snapshot> {
    let bytes = vault::read(snapshot, LIMIT)?.ok_or(EMPTY)?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| STATE_ERROR)?;
    if data["url"] != s.url || data["selected"] != json!(s.projects) {
        return Err(EMPTY);
    }
    let number = |v: &Value| v.as_u64().filter(|&n| n > 0).ok_or(STATE_ERROR);
    let text = |v: &Value| {
        v.as_str()
            .filter(|t| !label(t).is_empty())
            .map(str::to_owned)
            .ok_or(STATE_ERROR)
    };
    let mut projects = BTreeMap::new();
    for p in data["projects"].as_array().ok_or(STATE_ERROR)? {
        if projects
            .insert(number(&p["id"])?, text(&p["name"])?)
            .is_some()
        {
            return Err(STATE_ERROR);
        }
    }
    if !projects.keys().eq(&s.projects) {
        return Err(STATE_ERROR);
    }
    let root = PathBuf::from(&s.vault);
    let mut seen = BTreeSet::new();
    let mut issues = Vec::new();
    for issue in data["issues"].as_array().ok_or(STATE_ERROR)? {
        let (id, project) = (number(&issue["id"])?, number(&issue["project"]["id"])?);
        if !seen.insert(id) || !projects.contains_key(&project) {
            return Err(STATE_ERROR);
        }
        issues.push(Row {
            id,
            project,
            project_name: text(&issue["project"]["name"])?,
            subject: text(&issue["subject"])?,
            status: text(&issue["status"]["name"])?,
            path: root.join(format!("Generated/Redmine/{project}/{id}.md")),
        });
    }
    Ok(Snapshot {
        // The URL alphabet has no line break, so this pair cannot collide.
        scope: vault::digest(format!("{}\n{}", s.url, s.vault).as_bytes()),
        checked: timestamp(data["checked"].as_i64().ok_or(STATE_ERROR)?)?,
        root,
        projects,
        issues,
    })
}

impl From<Snapshot> for GraphCatalog {
    fn from(s: Snapshot) -> Self {
        let mut issues: Vec<_> = s
            .issues
            .into_iter()
            .map(|r| GraphIssue {
                id: r.id,
                project: r.project,
                subject: label(&r.subject),
                status: label(&r.status),
                path: r.path,
            })
            .collect();
        issues.sort_by_key(|i| i.id);
        Self {
            scope: s.scope,
            checked: s.checked,
            projects: s
                .projects
                .into_iter()
                .map(|(id, n)| (id, label(&n)))
                .collect(),
            issues,
        }
    }
}

/// One line of visible text: control, invisible and direction characters become
/// spaces, and runs of space collapse.
fn label(s: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}')
            || matches!(
                c,
                '\u{2060}'..='\u{2069}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
            )
    };
    s.split(hidden)
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}
