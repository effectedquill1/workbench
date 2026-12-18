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
        let mut calls = 0;
        let result = plan(
            self.settings(),
            self.storage(),
            now,
            "1",
            true,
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
fn vault_identity_ignores_a_trailing_slash() {
    let f = Fixture::new();
    let s = f.settings();
    let a = Storage::for_vault(Path::new(&s.vault)).unwrap();
    let b = Storage::for_vault(Path::new(&format!("{}/", s.vault))).unwrap();
    assert_eq!(a.snapshot, b.snapshot);
}
