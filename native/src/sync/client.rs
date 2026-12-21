//! The importer uses collection GETs. Interactive operations have separate
//! typed routes. Credentials and request bodies travel over a private pipe.
use gtk::glib::{Uri, UriFlags};
use serde_json::Value;
use std::{
    ffi::CString,
    fs::File,
    io::{Read, Write},
    os::{fd::FromRawFd, unix::fs::MetadataExt},
    path::Path,
    process::{Command, Stdio},
};

const MAX_BODY: usize = 8 * 1024 * 1024;
const BAD_URL: &str = "Expected an HTTPS Redmine base URL without credentials, query or fragment";
const BAD_KEY: &str =
    "Use an absolute path to a private API key file you own (mode 0600 or 0400, no symlinks)";
const TRANSPORT: &str = "Redmine HTTPS request failed. Check connectivity and TLS settings";

pub fn endpoint(raw: &str) -> Result<String, &'static str> {
    // Validate the raw spelling before parsing. URI parsers can remove dot
    // segments and whitespace or interpret encoded delimiters differently.
    let base = raw.trim_end_matches('/');
    let rest = base.strip_prefix("https://").ok_or(BAD_URL)?;
    if rest.is_empty()
        || rest.starts_with('/')
        || rest.len() > 2048
        || !rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~/:".contains(&b))
        || rest.split('/').any(|s| matches!(s, "" | "." | ".."))
        || rest.split('/').next().unwrap().ends_with(':')
    {
        return Err(BAD_URL);
    }
    let uri = Uri::parse(base, UriFlags::empty()).map_err(|_| BAD_URL)?;
    if uri.host().is_none_or(|h| h.is_empty()) || uri.port() == 0 {
        return Err(BAD_URL);
    }
    Ok(base.to_owned())
}

pub(super) fn validate_key(key: &str) -> Result<(), &'static str> {
    if key.is_empty() || key.len() > 512 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Use a single API key without spaces or line breaks.");
    }
    Ok(())
}

fn key_file(path: &Path) -> Result<String, &'static str> {
    if !path.is_absolute() {
        return Err(BAD_KEY);
    }
    let name = CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| BAD_KEY)?;
    // SAFETY: open_how is all integer fields. Both pointers remain valid
    // through the syscall and only a successful result becomes an owned fd.
    let file = unsafe {
        let mut how: libc::open_how = std::mem::zeroed();
        how.flags = (libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NONBLOCK | libc::O_NOCTTY) as u64;
        how.resolve = libc::RESOLVE_NO_SYMLINKS;
        let fd = libc::syscall(
            libc::SYS_openat2,
            libc::AT_FDCWD,
            name.as_ptr(),
            &how,
            std::mem::size_of_val(&how),
        );
        if fd < 0 {
            return Err(BAD_KEY);
        }
        File::from_raw_fd(fd as i32)
    };
    let meta = file.metadata().map_err(|_| BAD_KEY)?;
    // SAFETY: geteuid takes no arguments and has no preconditions.
    if !meta.is_file()
        || !matches!(meta.mode() & 0o7777, 0o600 | 0o400)
        || meta.uid() != unsafe { libc::geteuid() }
    {
        return Err(BAD_KEY);
    }
    let mut key = String::new();
    file.take(515)
        .read_to_string(&mut key)
        .map_err(|_| BAD_KEY)?;
    if key.ends_with('\n') {
        key.pop();
        if key.ends_with('\r') {
            key.pop();
        }
    }
    validate_key(&key).map_err(|_| "Invalid API key file contents")?;
    Ok(key)
}

fn page(path: &str) -> bool {
    let Some(("/projects.json" | "/issues.json", query)) = path.split_once('?') else {
        return false;
    };
    query.len() <= 4096
        && query.split('&').all(|pair| {
            let Some((name, val)) = pair.split_once('=') else {
                return false;
            };
            if !matches!(
                name,
                "offset"
                    | "limit"
                    | "project_id"
                    | "subproject_id"
                    | "status_id"
                    | "sort"
                    | "updated_on"
            ) || val.is_empty()
            {
                return false;
            }
            let mut bytes = val.bytes();
            while let Some(b) = bytes.next() {
                if b == b'%' {
                    if !(0..2).all(|_| bytes.next().is_some_and(|c| c.is_ascii_hexdigit())) {
                        return false;
                    }
                } else if !b.is_ascii_alphanumeric() && !b"-_.~:,".contains(&b) {
                    return false;
                }
            }
            true
        })
}

fn transport(url: &str) -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // --disable must be the first option to prevent reading curlrc.
    c.args([
        "--disable",
        "--silent",
        "--globoff",
        "--proto",
        "=https",
        "--max-redirs",
        "0",
    ]);
    c.args([
        "--connect-timeout",
        "8",
        "--max-time",
        "30",
        "--max-filesize",
        &MAX_BODY.to_string(),
    ]);
    c.args(["--write-out", "\n%{http_code}", "--url", url]);
    c
}

fn request(url: &str) -> Command {
    let mut command = transport(url);
    command.args(["--header", "@-"]);
    command
}

pub(super) enum Lookup {
    Account,
    Issue(u64),
    Members(u64, usize),
    Activities,
}

impl Lookup {
    fn path(self) -> String {
        match self {
            Self::Account => "/users/current.json".into(),
            Self::Issue(id) => format!("/issues/{id}.json?include=allowed_statuses"),
            Self::Members(id, offset) => {
                format!("/projects/{id}/memberships.json?limit=100&offset={offset}")
            }
            Self::Activities => "/enumerations/time_entry_activities.json".into(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Destination {
    Issue(u64),
    Time,
}

const UNCERTAIN: &str =
    "Delivery is uncertain. Check Redmine before doing anything else. Workbench will not retry.";
const DENIED: &str = "Redmine denied this change. Check the account and project permissions.";
const INVALID: &str =
    "Redmine rejected this change. Check the workflow and required fields in Redmine.";

fn receipt(target: Destination, bytes: &[u8]) -> Result<String, &'static str> {
    let (body, status) = bytes.split_last_chunk::<4>().ok_or(UNCERTAIN)?;
    match (target, status) {
        (Destination::Issue(_), b"\n204") => Ok("Redmine accepted the issue update.".into()),
        (Destination::Time, b"\n201") => {
            let value: Value = serde_json::from_slice(body).map_err(|_| UNCERTAIN)?;
            let id = value["time_entry"]["id"]
                .as_u64()
                .filter(|id| *id > 0)
                .ok_or(UNCERTAIN)?;
            Ok(format!("Redmine created time entry #{id}."))
        }
        (_, b"\n401" | b"\n403") => Err(DENIED),
        (_, b"\n409" | b"\n422") => Err(INVALID),
        _ => Err(UNCERTAIN),
    }
}

// curl --config reads one quoted argument per line. JSON serialization
// already escapes control characters. Escape quotes and backslashes again
// for the outer curl format, including in the API key.
fn quoted(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn decode(bytes: &[u8]) -> Result<Value, &'static str> {
    let Some((body, status)) = bytes.split_last_chunk::<4>() else {
        return Err(TRANSPORT);
    };
    match status {
        b"\n200" => serde_json::from_slice(body).map_err(|_| "Redmine did not return valid JSON"),
        b"\n401" | b"\n403" => Err("Redmine rejected the key or denied access"),
        b"\n404" => Err("Redmine resource not found. Check the base URL and project IDs"),
        _ => Err("Unexpected Redmine status. Redirects are not followed"),
    }
}

pub struct Client {
    base: String,
    key: String,
}

/// Ephemeral setup proof. Never log, serialize or include it in the snapshot.
#[derive(Clone)]
pub struct VerifiedKey(String);

impl VerifiedKey {
    pub(super) fn check(&self, client: &Client) -> Result<(), &'static str> {
        if self.0 != client.identity().0 {
            return Err("The server or API key changed. Connect again before importing.");
        }
        Ok(())
    }
}

impl Client {
    pub(super) fn identity(&self) -> VerifiedKey {
        // Neither the canonical endpoint nor a validated key can contain NUL.
        let pair = format!("{}\0{}", self.base, self.key);
        VerifiedKey(super::vault::digest(pair.as_bytes()))
    }

    /// Test a proposed credential through the same private pipe as a saved one.
    pub(super) fn candidate(base: &str, key: &str) -> Result<Self, &'static str> {
        validate_key(key)?;
        Ok(Self {
            base: endpoint(base)?,
            key: key.to_owned(),
        })
    }

    pub fn new(base: &str, key_path: &Path) -> Result<Self, &'static str> {
        Ok(Self {
            base: endpoint(base)?,
            key: key_file(key_path)?,
        })
    }

    fn write_header(&self, mut pipe: impl Write) -> std::io::Result<()> {
        writeln!(pipe, "X-Redmine-API-Key: {}", self.key)
    }

    pub fn get(&self, relative: &str) -> Result<Value, &'static str> {
        if !page(relative) {
            return Err("Invalid Redmine page request");
        }
        self.read(relative)
    }

    pub(super) fn lookup(&self, route: Lookup) -> Result<Value, &'static str> {
        self.read(&route.path())
    }

    fn read(&self, relative: &str) -> Result<Value, &'static str> {
        let mut child = request(&format!("{}{relative}", self.base))
            .spawn()
            .map_err(|_| "Could not launch /usr/bin/curl")?;
        let mut buf = Vec::new();
        // Close stdin after the header. Bound stdout independently of curl's
        // handling of oversized responses with no Content-Length.
        let input = self.write_header(child.stdin.take().unwrap());
        let output = child
            .stdout
            .take()
            .unwrap()
            .take((MAX_BODY + 5) as u64)
            .read_to_end(&mut buf);
        if input.is_err() || output.is_err() || buf.len() > MAX_BODY + 4 {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Redmine response exceeded the limit or the transfer failed");
        }
        if !child.wait().is_ok_and(|status| status.success()) {
            return Err(TRANSPORT);
        }
        decode(&buf)
    }

    fn write_request(&self, destination: Destination, body: &Value) -> (Command, String) {
        let (verb, path) = match destination {
            Destination::Issue(id) => ("PUT", format!("/issues/{id}.json")),
            Destination::Time => ("POST", "/time_entries.json".to_owned()),
        };
        let mut command = transport(&format!("{}{path}", self.base));
        command.args(["--request", verb, "--config", "-"]);
        let config = format!(
            "header = \"X-Redmine-API-Key: {}\"\nheader = \"Content-Type: application/json\"\ndata-binary = \"{}\"\n",
            quoted(&self.key),
            quoted(&body.to_string())
        );
        (command, config)
    }

    pub(super) fn deliver(
        &self,
        destination: Destination,
        body: &Value,
    ) -> Result<String, &'static str> {
        let (mut command, config) = self.write_request(destination, body);
        let mut child = command
            .spawn()
            .map_err(|_| "Could not launch /usr/bin/curl")?;
        let sent = child.stdin.take().unwrap().write_all(config.as_bytes());
        let mut response = Vec::new();
        let read = child
            .stdout
            .take()
            .unwrap()
            .take((MAX_BODY + 5) as u64)
            .read_to_end(&mut response);
        if sent.is_err() || read.is_err() || response.len() > MAX_BODY + 4 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(UNCERTAIN);
        }
        if !child.wait().is_ok_and(|status| status.success()) {
            return Err(UNCERTAIN);
        }
        receipt(destination, &response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    };

    #[test]
    fn only_https_with_unambiguous_authority_and_path() {
        let base = "https://example.org:8443/redmine";
        assert_eq!(endpoint(&format!("{base}/")).unwrap(), base);
        for bad in [
            "http://example.org",
            "https:///oops",
            "https://example.org:0",
            "https://example.org:bad",
            "https://example.org:70000",
            "https://example.org:",
            "https://alice:pw@example.org",
            "https://example.org?a=1",
            "https://example.org#x",
            "https://example.org/../x",
            "https://example.org/%2e%2e",
            "https://example.org/{}",
            "https://example.org/[1-8]",
            "https://example.org/\n",
            " https://example.org",
        ] {
            assert!(endpoint(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn page_paths_are_limited_to_collection_queries() {
        assert!(page("/projects.json?limit=100&offset=0"));
        assert!(page(
            "/issues.json?project_id=42&subproject_id=%21%2A&status_id=%2A&sort=id:asc&updated_on=%3E%3D2026-01-01T00%3A00%3A00Z&offset=0&limit=100"
        ));
        for bad in [
            "//example.org",
            "/other.json?limit=1",
            "/issues.json?key=abc",
            "/projects.json?offset=0#x",
            "/issues.json?sort=foo%",
            "/issues.json?sort=\r\n",
        ] {
            assert!(!page(bad));
        }
    }

    #[test]
    fn header_uses_stdin_without_credentials_in_args_or_environment() {
        let c = Client {
            base: "https://example.org".into(),
            key: "dummy-value".into(),
        };
        let cmd = request(&format!("{}/projects.json?limit=100", c.base));
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args[0], "--disable");
        assert!(args.windows(2).any(|a| a == ["--header", "@-"]));
        assert!(
            !args
                .iter()
                .any(|a| a.contains(&c.key) || matches!(*a, "--location" | "--insecure"))
        );
        assert!(cmd.get_envs().next().is_none());
        let mut header = Vec::new();
        c.write_header(&mut header).unwrap();
        assert_eq!(header, b"X-Redmine-API-Key: dummy-value\n");
    }

    #[test]
    fn only_http_200_json_is_returned() {
        assert_eq!(decode(b"{\"ok\":true}\n\n200").unwrap()["ok"], true);
        for response in [
            "private\n200",
            "private\n401",
            "private\n403",
            "private\n404",
            "{}\n302",
            "{}\n500",
            "",
        ] {
            assert!(!decode(response.as_bytes()).unwrap_err().contains("private"));
        }
    }

    #[test]
    fn key_must_be_a_private_regular_single_line_file() {
        let dir = std::env::temp_dir().join(format!("wb-key-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("key");
        fs::write(&path, "dummy-value\r\n").unwrap();
        for mode in [0o600, 0o400] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            assert!(Client::new("https://example.org", &path).is_ok());
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(key_file(&path).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&path, dir.join("link")).unwrap();
        symlink(&dir, dir.join("alias")).unwrap();
        assert!(key_file(&dir.join("link")).is_err());
        assert!(key_file(&dir.join("alias/key")).is_err());
        assert!(key_file(Path::new("relative")).is_err());
        assert!(key_file(&dir).is_err());
        assert!(
            Command::new("mkfifo")
                .arg(dir.join("pipe"))
                .status()
                .unwrap()
                .success()
        );
        assert!(key_file(&dir.join("pipe")).is_err());
        for bad in ["", "bad key", "fake\r\nInjected: value", &"x".repeat(513)] {
            fs::write(&path, bad).unwrap();
            assert!(key_file(&path).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn writes_have_fixed_routes_and_keep_body_and_key_on_stdin() {
        let c = Client {
            base: "https://example.invalid/team".into(),
            key: r#"key\"sample"#.into(),
        };
        let body = serde_json::json!({"issue":{"notes":"private value\nurl = \"file:///not-a-command\"\\ğ"}});
        let (cmd, config) = c.write_request(Destination::Issue(42), &body);
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args[0], "--disable");
        assert!(args.windows(2).any(|a| a == ["--request", "PUT"]));
        assert!(args.contains(&"https://example.invalid/team/issues/42.json"));
        assert!(
            args.iter()
                .all(|s| !s.contains("private") && !s.contains("sample"))
        );
        assert_eq!(config.lines().count(), 3);
        let data = config
            .lines()
            .last()
            .unwrap()
            .strip_prefix("data-binary = ")
            .unwrap();
        assert_eq!(
            serde_json::from_str::<String>(data).unwrap(),
            body.to_string()
        );
        assert!(cmd.get_envs().next().is_none());
    }

    #[test]
    fn only_specific_receipts_count_as_success_and_errors_are_private() {
        assert!(receipt(Destination::Issue(1), b"\n204").is_ok());
        assert!(
            receipt(Destination::Time, b"{\"time_entry\":{\"id\":71}}\n201")
                .unwrap()
                .contains("71")
        );
        for data in [
            "\n204",
            "{}\n201",
            "secret\n404",
            "secret\n500",
            "secret\n302",
            "secret\n200",
            "",
        ] {
            assert_eq!(receipt(Destination::Time, data.as_bytes()), Err(UNCERTAIN));
        }
        assert_eq!(receipt(Destination::Time, b"private\n422"), Err(INVALID));
        assert_eq!(receipt(Destination::Issue(1), b"secret\n403"), Err(DENIED));
    }
}
