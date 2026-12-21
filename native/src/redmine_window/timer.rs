//! Read-only state of the optional `workbench-sync.timer` user unit, for display only.
use std::{
    env,
    io::Read,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(2);
const UNAVAILABLE: &str = "Timer unavailable";

/// A short label for the timer. Blocks for up to about two seconds, so call it only
/// from a background thread. Any problem reads as "Timer unavailable".
pub(super) fn status() -> &'static str {
    show().map_or(UNAVAILABLE, |text| label(&text))
}

/// Asks the user manager for two properties. Changes nothing, starts nothing, and
/// gives up after `TIMEOUT`.
fn show() -> Option<String> {
    let mut command = Command::new("/usr/bin/systemctl");
    command.env_clear();
    // `--user` reaches the running user manager through one of these.
    for key in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    let mut child = command
        .args(["--user", "--no-pager", "--no-ask-password", "show"])
        .args(["--property=LoadState,ActiveState", "workbench-sync.timer"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut bytes = Vec::new();
    let mut stdout = child.stdout.take()?.take(4096);
    stdout.read_to_end(&mut bytes).ok()?;
    String::from_utf8(bytes).ok()
}

/// Maps `systemctl show` output to a label. Keys may come in any order; a missing or
/// repeated key, or a state not listed here, reads as unavailable.
fn label(output: &str) -> &'static str {
    let (mut load, mut active) = (None, None);
    for line in output.lines() {
        let slot = match line.split_once('=') {
            Some(("LoadState", value)) => (&mut load, value),
            Some(("ActiveState", value)) => (&mut active, value),
            _ => continue,
        };
        if slot.0.replace(slot.1).is_some() {
            return UNAVAILABLE;
        }
    }
    match (load, active) {
        (Some("not-found"), Some(_)) => "Timer not installed",
        (Some("masked"), Some(_)) => "Timer off",
        (Some("error" | "bad-setting"), Some(_)) => "Timer failed",
        (Some("loaded"), Some("active")) => "Timer active",
        (Some("loaded"), Some("failed")) => "Timer failed",
        (Some("loaded"), Some("inactive" | "deactivating")) => "Timer off",
        _ => UNAVAILABLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(load: &str, active: &str) -> &'static str {
        label(&format!("LoadState={load}\nActiveState={active}\n"))
    }

    #[test]
    fn labels_follow_load_state_then_active_state() {
        for (load, active, want) in [
            ("loaded", "active", "Timer active"),
            ("loaded", "inactive", "Timer off"),
            ("loaded", "deactivating", "Timer off"),
            ("masked", "inactive", "Timer off"),
            ("not-found", "inactive", "Timer not installed"),
            ("loaded", "failed", "Timer failed"),
            ("bad-setting", "inactive", "Timer failed"),
            ("error", "inactive", "Timer failed"),
            ("loaded", "activating", UNAVAILABLE),
            ("loaded", "maintenance", UNAVAILABLE),
            ("stub", "inactive", UNAVAILABLE),
            ("loaded", "active ", UNAVAILABLE),
            ("Loaded", "Active", UNAVAILABLE),
        ] {
            assert_eq!(show(load, active), want, "{load} {active}");
        }
    }

    #[test]
    fn keys_may_come_in_any_order_but_only_once() {
        let missing = label("ActiveState=inactive\nLoadState=not-found");
        assert_eq!(missing, "Timer not installed");
        let crlf = label("Id=x\r\nActiveState=active\r\nLoadState=loaded\r\n");
        assert_eq!(crlf, "Timer active");
        for output in [
            "",
            "Failed to connect to bus: No medium found\n",
            "LoadState=loaded\n",
            "ActiveState=active\n",
            "LoadState=loaded\nActiveState=active\nActiveState=active\n",
        ] {
            assert_eq!(label(output), UNAVAILABLE, "{output:?}");
        }
    }
}
