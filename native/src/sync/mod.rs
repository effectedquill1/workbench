//! Redmine import shared by the desktop and the headless user service.
pub mod actions;
mod catalog;
mod client;
mod connection;
pub mod links;
mod markdown;
mod pages;
mod vault;

pub use catalog::{GraphCatalog, GraphIssue, graph_catalog};
pub use client::VerifiedKey;
pub use connection::{Connection, connect};
use gtk::glib;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use vault::{Change, digest};

type Result<T> = std::result::Result<T, &'static str>;
const SETTINGS_ERROR: &str = "Check the local Redmine settings file.";
const STATE_ERROR: &str =
    "The previous Redmine snapshot is invalid. Check the Workbench state directory.";
const INDEX: &str = "Generated/Redmine/Index.md";
const LIMIT: u64 = 64 * 1024 * 1024;

#[derive(Default, Clone, PartialEq, Eq)]
pub struct Settings {
    pub url: String,
    pub key_file: String,
    pub vault: String,
    pub projects: Vec<u64>,
}

struct Storage {
    config: PathBuf,
    snapshot: PathBuf,
}

fn location(var: &str, default: &str) -> Result<PathBuf> {
    if let Some(dir) = env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return Ok(dir.join("workbench"));
    }
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(SETTINGS_ERROR)?;
    Ok(home.join(default).join("workbench"))
}

fn config_path() -> Result<PathBuf> {
    Ok(location("XDG_CONFIG_HOME", ".config")?.join("redmine.json"))
}

impl Storage {
    fn credential_path(&self, base: &str) -> Result<PathBuf> {
        let directory = self.config.parent().ok_or(SETTINGS_ERROR)?;
        Ok(directory.join(format!("redmine-{}.key", &digest(base.as_bytes())[..16])))
    }

    fn for_vault(path: &Path) -> Result<Self> {
        let config = config_path()?;
        vault::directories(path, false)?;
        let normalized: PathBuf = path.components().collect();
        let path = normalized.as_path();
        let file = format!("{}.json", digest(path.as_os_str().as_encoded_bytes()));
        let snapshot = location("XDG_STATE_HOME", ".local/state")?.join(file);
        if config.starts_with(path) || snapshot.starts_with(path) {
            return Err("Select a vault outside the Workbench settings and state folders.");
        }
        Ok(Self { config, snapshot })
    }
}

impl Settings {
    fn encode(&self) -> Vec<u8> {
        json!({"url":self.url,"key_file":self.key_file,"vault":self.vault,"projects":self.projects})
            .to_string()
            .into_bytes()
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let data: Value = serde_json::from_slice(bytes).map_err(|_| SETTINGS_ERROR)?;
        let text = |key: &str| {
            data[key]
                .as_str()
                .filter(|s| !s.contains(char::is_control))
                .map(str::to_owned)
                .ok_or(SETTINGS_ERROR)
        };
        Ok(Self {
            url: text("url")?,
            key_file: text("key_file")?,
            vault: text("vault")?,
            projects: data["projects"]
                .as_array()
                .ok_or(SETTINGS_ERROR)?
                .iter()
                .map(|v| v.as_u64().ok_or(SETTINGS_ERROR))
                .collect::<Result<_>>()?,
        })
    }

    fn checked_connection(&self) -> Result<Self> {
        let path = Path::new(&self.vault);
        vault::directories(path, false)?;
        if !path.is_dir() {
            return Err("Choose an existing Obsidian vault folder.");
        }
        let mut s = self.clone();
        s.vault = path
            .components()
            .collect::<PathBuf>()
            .to_str()
            .ok_or(SETTINGS_ERROR)?
            .to_owned();
        s.url = client::endpoint(&self.url)?;
        Ok(s)
    }

    fn checked(&self) -> Result<Self> {
        let mut s = self.checked_connection()?;
        s.projects.sort_unstable();
        s.projects.dedup();
        if s.projects.is_empty() || s.projects.contains(&0) {
            return Err("Choose at least one valid project.");
        }
        if s.projects.len() > 500 {
            return Err("Select up to 500 projects at a time.");
        }
        Ok(s)
    }

    fn check_key_path(&self, key: &Path) -> Result<()> {
        if key == config_path()? || key.starts_with(location("XDG_STATE_HOME", ".local/state")?) {
            return Err("Use a separate API key file, outside the settings and state files.");
        }
        if key
            .components()
            .any(|c| c == std::path::Component::ParentDir)
            || (!self.vault.is_empty() && key.starts_with(&self.vault))
        {
            return Err("Keep the API key file outside the vault.");
        }
        Ok(())
    }

    fn client(&self) -> Result<client::Client> {
        let key = Path::new(&self.key_file);
        self.check_key_path(key)?;
        client::Client::new(&self.url, key)
    }
}

fn settings_file(path: &Path) -> Result<Option<Vec<u8>>> {
    vault::directories(path.parent().ok_or(SETTINGS_ERROR)?, false)?;
    for part in [path.parent().ok_or(SETTINGS_ERROR)?, path] {
        match fs::symlink_metadata(part) {
            // SAFETY: geteuid has no arguments or preconditions.
            Ok(m) if m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0 => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => {
                return Err(
                    "Workbench settings must be owned by you and not writable by other users.",
                );
            }
        }
    }
    vault::read(path, 64 * 1024)
}

pub fn load() -> Result<Settings> {
    match settings_file(&config_path()?)? {
        None => Ok(Settings::default()),
        Some(bytes) => Settings::parse(&bytes),
    }
}

/// Validate the saved credential locally. No request is made to Redmine.
pub fn check_credential(s: &Settings) -> Result<()> {
    s.client().map(drop)
}

/// Store an explicitly submitted key separately from both the vault and JSON
/// settings. Never replace a different credential, even for the same server.
pub fn store_key(s: &Settings, key: &str) -> Result<String> {
    let base = client::endpoint(&s.url)?;
    let vault = Path::new(&s.vault);
    vault::directories(vault, false)?;
    if !vault.is_dir() {
        return Err("Choose a vault folder before saving a key.");
    }
    let storage = Storage::for_vault(vault)?;
    client::validate_key(key)?;
    let path = storage.credential_path(&base)?;
    s.check_key_path(&path)?;
    let directory = storage.config.parent().ok_or(SETTINGS_ERROR)?;
    vault::directories(directory, true)?;
    settings_file(&storage.config)?;
    let name = path.to_str().ok_or(SETTINGS_ERROR)?.to_owned();
    if let Some(existing) = vault::read(&path, 515)? {
        if existing != key.as_bytes() {
            return Err(
                "A key already exists for this server. Choose a different private key file to change accounts.",
            );
        }
    } else {
        vault::publish(
            directory,
            &[Change {
                path: path.clone(),
                before: None,
                bytes: key.as_bytes().to_vec(),
            }],
        )?;
    }
    client::Client::new(&base, &path)?;
    Ok(name)
}

pub fn projects(s: &Settings) -> Result<Vec<(u64, String)>> {
    let client = s.client()?;
    listed_projects(&mut |p| client.get(p))
}

fn listed_projects(get: &mut impl FnMut(&str) -> Result<Value>) -> Result<Vec<(u64, String)>> {
    let mut result: Vec<_> = pages::projects(get)?
        .into_iter()
        .map(|v| {
            (
                v["id"].as_u64().unwrap(),
                v["name"].as_str().unwrap().replace(char::is_control, " "),
            )
        })
        .collect();
    result.sort_by_cached_key(|p| p.1.to_lowercase());
    Ok(result)
}

pub struct Plan {
    vault: PathBuf,
    files: Vec<Change>,
    verified: Option<(Settings, VerifiedKey)>,
    summary: String,
    created: Vec<String>,
    updated: Vec<String>,
    blocked: bool,
}

impl Plan {
    /// Vault-relative generated paths only. The settings and cache are private.
    pub fn new_files(&self) -> &[String] {
        &self.created
    }

    pub fn changed_files(&self) -> &[String] {
        &self.updated
    }

    pub fn blocked(&self) -> bool {
        self.blocked
    }

    pub fn summary(&self) -> String {
        self.summary.clone()
    }
}

pub fn apply(plan: Plan) -> Result<String> {
    if plan.blocked {
        return Err(vault::CONFLICT);
    }
    if let Some((settings, verified)) = &plan.verified {
        verified.check(&settings.client()?)?;
    }
    vault::publish(&plan.vault, &plan.files)?;
    Ok(format!("Saved. {}", plan.summary))
}

fn issue_count(count: usize) -> String {
    let noun = if count == 1 { "issue" } else { "issues" };
    format!("{count} {noun}")
}

pub fn saved_projects(s: &Settings) -> Result<BTreeMap<u64, String>> {
    let path = Storage::for_vault(Path::new(&s.vault))?.snapshot;
    let mut names = BTreeMap::new();
    if let Some(bytes) = vault::read(&path, LIMIT)? {
        let data: Value = serde_json::from_slice(&bytes).map_err(|_| STATE_ERROR)?;
        if data["url"] == s.url {
            for p in data["projects"].as_array().into_iter().flatten() {
                if let (Some(id), Some(name)) = (p["id"].as_u64(), p["name"].as_str()) {
                    names.insert(id, name.replace(char::is_control, " "));
                }
            }
        }
    }
    Ok(names)
}

pub fn status(s: &Settings) -> Result<String> {
    let s = s.checked()?;
    let storage = Storage::for_vault(Path::new(&s.vault))?;
    let Some(bytes) = vault::read(&storage.snapshot, LIMIT)? else {
        return Ok("No successful import yet.".into());
    };
    let cache: Value = serde_json::from_slice(&bytes).map_err(|_| STATE_ERROR)?;
    if cache["url"] != s.url || cache["selected"] != json!(s.projects) {
        return Ok("No successful import for this selection yet.".into());
    }
    let checked = cache["checked"].as_i64().ok_or(STATE_ERROR)?;
    let count = cache["issues"].as_array().ok_or(STATE_ERROR)?.len();
    Ok(format!(
        "Last successful import {}   ·   {}",
        timestamp(checked)?,
        issue_count(count)
    ))
}

pub fn preview(s: &Settings) -> Result<Plan> {
    prepare(s, true, None)
}

/// The setup preview and publication must use the credential tested at connect.
pub fn preview_verified(s: &Settings, verified: &VerifiedKey) -> Result<Plan> {
    prepare(s, true, Some(verified))
}

pub fn preview_saved(s: &Settings) -> Result<Plan> {
    prepare(s, false, None)
}

fn prepare(s: &Settings, save_settings: bool, verified: Option<&VerifiedKey>) -> Result<Plan> {
    let s = s.checked()?;
    let storage = Storage::for_vault(Path::new(&s.vault))?;
    let client = s.client()?;
    if let Some(verified) = verified {
        verified.check(&client)?;
    }
    let now = glib::DateTime::now_utc()
        .map_err(|_| STATE_ERROR)?
        .to_unix();
    // A credential rotation forces fresh permissions to be reflected.
    let modified = fs::metadata(&s.key_file)
        .and_then(|m| m.modified())
        .map_err(|_| SETTINGS_ERROR)?;
    let stamp = modified
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| SETTINGS_ERROR)?
        .as_nanos()
        .to_string();
    let binding = verified.map(|key| (s.clone(), key.clone()));
    let mut preview = plan(s, storage, now, &stamp, save_settings, &mut |p| {
        client.get(p)
    })?;
    preview.verified = binding;
    Ok(preview)
}

fn timestamp(seconds: i64) -> Result<String> {
    glib::DateTime::from_unix_utc(seconds)
        .and_then(|dt| dt.format("%Y-%m-%dT%H:%M:%SZ"))
        .map(String::from)
        .map_err(|_| STATE_ERROR)
}

// Complete every page before touching the vault. Incremental reads overlap the
// last start by five minutes. A daily full read reconciles moved and hidden issues.
fn plan(
    s: Settings,
    storage: Storage,
    now: i64,
    stamp: &str,
    save_settings: bool,
    get: &mut impl FnMut(&str) -> Result<Value>,
) -> Result<Plan> {
    let existing = settings_file(&storage.config)?;
    let previous = existing.as_deref().map(Settings::parse).transpose()?;
    let same = previous
        .as_ref()
        .is_some_and(|prior| prior.checked().is_ok_and(|old| old == s));
    if !save_settings && !same {
        return Err(vault::CONFLICT);
    }
    let config_before = existing.as_deref().map(digest);
    let prior = vault::read(&storage.snapshot, LIMIT)?;
    let cache: Value = match &prior {
        Some(bytes) => serde_json::from_slice(bytes).map_err(|_| STATE_ERROR)?,
        None => json!({}),
    };
    if prior.is_some() && cache["url"] != s.url {
        return Err("This vault already has a different Redmine source. Choose another vault.");
    }
    let last = cache["checked"].as_i64().unwrap_or_default();
    let full = cache["full"].as_i64().unwrap_or_default();
    let incremental = prior.is_some()
        && cache["selected"] == json!(s.projects)
        && cache["key_file"] == s.key_file
        && cache["key_stamp"] == stamp
        && (0..86400).contains(&now.saturating_sub(full))
        && last <= now
        && last >= full;
    let since = if incremental {
        Some(timestamp(last.saturating_sub(300))?)
    } else {
        None
    };

    let selected: Vec<_> = pages::projects(get)?
        .into_iter()
        .filter(|p| {
            p["id"]
                .as_u64()
                .is_some_and(|id| s.projects.binary_search(&id).is_ok())
        })
        .collect();
    if selected.len() != s.projects.len() {
        return Err("A selected project is unavailable. Fetch projects and review the selection.");
    }
    let mut merged = BTreeMap::new();
    if incremental {
        for issue in cache["issues"].as_array().ok_or(STATE_ERROR)? {
            merged.insert(issue["id"].as_u64().ok_or(STATE_ERROR)?, issue.clone());
        }
    }
    let mut seen = BTreeSet::new();
    for &project in &s.projects {
        for issue in pages::issues(get, project, since.as_deref())? {
            let id = issue["id"].as_u64().ok_or(STATE_ERROR)?;
            if !seen.insert(id) {
                return Err("Issue moved while importing. Retry the preview.");
            }
            merged.insert(id, issue);
            if merged.len() > 50000 {
                return Err("Choose fewer projects. The sync limit is 50,000 issues.");
            }
        }
    }
    let issues: Vec<_> = merged.into_values().collect();
    let rendered = markdown::render(&selected, &issues)?;
    let mut hashes = cache["hashes"].as_object().cloned().unwrap_or_default();
    let retained = hashes
        .keys()
        .filter(|key| !rendered.contains_key(*key))
        .count();
    let mut files = Vec::new();
    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut conflicts = Vec::new();
    for (name, text) in rendered {
        let path = Path::new(&s.vault).join(&name);
        let before = vault::fingerprint(&path)?;
        let next = digest(text.as_bytes());
        match &before {
            Some(old) if hashes.get(&name).and_then(Value::as_str) != Some(old) => {
                conflicts.push(name.clone());
            }
            Some(old) if *old != next => updated.push(name.clone()),
            None => created.push(name.clone()),
            _ => (),
        }
        hashes.insert(name, json!(next));
        files.push(Change {
            path,
            before,
            bytes: text.into_bytes(),
        });
    }
    files.sort_by_key(|c| c.path.ends_with(INDEX));
    let mut summary = format!(
        "{}   ·   {} new {}   ·   {} changed",
        issue_count(issues.len()),
        created.len(),
        if created.len() == 1 { "file" } else { "files" },
        updated.len()
    );
    if retained > 0 {
        summary += &format!("   ·   {retained} older files kept outside the index");
    }
    if let Some(first) = conflicts.first() {
        summary = format!("Local changes in {first}. Review this file before importing.");
    }
    let state = json!({
        "url":s.url,"selected":s.projects,"projects":selected,"key_file":s.key_file,"key_stamp":stamp,
        "checked":now,"full":if incremental {full}else{now},"issues":issues,"hashes":hashes
    })
    .to_string()
    .into_bytes();
    if state.len() as u64 > LIMIT {
        return Err("The snapshot exceeds 64 MiB. Select fewer projects.");
    }
    files.push(Change {
        path: storage.config,
        before: config_before,
        bytes: if same { existing.unwrap() } else { s.encode() },
    });
    files.push(Change {
        path: storage.snapshot,
        before: prior.as_deref().map(digest),
        bytes: state,
    });
    Ok(Plan {
        vault: s.vault.into(),
        files,
        verified: None,
        summary,
        created,
        updated,
        blocked: !conflicts.is_empty(),
    })
}

/// A local-only picker. Paths come from validated numeric IDs, never issue titles.
pub struct SavedNote {
    pub title: String,
    pub detail: String,
    pub path: PathBuf,
}

/// The picker's rows and refresh settings from one validated local import.
pub struct SavedList {
    pub settings: Settings,
    pub checked: String,
    pub notes: Vec<SavedNote>,
}

const EMPTY: &str = "Import a project with Redmine first.";

pub fn saved_list() -> Result<SavedList> {
    catalog::saved(notes)
}

pub fn saved_notes() -> Result<Vec<SavedNote>> {
    Ok(saved_list()?.notes)
}

fn notes(s: &Settings, snapshot: &Path) -> Result<SavedList> {
    let saved = catalog::read(s, snapshot)?;
    let plain = |text: &str| text.replace(char::is_control, " ");
    let mut notes = vec![SavedNote {
        title: "Redmine index".into(),
        detail: format!("All projects   ·   {}", saved.checked),
        path: saved.root.join(INDEX),
    }];
    for issue in saved.issues.into_iter().rev() {
        notes.push(SavedNote {
            title: format!("#{}   {}", issue.id, plain(&issue.subject)),
            detail: format!(
                "{}   ·   {}",
                plain(&issue.project_name),
                plain(&issue.status)
            ),
            path: issue.path,
        });
    }
    Ok(SavedList {
        settings: s.clone(),
        checked: saved.checked,
        notes,
    })
}

#[cfg(test)]
mod tests;
