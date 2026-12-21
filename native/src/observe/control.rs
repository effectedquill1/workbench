//! Keyboard ownership for a live Herdr screen. This never attaches a PTY to
//! VTE: only a currently focused grant can write to the terminal stream.
use super::{Observer, action};
use crate::{
    ApplicationWindow, Button, Label, Pane,
    gate::{Gate, Permit, State},
    gdk::{self, Key, ModifierType as Mods},
    glib,
    herdr::control::{Prepared, Stream},
    keys,
};
use gtk::{gio, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};
use vte4::TerminalExt;

const ATTACH_LIMIT: Duration = Duration::from_secs(4);
const FRESH: Duration = Duration::from_secs(3);
const OBSERVE: &str = "Terminal input off   ·   Take control to type in Herdr.";
const TYPING: &str =
    "Typing in Herdr   ·   Shift + Esc releases control   ·   Ctrl Shift V pastes one line";

pub(super) struct Control {
    view: Weak<Observer>,
    win: glib::WeakRef<ApplicationWindow>,
    card: Pane,
    toggle: Button,
    paste: Button,
    lock: gtk::Image,
    mode: Label,
    foot: Label,
    reading: RefCell<Option<gio::Cancellable>>,
    gate: RefCell<Gate>,
    stream: RefCell<Option<Stream>>,
    im: RefCell<Option<gtk::IMMulticontext>>,
    started: Cell<Option<Instant>>,
    epoch: Cell<u64>,
    ready: Cell<bool>,
}

impl Control {
    pub fn mount(
        view: &Rc<Observer>,
        win: &ApplicationWindow,
        card: &Pane,
        bottom: &Pane,
        lock: gtk::Image,
        mode: Label,
        foot: Label,
    ) -> Rc<Self> {
        let paste = action("Paste");
        paste.set_focus_on_click(false);
        paste.set_visible(false);
        paste.set_tooltip_text(Some(
            "Paste one line without pressing Enter   ·   Ctrl Shift V",
        ));
        let toggle = action("Take control");
        toggle.set_focus_on_click(false);
        toggle.set_css_classes(&["take"]);
        toggle.set_sensitive(false);
        toggle.set_tooltip_text(Some(
            "Type in the selected Herdr terminal   ·   Ctrl Shift T",
        ));
        bottom.append(&paste);
        bottom.append(&toggle);
        foot.set_label(OBSERVE);
        let ctl = Rc::new(Self {
            view: Rc::downgrade(view),
            win: win.downgrade(),
            card: card.clone(),
            toggle,
            paste,
            lock,
            mode,
            foot,
            reading: RefCell::default(),
            gate: RefCell::default(),
            stream: RefCell::default(),
            im: RefCell::default(),
            started: Cell::new(None),
            epoch: Cell::new(0),
            ready: Cell::new(false),
        });
        ctl.wire(view, win);
        ctl
    }
    fn busy(&self) -> bool {
        self.started.get().is_some()
    }
    pub fn streaming(&self) -> bool {
        self.im.borrow().is_some()
    }

    fn focused(&self) -> bool {
        self.win.upgrade().is_some_and(|w| w.is_active())
            && self.view.upgrade().is_some_and(|v| {
                v.terminal.has_focus() && v.pages.visible_child_name().as_deref() == Some("desk")
            })
    }
    fn fresh(&self) -> bool {
        self.ready.get()
            && self.view.upgrade().is_some_and(|v| {
                v.online.get() && v.received.get().is_some_and(|t| t.elapsed() < FRESH)
            })
    }
    pub fn verified(&self) {
        self.ready.set(true);
        self.toggle.set_sensitive(true);
    }
    pub fn reset(&self) {
        self.ready.set(false);
        self.release(OBSERVE);
        self.foot.set_label(OBSERVE);
        self.toggle.set_sensitive(false);
    }

    pub fn release(&self, message: &str) {
        if self.started.take().is_none() {
            return;
        }
        self.epoch.set(self.epoch.get().wrapping_add(1));
        self.gate.borrow_mut().disconnect();
        self.stream.take();
        if let Some(read) = self.reading.take() {
            read.cancel();
        }
        if let Some(im) = self.im.take() {
            im.reset();
            im.focus_out();
            im.set_client_widget(gtk::Widget::NONE);
            if let Some(v) = self.view.upgrade() {
                // Next observer poll must repaint even for identical text.
                v.last.take();
                v.terminal.feed(b"\x1b[r\x1b[0m\x1b[?25l");
                v.next.set(Instant::now());
            }
        }
        self.card.remove_css_class("typing");
        self.lock.set_icon_name(Some("changes-prevent-symbolic"));
        self.mode.set_label("Read only");
        self.paste.set_visible(false);
        self.toggle.set_label("Take control");
        self.toggle.set_css_classes(&["take"]);
        self.toggle.set_sensitive(self.fresh());
        self.toggle
            .set_tooltip_text(Some("Type in the selected terminal   ·   Ctrl Shift T"));
        self.foot.set_label(message);
        if let Some(v) = self.view.upgrade() {
            v.set_status("Observing   ·   Input off", "idle");
        }
    }

    fn take(self: &Rc<Self>) {
        if self.busy() || !self.fresh() {
            return;
        }
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let client = view.client.borrow();
        let Some(target) = client.target.clone().filter(|t| t.terminal.is_some()) else {
            return;
        };
        let session = client.session.clone();
        drop(client);
        if view.pages.visible_child_name().as_deref() != Some("desk") {
            return;
        }
        view.terminal.grab_focus();
        if !self.focused() {
            return;
        }
        let epoch = self.epoch.get().wrapping_add(1);
        self.epoch.set(epoch);
        self.started.set(Some(Instant::now()));
        self.toggle.set_label("Cancel");
        self.toggle
            .set_tooltip_text(Some("Cancel control request   ·   Shift Esc"));
        self.foot
            .set_label("Checking the terminal and connecting to Herdr…   ·   Input off");
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some(ctl) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if ctl.epoch.get() != epoch {
                return glib::ControlFlow::Break;
            }
            ctl.tick();
            glib::ControlFlow::Continue
        });
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || Prepared::verify(session, &target));
        glib::MainContext::default().spawn_local(async move {
            let result = task.await;
            let Some(ctl) = weak.upgrade() else { return };
            if ctl.epoch.get() != epoch || !ctl.busy() {
                return;
            }
            if let Ok(Ok(prepared)) = result
                && ctl.focused()
                && ctl.fresh()
                && ctl
                    .started
                    .get()
                    .is_some_and(|start| start.elapsed() < ATTACH_LIMIT)
                && let Ok(stream) = prepared.attach()
            {
                ctl.stream.replace(Some(stream));
            } else {
                ctl.release(
                    "Cannot verify this terminal or its size. Reconnect before trying again.",
                );
            }
        });
    }

    fn grant(self: &Rc<Self>, view: &Observer, size: (u16, u16)) -> bool {
        let id = self.epoch.get();
        let now = Instant::now();
        self.gate.borrow_mut().connect(id);
        if !self.gate.borrow_mut().take(id, self.focused(), now) {
            return false;
        }
        let Some(permit) = self.permit() else {
            return false;
        };
        let im = gtk::IMMulticontext::new();
        im.set_client_widget(Some(&view.terminal));
        let weak = Rc::downgrade(self);
        im.connect_commit(move |_, text| {
            if let Some(control) = weak.upgrade() {
                control.text(permit, text);
            }
        });
        let weak = Rc::downgrade(self);
        im.connect_preedit_changed(move |context| {
            if let Some(ctl) = weak.upgrade()
                && ctl.permit() == Some(permit)
                && let Some(view) = ctl.view.upgrade()
            {
                let composition = context.preedit_string().0;
                view.set_status(
                    if composition.is_empty() {
                        "In control"
                    } else {
                        &composition
                    },
                    "on-air",
                );
            }
        });
        im.focus_in();
        self.im.replace(Some(im));
        view.terminal.reset(true, true);
        view.terminal.set_input_enabled(false);
        view.set_grid(size.0.into(), size.1.into());
        view.set_status("In control", "on-air");
        self.lock.set_icon_name(Some("input-keyboard-symbolic"));
        self.mode.set_label("Typing");
        self.card.add_css_class("typing");
        self.toggle.set_label("Release");
        self.toggle.set_css_classes(&["release"]);
        self.toggle
            .set_tooltip_text(Some("Stop typing   ·   Shift Esc"));
        self.paste.set_visible(true);
        self.foot.set_label(TYPING);
        true
    }

    fn tick(self: &Rc<Self>) {
        let Some(started) = self.started.get() else {
            return;
        };
        if !self.focused() || !self.fresh() {
            self.release("Focus or terminal verification lost   ·   Input off");
            return;
        }
        let active = self.streaming();
        if active && self.gate.borrow_mut().state(Instant::now()) != State::Controlled {
            self.release("Released after 60 seconds without input");
            return;
        }
        if !active && started.elapsed() >= ATTACH_LIMIT {
            self.release("Herdr did not grant control   ·   Input off");
            return;
        }
        let (result, size) = {
            let mut stream = self.stream.borrow_mut();
            let Some(stream) = stream.as_mut() else {
                return;
            };
            (stream.receive(), stream.size)
        };
        let Ok(frame) = result else {
            self.release(if active {
                "Terminal stream ended   ·   Input off"
            } else {
                "Terminal busy or unavailable   ·   No takeover attempted"
            });
            return;
        };
        if frame.is_empty() {
            return;
        }
        let Some(view) = self.view.upgrade() else {
            return;
        };
        if !active && !self.grant(&view, size) {
            self.release("Could not take control   ·   Input off");
            return;
        }
        view.terminal.feed(&frame);
        self.follow_cursor(&view, &frame, size);
    }

    fn permit(&self) -> Option<Permit> {
        if !self.fresh() {
            return None;
        }
        self.gate
            .borrow_mut()
            .permit(self.epoch.get(), self.focused(), Instant::now())
    }
    fn send(&self, permit: Permit, bytes: &[u8]) {
        if self.reading.borrow().is_some()
            || !self.fresh()
            || !self.gate.borrow_mut().accept(
                permit,
                self.epoch.get(),
                self.focused(),
                Instant::now(),
            )
        {
            return;
        }
        let failed = self
            .stream
            .borrow_mut()
            .as_mut()
            .is_none_or(|s| s.send(bytes).is_err());
        if failed {
            self.release("Input interrupted   ·   Check the terminal before typing again");
        } else {
            self.foot.set_label(TYPING);
        }
    }
    fn text(&self, permit: Permit, text: &str) {
        if keys::single_line(text) {
            self.send(permit, text.as_bytes());
        } else if self.permit() == Some(permit) {
            self.foot.set_label(
                "Paste one line of plain text, up to 1,024 bytes. Press Enter separately.",
            );
        }
    }
    fn paste(self: &Rc<Self>) {
        let (Some(permit), Some(view)) = (self.permit(), self.view.upgrade()) else {
            return;
        };
        // Never let Enter or another paste overtake a pending clipboard read.
        if self.reading.borrow().is_some() {
            return;
        }
        let read = gio::Cancellable::new();
        self.reading.replace(Some(read.clone()));
        self.foot.set_label(
            "Reading clipboard…   ·   Keyboard paused   ·   Shift + Esc releases control",
        );
        let weak = Rc::downgrade(self);
        view.terminal
            .clipboard()
            .read_text_async(Some(&read), move |result| {
                if let Some(ctl) = weak.upgrade()
                    && ctl.permit() == Some(permit)
                {
                    ctl.reading.take();
                    if let Ok(Some(text)) = result {
                        ctl.text(permit, &text);
                    } else {
                        ctl.foot.set_label("No clipboard text available");
                    }
                }
            });
    }

    // Filtering a key may synchronously commit text and release control.
    // Drop the RefCell borrow before calling into the input method.
    fn im_context(&self) -> Option<gtk::IMMulticontext> {
        if self.reading.borrow().is_some() {
            return None;
        }
        self.im.borrow().clone()
    }

    // Herdr sends absolute grid coordinates. VTE's cursor row also counts
    // cleared history, even when scrollback is disabled.
    fn follow_cursor(&self, view: &Observer, frame: &[u8], size: (u16, u16)) {
        let Some((col, row)) = crate::screen::cursor(frame, size) else {
            return;
        };
        let term = &view.terminal;
        let width = term.char_width() as i32;
        let height = term.char_height() as i32;
        let x = i32::from(col) * width;
        let y = i32::from(row) * height;
        if let Some(im) = self.im_context() {
            im.set_cursor_location(&gdk::Rectangle::new(x, y, width, height));
        }
        view.scroll
            .hadjustment()
            .clamp_page(x.into(), (x + width + 4).into());
        view.scroll
            .vadjustment()
            .clamp_page(y.into(), (y + height + 4).into());
    }

    fn key(
        self: &Rc<Self>,
        controller: &gtk::EventControllerKey,
        key: Key,
        mods: Mods,
    ) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let shift = mods.contains(Mods::SHIFT_MASK);
        let ctrl = mods.contains(Mods::CONTROL_MASK);
        let lower = key.to_lower();
        if shift && ctrl && lower == Key::t {
            self.take();
            return Stop;
        }
        if !self.busy() {
            if ctrl
                && !shift
                && lower == Key::comma
                && !mods.intersects(Mods::ALT_MASK | Mods::SUPER_MASK)
                && let Some(app) = controller
                    .widget()
                    .and_downcast::<ApplicationWindow>()
                    .and_then(|w| w.application())
            {
                crate::redmine_window::open(&app);
                return Stop;
            }
            if let Some(view) = self.view.upgrade()
                && view.pages.visible_child_name().as_deref() == Some("desk")
                && view.notes.shortcut(key, mods)
            {
                return Stop;
            }
            return Proceed;
        }
        if key == Key::Escape && shift {
            self.release("Control released   ·   Input off");
            return Stop;
        }
        if ctrl && !shift && matches!(lower, Key::m | Key::q | Key::k) {
            self.release("Control released   ·   Input off");
            return Proceed;
        }
        let Some(permit) = self.permit() else {
            return Stop;
        };
        if self.reading.borrow().is_some() {
            return Stop;
        }
        if (ctrl && shift && lower == Key::v) || (shift && key == Key::Insert) {
            self.paste();
            return Stop;
        }
        let Some(view) = self.view.upgrade() else {
            return Stop;
        };
        if ctrl && shift && lower == Key::c {
            view.terminal.copy_clipboard_format(vte4::Format::Text);
            return Stop;
        }
        if let (Some(im), Some(event)) = (self.im_context(), controller.current_event())
            && im.filter_keypress(event)
        {
            return Stop;
        }
        if let Some(bytes) = keys::control_key(key, mods) {
            self.send(permit, &bytes);
        }
        Stop
    }

    fn wire(self: &Rc<Self>, view: &Observer, win: &ApplicationWindow) {
        let weak = Rc::downgrade(self);
        self.toggle.connect_clicked(move |_| {
            if let Some(ctl) = weak.upgrade() {
                if ctl.busy() {
                    ctl.release("Control released   ·   Input off")
                } else {
                    ctl.take()
                }
            }
        });
        let weak = Rc::downgrade(self);
        self.paste.connect_clicked(move |_| {
            if let Some(ctl) = weak.upgrade() {
                ctl.paste();
            }
        });
        let keyboard = gtk::EventControllerKey::new();
        keyboard.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keyboard.connect_key_pressed(move |keys, key, _, mods| {
            weak.upgrade()
                .map_or(glib::Propagation::Proceed, |ctl| ctl.key(keys, key, mods))
        });
        let weak = Rc::downgrade(self);
        keyboard.connect_key_released(move |keys, _, _, _| {
            if let Some(ctl) = weak.upgrade()
                && ctl.permit().is_some()
                && let Some(im) = ctl.im_context()
                && let Some(event) = keys.current_event()
            {
                im.filter_keypress(event);
            }
        });
        win.add_controller(keyboard);
        let weak = Rc::downgrade(self);
        view.terminal.connect_has_focus_notify(move |term| {
            if !term.has_focus()
                && let Some(ctl) = weak.upgrade()
            {
                ctl.release("Focus changed   ·   Input off");
            }
        });
        let weak = Rc::downgrade(self);
        win.connect_is_active_notify(move |win| {
            if !win.is_active()
                && let Some(ctl) = weak.upgrade()
            {
                ctl.release("Window inactive   ·   Input off");
            }
        });
    }
}
