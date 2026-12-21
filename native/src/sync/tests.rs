use super::*;
use std::{
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    sync::atomic::{AtomicUsize, Ordering},
};

const NOW: i64 = 1_800_000_000;
struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = env::temp_dir().join(format!(
            "workbench-sync-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        fs::create_dir(root.join("vault")).unwrap();
        Self(root)
    }

    fn settings(&self) -> Settings {
        Settings {
            url: "https://example.invalid".into(),
            vault: self.0.join("vault").to_str().unwrap().into(),
            key_file: self.0.join("key").to_str().unwrap().into(),
            projects: vec![7],
        }
    }

    fn storage(&self) -> Storage {
        Storage {
            config: self.0.join("settings.json"),
            snapshot: self.0.join("state.json"),
        }
    }

    fn preview(&self, now: i64, delta: bool, values: Vec<Value>) -> Result<Plan> {
        self.prepare(now, delta, values, true)
    }

    fn prepare(
        &self,
        now: i64,
        delta: bool,
        values: Vec<Value>,
        save_settings: bool,
    ) -> Result<Plan> {
        let mut calls = 0;
        let result = plan(
            self.settings(),
            self.storage(),
            now,
            "1",
            save_settings,
            &mut |path| {
                calls += 1;
                if path.starts_with("/projects.json?") {
                    Ok(
                        json!({"total_count":1,"limit":100,"offset":0,"projects":[{"id":7,"name":"Sample"}]}),
                    )
                } else {
                    assert!(path.contains("project_id=7") && path.contains("updated_on=") == delta);
                    Ok(json!({"total_count":values.len(),"limit":100,"offset":0,"issues":values}))
                }
            },
        );
        if result.is_ok() {
            assert_eq!(calls, 2);
        }
        result
    }

    fn index(&self) -> String {
        fs::read_to_string(self.0.join("vault").join(INDEX)).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn issue(id: u64, title: &str) -> Value {
    json!({"id":id,"project":{"id":7,"name":"Sample"},"subject":title,"status":{"name":"Open"},
        "updated_on":"2026-01-01T00:00:00Z","description":"private body"})
}

#[test]
fn preview_lists_only_new_and_changed_generated_files() {
    let f = Fixture::new();
    let first = f.preview(NOW, false, vec![issue(42, "First")]).unwrap();
    let summary = "Generated/Redmine/7/42.md";
    assert_eq!(first.new_files(), &[summary, INDEX]);
    assert!(first.changed_files().is_empty());
    apply(first).unwrap();
    let unchanged = f.prepare(NOW + 100, true, vec![], false).unwrap();
    assert!(unchanged.new_files().is_empty());
    assert!(unchanged.changed_files().is_empty());
    let next = f
        .prepare(
            NOW + 120,
            true,
            vec![issue(42, "Second"), issue(43, "New")],
            false,
        )
        .unwrap();
    assert_eq!(next.new_files(), &["Generated/Redmine/7/43.md"]);
    assert_eq!(next.changed_files(), &[summary, INDEX]);
}

#[test]
fn incremental_merge_keeps_unmodified_issues_until_full_reconciliation() {
    let f = Fixture::new();
    let first = f
        .preview(NOW, false, vec![issue(1, "First"), issue(2, "Second")])
        .unwrap();
    assert!(!f.storage().config.exists());
    assert!(!f.0.join("vault/Generated").exists());
    apply(first).unwrap();
    let before = fs::read_to_string(f.storage().snapshot).unwrap();
    assert!(!before.contains("private body"));
    apply(
        f.preview(NOW + 400, true, vec![issue(1, "Changed")])
            .unwrap(),
    )
    .unwrap();
    assert!(
        f.index().contains("Second")
            && f.index().contains("Changed")
            && !f.index().contains("First")
    );
    let full = f
        .preview(NOW + 86400, false, vec![issue(1, "Changed")])
        .unwrap();
    assert!(full.summary().contains("kept outside"));
    apply(full).unwrap();
    assert!(!f.index().contains("Second"));
    assert!(f.0.join("vault/Generated/Redmine/7/2.md").is_file());
}

#[test]
fn user_edits_before_or_after_preview_never_get_replaced() {
    let f = Fixture::new();
    apply(f.preview(NOW, false, vec![issue(1, "Original")]).unwrap()).unwrap();
    let update = f.preview(NOW + 900, true, vec![issue(1, "New")]).unwrap();
    let path = f.0.join("vault/Generated/Redmine/7/1.md");
    fs::write(&path, "My edits").unwrap();
    assert_eq!(apply(update), Err(vault::CONFLICT));
    let conflict = f.preview(NOW + 1200, true, vec![issue(1, "New")]).unwrap();
    assert!(conflict.blocked() && conflict.summary().contains("7/1.md"));
    assert!(apply(conflict).is_err());
    assert!(f.index().contains("Original"));
    assert_eq!(fs::read_to_string(path).unwrap(), "My edits");
}

#[test]
fn stale_plan_cannot_roll_back_a_newer_publication() {
    let f = Fixture::new();
    let older = f.preview(NOW, false, vec![issue(1, "Old")]).unwrap();
    let newer = f.preview(NOW + 5, false, vec![issue(1, "New")]).unwrap();
    apply(newer).unwrap();
    assert!(apply(older).is_err());
    assert!(f.index().contains("New"));
}

#[test]
fn saved_refresh_expires_even_when_a_newer_import_only_advances_the_snapshot() {
    let f = Fixture::new();
    apply(f.preview(NOW, false, vec![issue(1, "Original")]).unwrap()).unwrap();
    let pending = f
        .prepare(NOW + 60, true, vec![issue(1, "Pending")], false)
        .unwrap();
    assert!(!pending.blocked());

    // A timer check publishes a newer snapshot without changing the Markdown.
    apply(f.prepare(NOW + 120, true, vec![], false).unwrap()).unwrap();
    assert_eq!(apply(pending), Err(vault::CONFLICT));
    let current = notes(&f.settings(), &f.storage().snapshot).unwrap();
    assert_eq!(current.checked, timestamp(NOW + 120).unwrap());
    assert_eq!(current.notes[1].title, "#1   Original");
    assert!(f.index().contains("Original"));
}

#[test]
fn folder_substitution_does_not_redirect_the_import() {
    let f = Fixture::new();
    let plan = f.preview(NOW, false, vec![issue(1, "Original")]).unwrap();
    symlink(&f.0, f.0.join("vault/Generated")).unwrap();
    assert!(apply(plan).is_err());
    assert!(!f.0.join("Redmine").exists());
    assert!(!f.storage().snapshot.exists());
}

#[test]
fn invalid_or_writable_settings_are_not_replaced() {
    let f = Fixture::new();
    let path = f.storage().config;
    fs::write(&path, b"broken").unwrap();
    assert!(f.preview(NOW, false, vec![]).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"broken");
    fs::write(&path, f.settings().encode()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(settings_file(&path).is_err());
}

#[test]
fn saved_notes_keep_their_titles_order_and_numeric_paths() {
    let f = Fixture::new();
    let mut first = issue(1, "First");
    first["project"]["name"] = json!("Old\tname");
    let second = issue(2, "Line\nbreak\u{202e}  x");
    apply(f.preview(NOW, false, vec![first, second]).unwrap()).unwrap();
    let vault = f.0.join("vault");
    let row = |title: &str, detail: &str, path: &str| {
        (title.to_owned(), detail.to_owned(), vault.join(path))
    };
    let settings = f.settings().checked().unwrap();
    let saved = notes(&settings, &f.storage().snapshot).unwrap();
    assert!(saved.settings == settings);
    assert_eq!(saved.checked, "2027-01-15T08:00:00Z");
    let rows: Vec<_> = saved
        .notes
        .into_iter()
        .map(|n| (n.title, n.detail, n.path))
        .collect();
    assert_eq!(
        rows,
        [
            row(
                "Redmine index",
                "All projects   ·   2027-01-15T08:00:00Z",
                INDEX
            ),
            row(
                "#2   Line break\u{202e}  x",
                "Sample   ·   Open",
                "Generated/Redmine/7/2.md"
            ),
            row(
                "#1   First",
                "Old name   ·   Open",
                "Generated/Redmine/7/1.md"
            ),
        ]
    );
    let mut other = f.settings();
    other.url = "https://other.invalid".into();
    assert_eq!(notes(&other, &f.storage().snapshot).err(), Some(EMPTY));
    assert_eq!(
        notes(&f.settings(), &f.0.join("none.json")).err(),
        Some(EMPTY)
    );
}

/// Projects 7 and 8 are selected; project 8 has no issues. No key file or note exists.
fn catalog(f: &Fixture, edit: fn(&mut Value)) -> Result<GraphCatalog> {
    let mut data = json!({
        "url":"https://example.invalid","selected":[7,8],"checked":NOW,"key_file":"/missing",
        "projects":[{"id":8,"name":"Light\u{202e}house"},{"id":7,"name":"Sample\n  East"}],
        "issues":[issue(5, "Fix\u{200b}  login"), issue(2, "Second")],
        "hashes":{"Generated/Redmine/9/9.md":"0"}
    });
    edit(&mut data);
    fs::write(f.storage().snapshot, data.to_string()).unwrap();
    let mut s = f.settings();
    s.projects = vec![8, 7];
    catalog::read(&s.checked().unwrap(), &f.storage().snapshot).map(GraphCatalog::from)
}

#[test]
fn catalog_lists_every_selected_project_and_issue_by_number() {
    let f = Fixture::new();
    let c = catalog(&f, |_| ()).unwrap();
    let vault = f.settings().vault;
    assert_eq!(
        c.scope,
        digest(format!("https://example.invalid\n{vault}").as_bytes())
    );
    assert_eq!(c.checked, "2027-01-15T08:00:00Z");
    let names = [(7, "Sample East".into()), (8, "Light house".into())];
    assert_eq!(c.projects, BTreeMap::from(names));
    let graph = |id, subject: &str| GraphIssue {
        id,
        project: 7,
        subject: subject.into(),
        status: "Open".into(),
        path: Path::new(&vault).join(format!("Generated/Redmine/7/{id}.md")),
    };
    assert_eq!(c.issues, [graph(2, "Second"), graph(5, "Fix login")]);
    let _: fn() -> Result<GraphCatalog> = crate::sync::graph_catalog;
}

#[test]
fn catalog_rejects_duplicate_missing_or_mismatched_ids() {
    let f = Fixture::new();
    let broken: [fn(&mut Value); 11] = [
        |d| {
            d["projects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":7,"name":"Copy"}))
        },
        |d| d["projects"] = json!([{"id":7,"name":"Sample"}]),
        |d| d["projects"][0]["id"] = json!(9),
        |d| d["projects"][1]["name"] = json!(" \u{200b}"),
        |d| d["issues"][0]["id"] = json!(2),
        |d| d["issues"][0]["id"] = json!(0),
        |d| d["issues"][0]["id"] = json!("5"),
        |d| d["issues"][0]["project"]["id"] = json!(9),
        |d| d["issues"][0]["subject"] = json!("\n"),
        |d| d["issues"][0]["status"] = json!({}),
        |d| d["checked"] = json!("today"),
    ];
    for (n, edit) in broken.into_iter().enumerate() {
        assert_eq!(catalog(&f, edit), Err(STATE_ERROR), "case {n}");
    }
    assert_eq!(catalog(&f, |d| d["selected"] = json!([7])), Err(EMPTY));
    assert_eq!(
        catalog(&f, |d| d["url"] = json!("https://other.invalid")),
        Err(EMPTY)
    );
}

#[test]
fn catalog_scope_follows_only_the_normalized_server_and_vault() {
    let f = Fixture::new();
    fs::create_dir(f.0.join("other")).unwrap();
    let scope = |url: &str, vault: PathBuf, key_file: &str| {
        let s = Settings {
            url: url.into(),
            vault: vault.to_str().unwrap().into(),
            key_file: key_file.into(),
            projects: vec![7],
        }
        .checked()
        .unwrap();
        let data = json!({"url":s.url,"selected":[7],"checked":NOW,
            "projects":[{"id":7,"name":"Sample"}],"issues":[]});
        fs::write(f.storage().snapshot, data.to_string()).unwrap();
        catalog::read(&s, &f.storage().snapshot).unwrap().scope
    };
    let base = scope("https://example.invalid", f.0.join("vault"), "/a");
    assert_eq!(
        scope("https://example.invalid/", f.0.join("vault/"), "/b"),
        base
    );
    assert_ne!(
        scope("https://other.invalid", f.0.join("vault"), "/a"),
        base
    );
    assert_ne!(
        scope("https://example.invalid", f.0.join("other"), "/a"),
        base
    );
}

#[test]
fn vault_identity_ignores_a_trailing_slash() {
    let f = Fixture::new();
    let s = f.settings();
    let a = Storage::for_vault(Path::new(&s.vault)).unwrap();
    let b = Storage::for_vault(Path::new(&format!("{}/", s.vault))).unwrap();
    assert_eq!(a.snapshot, b.snapshot);
}
