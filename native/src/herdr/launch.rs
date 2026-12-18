//! Explicit, one-shot launch. No pane input, existing tab IDs or shell commands.
use super::{PaneInfo, Request, Selection, UnixStream, discover, exchange, inventory};
use crate::tools::{Tool, checked_folder};
use serde_json::{Value, json};
use std::{env, os::unix::fs::PermissionsExt, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Folder,
    Unavailable,
    Changed,
    Unverified,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Self::Folder => "Choose an existing local folder using its full path.",
            Self::Unavailable => {
                "Tool unavailable. Check the Workbench PATH or choose another tool."
            }
            Self::Changed => "Workspace changed or offline. Reconnect and choose it again.",
            Self::Unverified => "Could not verify the new tab. Check Herdr before starting again.",
        }
    }
}

fn executable(tool: Tool) -> Option<String> {
    // Resolve only from absolute PATH entries, never from the chosen project.
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(tool.executable()))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })?
        .into_os_string()
        .into_string()
        .ok()
}

fn payload(workspace: &str, tool: Tool, program: &str, folder: &str) -> Value {
    // Herdr 0.9.1 creates a new tab when tab_id is absent. command is argv.
    json!({"id":"wb","method":"layout.apply","params":{
        "workspace_id":workspace, "tab_label":tool.label(), "focus":false,
        "root":{"type":"pane","cwd":folder,"command":[program]}
    }})
}

fn contains_anchor(panes: &[PaneInfo], anchor: &PaneInfo) -> bool {
    anchor.target.terminal.is_some()
        && panes.iter().any(|p| {
            p.target == anchor.target
                && p.workspace_id == anchor.workspace_id
                && p.tab_id == anchor.tab_id
        })
}

// layout.apply does not return a terminal ID. Pin it from a new snapshot of
// the same workspace, and only follow a genuinely new tab, pane and terminal.
fn verify(
    before: &[PaneInfo],
    after: &[PaneInfo],
    anchor: &PaneInfo,
    request: &Value,
    reply: &Value,
) -> Option<Selection> {
    let layout = &reply["layout"];
    let root = &layout["root"];
    let expected = &request["params"]["root"];
    let tab = layout["tab_id"].as_str()?;
    let pane = root["pane_id"].as_str()?;
    if reply["type"] != "layout_apply"
        || layout["workspace_id"] != anchor.workspace_id
        || layout["focused_pane_id"] != pane
        || root["type"] != "pane"
        || root["cwd"] != expected["cwd"]
        || root["command"] != expected["command"]
        || !contains_anchor(after, anchor)
    {
        return None;
    }
    let mut candidates = after.iter().filter(|p| p.target.id == pane);
    let new = candidates.next()?;
    if candidates.next().is_some()
        || new.workspace_id != anchor.workspace_id
        || new.tab_id != tab
        || new.target.terminal.is_none()
        || before.iter().any(|p| {
            p.tab_id == tab || p.target.id == pane || p.target.terminal == new.target.terminal
        })
    {
        return None;
    }
    Some(new.target.clone())
}

fn send_once(stream: UnixStream, request: &Value) -> Result<Value, Failure> {
    // The process may exist even if the reply is lost. Never retry a launch.
    exchange(stream, request).map_err(|_| Failure::Unverified)
}

pub fn start(
    session: &str,
    anchor: &PaneInfo,
    tool: Tool,
    path: &Path,
) -> Result<Selection, Failure> {
    let folder = checked_folder(path).ok_or(Failure::Folder)?;
    let program = executable(tool).ok_or(Failure::Unavailable)?;
    let socket = discover(session).map_err(|_| Failure::Changed)?;
    let snapshot = || {
        Request::Inventory
            .send(&socket)
            .and_then(|value| inventory(&value))
    };
    // Open the launch connection first. A replacement server binding the
    // socket path after preflight cannot receive the pending launch.
    let stream = UnixStream::connect(&socket).map_err(|_| Failure::Changed)?;
    let before = snapshot().map_err(|_| Failure::Changed)?;
    if !contains_anchor(&before, anchor) {
        return Err(Failure::Changed);
    }
    let request = payload(&anchor.workspace_id, tool, &program, &folder);
    let reply = send_once(stream, &request)?;
    let after = snapshot().map_err(|_| Failure::Unverified)?;
    verify(&before, &after, anchor, &request, &reply).ok_or(Failure::Unverified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        herdr::{Client, PROTOCOL},
        tools::TOOLS,
    };

    #[test]
    fn only_new_background_tabs_and_single_argument_vectors() {
        let schema: Value =
            serde_json::from_str(include_str!("../../schema/herdr-0.9.1-launch.json")).unwrap();
        assert_eq!(schema["protocol"], PROTOCOL);
        let request = &schema["schemas"]["request"];
        let folder = "/tmp/İş $(echo example)";
        for tool in TOOLS {
            let program = format!("/opt/My Tools/{}", tool.executable());
            let msg = payload("w1", tool, &program, folder);
            assert_eq!(
                msg["method"],
                request["oneOf"][0]["properties"]["method"]["const"]
            );
            let params = &msg["params"];
            assert_eq!(
                params,
                &json!({"workspace_id":"w1","focus":false,"tab_label":tool.label(),
                "root":{"type":"pane","cwd":folder,"command":[program]}})
            );
            for (object, spec) in [
                (params, &request["$defs"]["LayoutApplyParams"]),
                (&params["root"], &request["$defs"]["LayoutNode"]["oneOf"][0]),
            ] {
                for key in object.as_object().unwrap().keys() {
                    assert!(spec["properties"].get(key).is_some());
                }
            }
        }
    }

    #[test]
    fn lost_reply_leaves_the_launch_unverified() {
        use std::io::{BufRead, BufReader};
        let (stream, peer) = UnixStream::pair().unwrap();
        let request = payload("w", Tool::Fish, "/usr/bin/fish", "/tmp");
        let worker = std::thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(peer).read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap()
        });
        assert_eq!(send_once(stream, &request), Err(Failure::Unverified));
        assert_eq!(worker.join().unwrap(), request);
    }

    #[test]
    fn only_pin_a_new_terminal_in_the_requested_workspace() {
        let pane = |id: &str| PaneInfo {
            target: Selection {
                id: id.into(),
                terminal: Some(format!("term-{id}")),
            },
            workspace_id: "w".into(),
            tab_id: format!("tab-{id}"),
            tab: "name".into(),
            workspace: "ws".into(),
            agent: "Terminal".into(),
            status: "unknown".into(),
        };
        let before = [pane("a")];
        let request = payload("w", Tool::Fish, "/usr/bin/fish", "/tmp");
        let reply = json!({"type":"layout_apply","layout":{"workspace_id":"w","tab_id":"tab-b",
            "focused_pane_id":"b","root":{"pane_id":"b","type":"pane","cwd":"/tmp","command":["/usr/bin/fish"]}}});
        let check =
            |after: &[PaneInfo], reply: &Value| verify(&before, after, &before[0], &request, reply);
        let good = [pane("a"), pane("b")];
        assert_eq!(check(&good, &reply), Some(pane("b").target));
        assert!(check(&[pane("b")], &reply).is_none());
        assert!(check(&[pane("a"), pane("b"), pane("b")], &reply).is_none());
        let mut changed = good.clone();
        changed[1].target.terminal = pane("a").target.terminal;
        assert!(check(&changed, &reply).is_none());
        let mut changed = good.clone();
        changed[0].target.terminal = Some("replacement".into());
        assert!(check(&changed, &reply).is_none());
        for field in ["workspace_id", "tab_id", "focused_pane_id", "root"] {
            let mut bad = reply.clone();
            bad["layout"][field] = json!("other");
            assert!(check(&good, &bad).is_none());
        }
    }

    #[test]
    #[ignore = "requires native/tests/herdr-launch.sh and its isolated server"]
    fn private_herdr_launch() {
        let session = env::var("WB_FIXTURE_SESSION").unwrap();
        let folder = env::var("WB_FIXTURE_FOLDER").unwrap();
        let workspace = env::var("WB_FIXTURE_WORKSPACE").unwrap();
        assert!(session.starts_with("wb-"));
        assert!(Path::new(&folder).starts_with(env::var("HOME").unwrap()));
        assert!(
            Path::new(&executable(Tool::Claude).unwrap()).starts_with(env::var("HOME").unwrap())
        );
        let mut client = Client::new(session.clone(), None);
        let initial = client.poll().unwrap();
        assert_eq!(initial.panes.len(), 1);
        let anchor = &initial.panes[0];
        assert_eq!(anchor.workspace_id, workspace);
        let mut stale = anchor.clone();
        stale.target.terminal = Some("reused".into());
        assert_eq!(
            start(&session, &stale, Tool::Claude, Path::new(&folder)),
            Err(Failure::Changed)
        );
        let target = start(&session, anchor, Tool::Claude, Path::new(&folder)).unwrap();
        assert!(target.terminal.is_some());
        client.target = Some(target);
        assert!(client.poll().unwrap().screen.unwrap().is_some());
    }
}
