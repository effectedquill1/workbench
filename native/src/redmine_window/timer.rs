//! The optional `workbench-sync.timer` user unit. Reading its state changes nothing;
//! `set_enabled` enables or disables it only when the caller asks.
use std::{
    env,
    io::Read,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(2);
const CHANGE_TIMEOUT: Duration = Duration::from_secs(10);
const UNAVAILABLE: &str = "Timer unavailable";
const RUNNING: &str = "Timer running · Autostart off";
const STOPPED: &str = "Timer stopped · Autostart on";
const REFUSED: &str = "The timer cannot be changed from its current state.";
const UNCONFIRMED: &str = "The timer did not change as asked. Check its state again.";
const SYSTEMCTL: &str = "/usr/bin/systemctl";
const BASE: &[&str] = &["--user", "--no-pager", "--no-ask-password"];
const UNIT: &str = "workbench-sync.timer";
const STATUS: &[&str] = &["show", "--property=LoadState,ActiveState"];
const INSPECT: &[&str] = &["show", "--property=LoadState,ActiveState,UnitFileState"];
const ENABLE: &[&str] = &["enable", "--now"];
const DISABLE: &[&str] = &["disable", "--now"];

/// A short label for the timer. Blocks for up to about two seconds, so call it only
/// from a background thread. Any problem reads as "Timer unavailable".
pub(super) fn status() -> &'static str {
    show().map_or(UNAVAILABLE, |text| label(&text))
}

/// The timer's label and the changes the caller may offer from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct State {
    pub label: &'static str,
    pub can_enable: bool,
    pub can_disable: bool,
}

/// Reads the timer with its enablement. Blocks for up to about two seconds.
pub(super) fn inspect() -> State {
    state(&run(INSPECT, TIMEOUT).unwrap_or_default())
}

/// Enables and starts, or disables and stops, the timer when its state allows it, then
/// reads it again. Ok only when that fresh read shows the change; an Err does not mean
/// nothing changed. Blocks for up to about fourteen seconds: worker threads only.
pub(super) fn set_enabled(enable: bool) -> Result<State, &'static str> {
    let change = if enable { ENABLE } else { DISABLE };
    apply(enable, inspect, || {
        run(change, CHANGE_TIMEOUT);
    })
}

/// The decision behind `set_enabled`, with reading and acting passed in. The verdict
/// comes from the second read, never from systemctl's exit code: a killed client does
/// not cancel the manager's work.
fn apply(
    enable: bool,
    mut read: impl FnMut() -> State,
    act: impl FnOnce(),
) -> Result<State, &'static str> {
    let reached = |s: &State| s.can_enable != enable && s.can_disable == enable;
    let now = read();
    if reached(&now) {
        return Ok(now);
    }
    if !((enable && now.can_enable) || (!enable && now.can_disable)) {
        return Err(REFUSED);
    }
    act();
    let after = read();
    reached(&after).then_some(after).ok_or(UNCONFIRMED)
}

/// Asks the user manager for two properties. Changes nothing, starts nothing, and
/// gives up after `TIMEOUT`.
fn show() -> Option<String> {
    run(STATUS, TIMEOUT)
}

/// `/usr/bin/systemctl --user --no-pager --no-ask-password <tail> workbench-sync.timer`
/// with no input and an empty environment.
fn command(tail: &[&str]) -> Command {
    let mut command = Command::new(SYSTEMCTL);
    command.env_clear().args(BASE).args(tail).arg(UNIT);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

/// What systemctl printed, or `None` if it could not start, printed something that is
/// not text, or ran past `limit` (then it is killed).
fn run(tail: &[&str], limit: Duration) -> Option<String> {
    let mut command = command(tail);
    // `--user` reaches the running user manager through one of these.
    for key in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + limit;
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

/// The `label` plus the allowed changes. Only a loaded timer that is plainly enabled
/// or disabled, and active, inactive or failed, may change; everything else is shown
/// but left alone.
fn state(output: &str) -> State {
    let mut state = State {
        label: label(output),
        can_enable: false,
        can_disable: false,
    };
    let one = |key| value(output, key);
    let (on, active) = match (one("LoadState"), one("ActiveState"), one("UnitFileState")) {
        (
            Some("loaded"),
            Some(active @ ("active" | "inactive" | "failed")),
            Some(file @ ("enabled" | "disabled")),
        ) => (file == "enabled", active),
        _ => return state,
    };
    let running = active == "active";
    (state.can_enable, state.can_disable) = (!(on && running), on || running);
    match (on, active) {
        (false, "active") => state.label = RUNNING,
        (true, "inactive") => state.label = STOPPED,
        _ => {}
    }
    state
}

/// The value of a key that appears exactly once.
fn value<'a>(output: &'a str, key: &str) -> Option<&'a str> {
    let mut found = output
        .lines()
        .filter_map(|line| line.strip_prefix(key)?.strip_prefix('='));
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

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

    #[test]
    fn every_command_is_fixed() {
        let base = "--user --no-pager --no-ask-password";
        for (tail, want) in [
            (STATUS, "show --property=LoadState,ActiveState"),
            (
                INSPECT,
                "show --property=LoadState,ActiveState,UnitFileState",
            ),
            (ENABLE, "enable --now"),
            (DISABLE, "disable --now"),
        ] {
            let command = command(tail);
            let args: Vec<_> = command.get_args().map(|a| a.to_str().unwrap()).collect();
            assert_eq!(command.get_program(), "/usr/bin/systemctl");
            assert_eq!(
                args.join(" "),
                format!("{base} {want} workbench-sync.timer")
            );
        }
    }

    fn inspected(load: &str, active: &str, file: &str) -> State {
        state(&format!(
            "LoadState={load}\nActiveState={active}\nUnitFileState={file}\n"
        ))
    }

    fn can(state: State) -> String {
        [(state.can_enable, "E"), (state.can_disable, "D")]
            .iter()
            .filter_map(|&(on, flag)| on.then_some(flag))
            .collect()
    }

    #[test]
    fn only_plainly_enabled_or_disabled_timers_can_change() {
        for (load, active, file, label, flags) in [
            ("loaded", "active", "enabled", "Timer active", "D"),
            ("loaded", "inactive", "disabled", "Timer off", "E"),
            ("loaded", "active", "disabled", RUNNING, "ED"),
            ("loaded", "inactive", "enabled", STOPPED, "ED"),
            ("loaded", "failed", "enabled", "Timer failed", "ED"),
            ("loaded", "failed", "disabled", "Timer failed", "E"),
            ("loaded", "active", "static", "Timer active", ""),
            ("loaded", "inactive", "linked", "Timer off", ""),
            ("loaded", "inactive", "", "Timer off", ""),
            ("loaded", "activating", "enabled", UNAVAILABLE, ""),
            ("not-found", "inactive", "", "Timer not installed", ""),
            ("masked", "inactive", "masked", "Timer off", ""),
            ("bad-setting", "inactive", "disabled", "Timer failed", ""),
        ] {
            let got = inspected(load, active, file);
            assert_eq!(
                (got.label, can(got).as_str()),
                (label, flags),
                "{load} {active} {file}"
            );
        }
        let twice = "LoadState=loaded\nActiveState=inactive\nUnitFileState=disabled\n".repeat(2);
        let no_file = state("LoadState=loaded\nActiveState=inactive\n");
        assert_eq!(
            (state(&twice).label, can(state(&twice))),
            (UNAVAILABLE, "".into())
        );
        assert_eq!((no_file.label, can(no_file)), ("Timer off", "".into()));
        assert_eq!((state("").label, can(state(""))), (UNAVAILABLE, "".into()));
    }

    #[test]
    fn a_change_counts_only_when_the_fresh_read_shows_it() {
        let on = inspected("loaded", "active", "enabled");
        let off = inspected("loaded", "inactive", "disabled");
        let mixed = inspected("loaded", "active", "disabled");
        let missing = inspected("not-found", "inactive", "");
        let gone = state("");
        let attempt = |enable: bool, reads: [State; 2]| {
            let (mut reads, acted) = (reads.into_iter(), Cell::new(false));
            let got = apply(enable, || reads.next().unwrap(), || acted.set(true));
            (got, acted.get())
        };
        for (enable, reads, want) in [
            (true, [off, on], (Ok(on), true)),
            (true, [mixed, on], (Ok(on), true)),
            (false, [mixed, off], (Ok(off), true)),
            (false, [on, off], (Ok(off), true)),
            (true, [on, off], (Ok(on), false)),
            (false, [off, on], (Ok(off), false)),
            (true, [missing, on], (Err(REFUSED), false)),
            (false, [gone, off], (Err(REFUSED), false)),
            (true, [off, off], (Err(UNCONFIRMED), true)),
            (true, [off, gone], (Err(UNCONFIRMED), true)),
            (false, [on, mixed], (Err(UNCONFIRMED), true)),
        ] {
            assert_eq!(attempt(enable, reads), want, "{enable} {reads:?}");
        }
    }
}
