//! Read-only polling client for Herdr 0.9.1. Launches and control streams live in separate modules.
pub mod control;
pub mod launch;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const PROTOCOL: u64 = 22;
const LIMIT: u64 = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_millis(1200);
type Result<T> = std::result::Result<T, Problem>;

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    MissingCli,
    Disconnected,
    Version,
    Invalid,
    MissingPane,
    Replaced,
    Truncated,
}

impl Problem {
    pub fn message(&self) -> &'static str {
        match self {
            Self::MissingCli => "Herdr unavailable · Check PATH",
            Self::Disconnected => "Disconnected · Retrying",
            Self::Version => "Incompatible Herdr · Requires protocol 22",
            Self::Invalid => "Invalid Herdr response · Retrying",
            Self::MissingPane => "Pane unavailable · Waiting",
            Self::Replaced => "Terminal changed · Select a pane again",
            Self::Truncated => "Incomplete screen · Retrying",
        }
    }
}

impl From<std::io::Error> for Problem {
    fn from(_: std::io::Error) -> Self {
        Self::Disconnected
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Selection {
    pub id: String,
    // None is permitted only for an explicit CLI request, until its first match.
    pub terminal: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PaneInfo {
    pub target: Selection,
    pub tab: String,
    pub agent: String,
    pub status: String,
    pub workspace_id: String,
    pub workspace: String,
    tab_id: String,
}

#[derive(PartialEq, Eq, Debug)]
pub struct Frame {
    pub text: String,
    pub cols: i64,
    pub rows: i64,
}

pub struct Update {
    pub panes: Vec<PaneInfo>,
    pub screen: Result<Option<Frame>>,
}

#[derive(Clone)]
pub struct Client {
    socket: Option<PathBuf>,
    pub session: String,
    pub target: Option<Selection>,
}

// Use Herdr's own session resolution. The status command does not start a server.
fn discover(name: &str) -> Result<PathBuf> {
    if !crate::cli::valid_session(name) {
        return Err(Problem::Invalid);
    }
    let mut child = Command::new("herdr")
        .args(["--session", name, "status", "server", "--json"])
        .env_remove("HERDR_SOCKET_PATH")
        .env_remove("HERDR_CLIENT_SOCKET_PATH")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Problem::MissingCli)?;
    let deadline = Instant::now() + TIMEOUT;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Problem::Disconnected);
        }
        thread::sleep(Duration::from_millis(15));
    }
    let mut bytes = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(65536)
        .read_to_end(&mut bytes)?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| Problem::Disconnected)?;
    if v["running"] != true {
        return Err(Problem::Disconnected);
    }
    if v["protocol"] != PROTOCOL || v["compatible"] != true || v["endpoint_compatible"] != true {
        return Err(Problem::Version);
    }
    let socket = PathBuf::from(field(&v, "socket")?);
    if !socket.is_absolute() || v["session"].as_str().unwrap_or("default") != name {
        return Err(Problem::Invalid);
    }
    Ok(socket)
}

enum Request<'a> {
    Inventory,
    Read(&'a str),
    Identity(&'a str),
}

impl Request<'_> {
    fn payload(&self) -> Value {
        let (method, params) = match self {
            Self::Inventory => ("session.snapshot", json!({})),
            Self::Read(id) => (
                "pane.read",
                json!({"pane_id":id,"source":"visible","format":"text","strip_ansi":true}),
            ),
            Self::Identity(id) => ("pane.get", json!({"pane_id":id})),
        };
        json!({"id":"wb","method":method,"params":params})
    }

    fn send(&self, socket: &Path) -> Result<Value> {
        let mut result = exchange(UnixStream::connect(socket)?, &self.payload())?;
        let (tag, key) = match self {
            Self::Inventory => ("session_snapshot", "snapshot"),
            Self::Read(_) => ("pane_read", "read"),
            Self::Identity(_) => ("pane_info", "pane"),
        };
        if result["type"] != tag || !result[key].is_object() {
            return Err(Problem::Invalid);
        }
        Ok(result[key].take())
    }
}

// Transport only. The polling client and launcher each build their own requests.
fn exchange(mut stream: UnixStream, payload: &Value) -> Result<Value> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    writeln!(stream, "{}", payload)?;
    let mut bytes = Vec::new();
    BufReader::new(stream.take(LIMIT)).read_until(b'\n', &mut bytes)?;
    if bytes.last() != Some(&b'\n') {
        return Err(Problem::Disconnected);
    }
    let mut reply: Value = serde_json::from_slice(&bytes).map_err(|_| Problem::Invalid)?;
    if reply["id"] != "wb" || !reply["error"].is_null() {
        return Err(Problem::Disconnected);
    }
    Ok(reply["result"].take())
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty() && !s.contains(char::is_control))
        .ok_or(Problem::Invalid)
}

fn inventory(snapshot: &Value) -> Result<Vec<PaneInfo>> {
    if snapshot["protocol"] != PROTOCOL {
        return Err(Problem::Version);
    }
    let tabs = snapshot["tabs"].as_array().ok_or(Problem::Invalid)?;
    snapshot["panes"]
        .as_array()
        .ok_or(Problem::Invalid)?
        .iter()
        .map(|pane| {
            let tab_id = field(pane, "tab_id")?;
            let workspace_id = field(pane, "workspace_id")?;
            let tab = tabs
                .iter()
                .find(|t| t["tab_id"] == tab_id && t["workspace_id"] == workspace_id)
                .and_then(|t| field(t, "label").ok())
                .unwrap_or(tab_id);
            Ok(PaneInfo {
                target: Selection {
                    id: field(pane, "pane_id")?.into(),
                    terminal: Some(field(pane, "terminal_id")?.into()),
                },
                workspace_id: workspace_id.into(),
                workspace: snapshot["workspaces"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|w| w["workspace_id"] == workspace_id)
                    .and_then(|w| field(w, "label").ok())
                    .unwrap_or(workspace_id)
                    .into(),
                tab_id: tab_id.into(),
                tab: if tab.bytes().all(|c| c.is_ascii_digit()) {
                    format!("Tab {tab}")
                } else {
                    tab.into()
                },
                agent: field(pane, "agent").unwrap_or("Terminal").into(),
                status: field(pane, "agent_status").unwrap_or("unknown").into(),
            })
        })
        .collect()
}

// Only Workbench's own cursor/clear codes may reach VTE. Herdr already strips
// ANSI, but C0, C1 and DEL arriving in text must never become terminal actions.
fn plain_screen(input: &str) -> String {
    input
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect::<String>()
        .replace('\n', "\r\n")
}

fn read_frame(socket: &Path, snapshot: &Value, pane: &PaneInfo) -> Result<Frame> {
    let id = &pane.target.id;
    let read = Request::Read(id).send(socket)?;
    // pane.read has no terminal_id. Bracket it with the inventory and a second
    // identity read so a recycled pane cannot silently replace the selection.
    let after = Request::Identity(id).send(socket)?;
    for item in [&read, &after] {
        if item["pane_id"] != *id
            || item["workspace_id"] != pane.workspace_id
            || item["tab_id"] != pane.tab_id
        {
            return Err(Problem::Replaced);
        }
    }
    if after["terminal_id"].as_str() != pane.target.terminal.as_deref() {
        return Err(Problem::Replaced);
    }
    if read["source"] != "visible" || read["format"] != "text" || read["truncated"] != false {
        return Err(Problem::Truncated);
    }
    let text = plain_screen(read["text"].as_str().ok_or(Problem::Invalid)?);
    let rect = snapshot["layouts"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|layout| layout["panes"].as_array().into_iter().flatten())
        .find(|p| p["pane_id"] == *id)
        .map(|p| &p["rect"])
        .unwrap_or(&Value::Null);
    let cols = rect["width"].as_i64().unwrap_or(80).max(
        text.lines()
            .map(|s| s.chars().count() as i64)
            .max()
            .unwrap_or(0),
    );
    let rows = rect["height"]
        .as_i64()
        .unwrap_or(24)
        .max(text.lines().count() as i64);
    if cols > 640 || rows > 300 {
        return Err(Problem::Truncated);
    }
    Ok(Frame {
        text,
        cols: cols.max(2),
        rows: rows.max(2),
    })
}

impl Client {
    pub fn new(session: String, target: Option<Selection>) -> Self {
        Self {
            session,
            target,
            socket: None,
        }
    }

    pub fn poll(&mut self) -> Result<Update> {
        let result = self.fetch();
        if result.is_err() {
            self.socket = None;
        }
        result
    }

    fn fetch(&mut self) -> Result<Update> {
        if self.socket.is_none() {
            self.socket = Some(discover(&self.session)?);
        }
        let socket = self.socket.as_ref().unwrap();
        let snapshot = Request::Inventory.send(socket)?;
        let panes = inventory(&snapshot)?;
        let screen = self
            .target
            .as_mut()
            .map(|target| {
                let pane = panes
                    .iter()
                    .find(|p| p.target.id == target.id)
                    .ok_or(Problem::MissingPane)?;
                if target.terminal.is_none() {
                    target.terminal.clone_from(&pane.target.terminal);
                }
                if *target != pane.target {
                    return Err(Problem::Replaced);
                }
                read_frame(socket, &snapshot, pane)
            })
            .transpose();
        Ok(Update { panes, screen })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::net::UnixListener,
        sync::atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn requests_match_the_checked_in_protocol() {
        let schema: Value =
            serde_json::from_str(include_str!("../schema/herdr-0.9.1-observe.json")).unwrap();
        assert_eq!(schema["protocol"], PROTOCOL);
        let methods = schema["schemas"]["request"]["oneOf"].as_array().unwrap();
        assert_eq!(methods.len(), 3);
        for request in [
            Request::Inventory,
            Request::Read("p"),
            Request::Identity("p"),
        ] {
            let sent = request.payload();
            let props = &methods
                .iter()
                .find(|m| m["properties"]["method"]["const"] == sent["method"])
                .unwrap()["properties"];
            let reference = props["params"]["$ref"].as_str().unwrap();
            let params = schema.pointer(&reference[1..]).unwrap();
            for key in sent["params"].as_object().unwrap().keys() {
                assert!(params["properties"].get(key).is_some());
            }
            for key in params["required"].as_array().into_iter().flatten() {
                assert!(sent["params"].get(key.as_str().unwrap()).is_some());
            }
        }
    }

    #[test]
    fn controls_are_never_forwarded_to_vte() {
        let text = plain_screen("ğİ \x1b]52;c;x\x07\u{9b}2J\r\nhello\0\x7f\t");
        assert_eq!(text, "ğİ ]52;c;x2J\r\nhello");
        assert!(!text.replace("\r\n", "").contains(char::is_control));
    }

    fn pane(terminal: &str) -> Value {
        json!({"pane_id":"p","terminal_id":terminal,"tab_id":"t","workspace_id":"w",
            "agent":"codex","agent_status":"working"})
    }

    fn snapshot(terminal: &str) -> Value {
        json!({"type":"session_snapshot","snapshot":{
            "protocol":PROTOCOL,"panes":[pane(terminal)],"tabs":[{"tab_id":"t","workspace_id":"w","label":"Demo"}],
            "layouts":[{"panes":[{"pane_id":"p","rect":{"width":98,"height":36}}]}]
        }})
    }

    fn screen() -> Value {
        json!({"type":"pane_read","read":{"pane_id":"p","workspace_id":"w","tab_id":"t","source":"visible",
            "format":"text","text":"ok\nready","truncated":false}})
    }

    // Script a private socket. Any extra request (including an input or resize)
    // or unexpected parameter fails the test. No running Herdr is needed.
    fn replay(client: &mut Client, steps: Vec<(Request<'static>, Value)>) -> Result<Update> {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "wb-observe-{}-{}.sock",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let socket = UnixListener::bind(&path).unwrap();
        socket.set_nonblocking(true).unwrap();
        client.socket = Some(path.clone());
        let worker = thread::spawn(move || {
            for (expected, reply) in steps {
                let deadline = Instant::now() + Duration::from_secs(3);
                let mut stream = loop {
                    match socket.accept() {
                        Ok((stream, _)) => break stream,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && Instant::now() < deadline =>
                        {
                            thread::sleep(Duration::from_millis(2))
                        }
                        _ => panic!("Expected a request"),
                    }
                };
                stream.set_read_timeout(Some(TIMEOUT)).unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                assert_eq!(
                    serde_json::from_str::<Value>(&request).unwrap(),
                    expected.payload()
                );
                writeln!(stream, "{}", json!({"id":"wb","result":reply})).unwrap();
            }
        });
        let result = client.poll();
        worker.join().unwrap();
        fs::remove_file(path).unwrap();
        result
    }

    fn selected() -> Client {
        Client::new(
            "test".into(),
            Some(Selection {
                id: "p".into(),
                terminal: None,
            }),
        )
    }

    #[test]
    fn missing_status_does_not_turn_into_an_idle_or_blocked_agent() {
        let mut data = snapshot("a");
        let snap = &mut data["snapshot"];
        snap["panes"][0]["agent_status"] = Value::Null;
        snap["workspaces"] = json!([{"workspace_id":"w","label":"Campus"}]);
        let panes = inventory(snap).unwrap();
        assert_eq!(panes[0].status, "unknown");
        assert_eq!(panes[0].workspace, "Campus");
    }

    #[test]
    fn no_selection_only_reads_metadata() {
        let mut client = Client::new("test".into(), None);
        let data = replay(&mut client, vec![(Request::Inventory, snapshot("a"))]).unwrap();
        assert_eq!(data.panes[0].tab, "Demo");
        assert_eq!(data.panes[0].status, "working");
        assert_eq!(data.screen, Ok(None));
    }

    #[test]
    fn disconnect_retains_identity_until_explicit_reselection() {
        let mut client = selected();
        let first = replay(
            &mut client,
            vec![
                (Request::Inventory, snapshot("a")),
                (Request::Read("p"), screen()),
                (
                    Request::Identity("p"),
                    json!({"type":"pane_info","pane":pane("a")}),
                ),
            ],
        )
        .unwrap();
        assert_eq!(
            first.screen,
            Ok(Some(Frame {
                text: "ok\r\nready".into(),
                cols: 98,
                rows: 36
            }))
        );
        assert!(matches!(client.poll(), Err(Problem::Disconnected)));
        let changed = replay(&mut client, vec![(Request::Inventory, snapshot("b"))]).unwrap();
        assert_eq!(changed.screen, Err(Problem::Replaced));
        assert_eq!(client.target.unwrap().terminal.as_deref(), Some("a"));
    }

    #[test]
    fn recycled_terminal_between_inventory_and_read_discards_the_frame() {
        let mut client = selected();
        let update = replay(
            &mut client,
            vec![
                (Request::Inventory, snapshot("a")),
                (Request::Read("p"), screen()),
                (
                    Request::Identity("p"),
                    json!({"type":"pane_info","pane":pane("b")}),
                ),
            ],
        )
        .unwrap();
        assert_eq!(update.screen, Err(Problem::Replaced));
        assert_eq!(client.target.unwrap().terminal.as_deref(), Some("a"));
    }

    #[test]
    fn reject_protocol_mismatch_before_any_screen_read() {
        let mut server = snapshot("a");
        server["snapshot"]["protocol"] = json!(PROTOCOL + 1);
        assert!(matches!(
            replay(&mut selected(), vec![(Request::Inventory, server)]),
            Err(Problem::Version)
        ));
    }
}
