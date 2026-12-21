//! Guided setup validates a connection without publishing an import.
use super::{
    Result, Settings, Storage, Value, actions, client, listed_projects, settings_file, store_key,
    vault,
};
use std::path::Path;

pub struct Connection {
    pub account: String,
    pub key_file: String,
    pub projects: Vec<(u64, String)>,
    pub verified: client::VerifiedKey,
}

/// With a new key this is the explicit "Save key and connect" action. Keep
/// the candidate in memory until every project page has been validated.
pub fn connect(s: &Settings, new_key: Option<&str>) -> Result<Connection> {
    let s = s.checked_connection()?;
    let storage = Storage::for_vault(Path::new(&s.vault))?;
    settings_file(&storage.config)?;
    vault::directories(
        storage.snapshot.parent().ok_or(super::SETTINGS_ERROR)?,
        false,
    )?;
    let client = match new_key {
        Some(key) => {
            s.check_key_path(&storage.credential_path(&s.url)?)?;
            client::Client::candidate(&s.url, key)?
        }
        None => s.client()?,
    };
    let account = client.lookup(client::Lookup::Account)?;
    verify(
        &client,
        &account,
        |path| client.get(path),
        || match new_key {
            Some(key) => store_key(&s, key),
            None => Ok(s.key_file.clone()),
        },
    )
}

fn verify(
    client: &client::Client,
    response: &Value,
    mut get: impl FnMut(&str) -> Result<Value>,
    finish: impl FnOnce() -> Result<String>,
) -> Result<Connection> {
    let account = actions::account_label(response)?;
    let projects = listed_projects(&mut get)?;
    if projects.is_empty() {
        return Err("This account has no visible projects. Check project access in Redmine.");
    }
    Ok(Connection {
        account,
        projects,
        key_file: finish()?,
        verified: client.identity(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn candidate() -> client::Client {
        client::Client::candidate("https://redmine.example.invalid/", "demo").unwrap()
    }

    #[test]
    fn invalid_accounts_skip_discovery_and_storage() {
        for user in [
            json!({}),
            json!({"id":0, "login":"demo"}),
            json!({"id":5, "login":"   "}),
            json!({"id":5, "login":"name\nother"}),
        ] {
            assert!(
                verify(
                    &candidate(),
                    &json!({"user":user}),
                    |_| panic!("project request"),
                    || panic!("key saved")
                )
                .is_err()
            );
        }
    }

    #[test]
    fn failed_discovery_never_stores_the_candidate() {
        let account = json!({"user":{"id":5,"login":"demo"}});
        for total in [0, 2] {
            let result = verify(
                &candidate(),
                &account,
                |path| {
                    if !path.ends_with("offset=0") {
                        return Err("Interrupted");
                    }
                    let projects = if total == 0 {
                        json!([])
                    } else {
                        json!([{"id":7,"name":"Demo"}])
                    };
                    Ok(json!({"projects":projects,"offset":0,"limit":1,"total_count":total}))
                },
                || panic!("key saved"),
            );
            assert!(result.is_err());
        }
    }

    #[test]
    fn setup_returns_verified_identity_and_sorted_projects() {
        let account = json!({"user":{"id":5,"login":"demo"}});
        let connected = verify(
            &candidate(),
            &account,
            |path| {
                let (offset, id, name) = if path.ends_with("offset=0") {
                    (0, 1, "Tools")
                } else {
                    (1, 2, "atlas")
                };
                Ok(json!({
                    "projects": [{"id": id, "name": name}],
                    "offset": offset, "limit": 1, "total_count": 2
                }))
            },
            || Ok("/private/key".into()),
        )
        .unwrap();
        assert_eq!(connected.account, "demo  ·  #5");
        assert_eq!(connected.key_file, "/private/key");
        assert!(connected.verified.check(&candidate()).is_ok());
        assert_eq!(
            connected.projects,
            [(2, "atlas".into()), (1, "Tools".into())]
        );
    }

    #[test]
    fn verified_identity_binds_both_server_and_key() {
        let verified = candidate().identity();
        let same = client::Client::candidate("https://redmine.example.invalid", "demo").unwrap();
        verified.check(&same).unwrap();
        for (url, key) in [
            ("https://other.example.invalid", "demo"),
            ("https://redmine.example.invalid/team", "demo"),
            ("https://redmine.example.invalid", "other"),
        ] {
            let client = client::Client::candidate(url, key).unwrap();
            assert!(verified.check(&client).is_err());
        }
    }

    #[test]
    fn changed_key_prevents_publication_of_a_reviewed_plan() {
        use super::super::{Plan, apply, check_credential};
        use std::{
            fs,
            os::unix::fs::{DirBuilderExt, PermissionsExt},
        };

        let root = std::env::temp_dir().join(format!("wb-setup-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let vault = root.join("vault");
        fs::create_dir(&vault).unwrap();
        let target = vault.join("example.md");
        let key = root.join("key");
        fs::write(&key, "demo").unwrap();
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
        let settings = Settings {
            url: "https://redmine.example.invalid".into(),
            key_file: key.to_str().unwrap().into(),
            vault: vault.to_str().unwrap().into(),
            projects: vec![7],
        };
        check_credential(&settings).unwrap();
        let verified = candidate().identity();
        verified.check(&settings.client().unwrap()).unwrap();
        let plan = Plan {
            vault,
            files: vec![vault::Change {
                path: target.clone(),
                before: None,
                bytes: b"note".to_vec(),
            }],
            verified: Some((settings, verified)),
            summary: String::new(),
            created: vec![],
            updated: vec![],
            blocked: false,
        };
        fs::write(&key, "rotated").unwrap();
        assert!(apply(plan).unwrap_err().contains("Connect again"));
        assert!(!target.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn setup_checks_paths_and_key_format_before_discovery() {
        let url = "https://redmine.example.invalid";
        for key in ["", "has space", "two\nlines", &"x".repeat(513)] {
            assert!(client::Client::candidate(url, key).is_err());
        }
        assert!(client::Client::candidate("http://example.invalid", "demo").is_err());
        let settings = Settings {
            url: url.into(),
            vault: "relative".into(),
            ..Settings::default()
        };
        assert!(settings.checked_connection().is_err());
    }
}
