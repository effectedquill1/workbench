//! Control state for one terminal: observe by default, type only under an explicit grant.
//!
//! A grant needs focus and lapses after 60 seconds without accepted input. Input is checked
//! twice, `permit` before async work and `accept` just before sending, so a stale permit
//! never acts on a newer grant. Connecting, even to the same terminal, starts Observing.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Control lapses after this long without accepted input.
pub const IDLE: Duration = Duration::from_secs(60);

/// Grant serials are unique in the process, so a permit never matches a later grant.
static SERIAL: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Disconnected,
    Observing,
    Controlled,
}

/// Proof that input was allowed when it was checked. Only `Gate::accept` redeems it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permit {
    serial: u64,
    terminal: u64,
}

#[derive(Clone, Copy, Debug)]
struct Grant {
    serial: u64,
    active: Instant,
}

#[derive(Default)]
pub struct Gate {
    terminal: Option<u64>,
    grant: Option<Grant>,
}

impl Gate {
    /// Attach to a terminal. Any earlier grant ends; control never returns by itself.
    pub fn connect(&mut self, terminal: u64) {
        self.terminal = Some(terminal);
        self.grant = None;
    }

    pub fn disconnect(&mut self) {
        self.terminal = None;
        self.grant = None;
    }

    /// End control: Release, Shift+Esc, blur, or a view or pane change.
    pub fn release(&mut self) {
        self.grant = None;
    }

    /// Take control of the connected terminal. Needs focus. Each grant is new, so permits
    /// issued under an earlier grant stop working.
    pub fn take(&mut self, terminal: u64, focused: bool, now: Instant) -> bool {
        if !self.ready(terminal, focused) {
            return false;
        }
        self.grant = Some(Grant {
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            active: now,
        });
        true
    }

    pub fn state(&mut self, now: Instant) -> State {
        if self.terminal.is_none() {
            State::Disconnected
        } else if self.live(now).is_some() {
            State::Controlled
        } else {
            State::Observing
        }
    }

    /// Check that input may be sent, without extending the idle timer.
    pub fn permit(&mut self, terminal: u64, focused: bool, now: Instant) -> Option<Permit> {
        let serial = self.current(terminal, focused, now)?.serial;
        Some(Permit { serial, terminal })
    }

    /// Recheck a permit just before sending. It succeeds only for the same live grant, with
    /// focus, on the current terminal, and success counts as activity.
    pub fn accept(&mut self, permit: Permit, terminal: u64, focused: bool, now: Instant) -> bool {
        match self.current(terminal, focused, now) {
            Some(grant) if grant.serial == permit.serial && permit.terminal == terminal => {
                grant.active = now;
                true
            }
            _ => false,
        }
    }

    /// Drop a grant that has been idle too long and return the one still live.
    fn live(&mut self, now: Instant) -> Option<&mut Grant> {
        if let Some(grant) = self.grant
            && now.saturating_duration_since(grant.active) >= IDLE
        {
            self.grant = None;
        }
        self.grant.as_mut()
    }

    /// Whether a focused view of the connected terminal is asking. Losing focus releases.
    fn ready(&mut self, terminal: u64, focused: bool) -> bool {
        if !focused {
            self.release();
        }
        focused && self.terminal == Some(terminal)
    }

    /// The live grant for `terminal`, if `ready` allows it.
    fn current(&mut self, terminal: u64, focused: bool, now: Instant) -> Option<&mut Grant> {
        if !self.ready(terminal, focused) {
            return None;
        }
        self.live(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn controlled(terminal: u64, now: Instant) -> Gate {
        let mut gate = Gate::default();
        gate.connect(terminal);
        assert!(gate.take(terminal, true, now));
        gate
    }

    #[test]
    fn connecting_observes_and_control_needs_focus_and_the_current_terminal() {
        let t = Instant::now();
        let mut gate = Gate::default();
        assert_eq!(gate.state(t), State::Disconnected);
        assert!(!gate.take(7, true, t));
        gate.connect(7);
        assert_eq!(gate.state(t), State::Observing);
        assert_eq!(gate.permit(7, true, t), None);
        assert!(!gate.take(7, false, t));
        assert!(!gate.take(8, true, t));
        assert!(gate.take(7, true, t));
        assert_eq!(gate.state(t), State::Controlled);
        let permit = gate.permit(7, true, t).unwrap();
        gate.connect(7);
        assert_eq!(gate.state(t), State::Observing);
        assert!(!gate.accept(permit, 7, true, t));
        assert_eq!(gate.state(t), State::Observing);
        gate.disconnect();
        assert_eq!(gate.state(t), State::Disconnected);
        assert!(!gate.take(7, true, t));
    }

    #[test]
    fn sixty_idle_seconds_revoke_and_only_accepted_input_renews() {
        let t = Instant::now();
        let mut gate = controlled(1, t);
        let permit = gate.permit(1, true, t + 59 * S).unwrap();
        assert_eq!(gate.state(t + 59 * S), State::Controlled);
        assert_eq!(gate.state(t + 60 * S), State::Observing);
        assert!(!gate.accept(permit, 1, true, t + 60 * S));
        assert!(gate.take(1, true, t + 100 * S));
        let permit = gate.permit(1, true, t + 130 * S).unwrap();
        assert!(gate.accept(permit, 1, true, t + 130 * S));
        assert_eq!(gate.state(t + 189 * S), State::Controlled);
        assert_eq!(gate.state(t + 190 * S), State::Observing);
    }

    #[test]
    fn a_stale_permit_cannot_touch_a_newer_grant() {
        let t = Instant::now();
        let mut gate = controlled(1, t);
        let released = gate.permit(1, true, t).unwrap();
        gate.release();
        assert_eq!(gate.state(t), State::Observing);
        assert!(gate.take(1, true, t + 10 * S));
        let replaced = gate.permit(1, true, t + 10 * S).unwrap();
        assert!(gate.take(1, true, t + 10 * S));
        for stale in [released, replaced] {
            assert!(!gate.accept(stale, 1, true, t + 40 * S));
        }
        // Still controlled, and the stale attempts did not renew the grant taken at 10 s.
        assert_eq!(gate.state(t + 69 * S), State::Controlled);
        assert_eq!(gate.state(t + 70 * S), State::Observing);
    }

    #[test]
    fn accept_needs_the_current_terminal_and_blur_releases() {
        let t = Instant::now();
        let mut gate = controlled(1, t);
        let permit = gate.permit(1, true, t).unwrap();
        assert!(!gate.accept(permit, 2, true, t));
        assert_eq!(gate.state(t), State::Controlled);
        assert!(!gate.accept(permit, 1, false, t));
        assert_eq!(gate.state(t), State::Observing);
        assert!(gate.take(1, true, t));
        assert_eq!(gate.permit(1, false, t), None);
        assert_eq!(gate.state(t), State::Observing);
    }
}
