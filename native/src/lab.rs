//! Disposable shell lab. This module has no Herdr client or pane selector.
use super::{
    Application, ApplicationWindow, Button, Label, Orientation, Pane, flexible,
    gate::{Gate, Permit, State},
    gdk::{self, Key, ModifierType as Mods},
    glib, icon, label, logo, pango,
    pty::{Shell, Size},
    row,
};
use sourceview5::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use vte4::TerminalExt;

const MAX_TEXT: usize = 1024;

fn single_line(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_TEXT
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

struct Lab {
    window: glib::WeakRef<ApplicationWindow>,
    term: vte4::Terminal,
    card: Pane,
    status: Label,
    detail: Label,
    grid: Label,
    grid_size: Cell<Option<Size>>,
    preedit: Label,
    take: Button,
    release: Button,
    retry: Button,
    paste: Button,
    gate: RefCell<Gate>,
    shell: RefCell<Option<Shell>>,
    id: Cell<u64>,
    starting: Cell<bool>,
    im: RefCell<Option<gtk::IMMulticontext>>,
}

impl Lab {
    fn size(&self) -> Size {
        Size {
            cols: self.term.column_count().clamp(2, 1024) as u16,
            rows: self.term.row_count().clamp(2, 512) as u16,
        }
    }

    fn focused(&self) -> bool {
        self.term.has_focus() && self.window.upgrade().is_some_and(|win| win.is_active())
    }

    fn permit(&self) -> Option<Permit> {
        self.gate
            .borrow_mut()
            .permit(self.id.get(), self.focused(), Instant::now())
    }

    fn render(&self, message: &str) {
        let state = self.gate.borrow_mut().state(Instant::now());
        let active = state == State::Controlled;
        let offline = state == State::Disconnected;
        let (title, color) = match state {
            State::Disconnected if self.starting.get() => ("Starting", "idle"),
            State::Disconnected => ("Disconnected", "attention"),
            State::Observing => ("Observing", "working"),
            State::Controlled => ("In control", "on-air"),
        };
        self.status.set_label(title);
        self.status.set_css_classes(&["status", color]);
        self.detail.set_label(message);
        self.take.set_visible(state == State::Observing);
        self.release.set_visible(active);
        self.paste.set_sensitive(active);
        self.retry.set_visible(offline && !self.starting.get());
        if active {
            self.card.add_css_class("typing");
        } else {
            self.card.remove_css_class("typing");
            if let Some(im) = self.im.take() {
                im.reset();
                im.focus_out();
                im.set_client_widget(gtk::Widget::NONE);
            }
            self.preedit.set_label("");
        }
    }

    fn release(&self, message: &str) {
        self.gate.borrow_mut().release();
        self.render(message);
    }

    fn disconnect(&self, message: &str) {
        self.gate.borrow_mut().disconnect();
        self.shell.take();
        self.render(message);
    }

    fn start(self: &Rc<Self>) {
        if self.shell.borrow().is_some() || self.starting.replace(true) {
            return;
        }
        self.id.set(self.id.get() + 1);
        self.term.reset(true, true);
        self.term.set_input_enabled(false);
        self.render("Starting a temporary shell…");
        let weak = Rc::downgrade(self);
        let size = self.size();
        // Bubblewrap follows the lifetime of its spawning thread. Launch
        // from the long-lived main loop, never a transient pool worker.
        glib::idle_add_local_once(move || {
            let Some(lab) = weak.upgrade() else { return };
            lab.starting.set(false);
            if let Ok(shell) = Shell::start(size) {
                lab.shell.replace(Some(shell));
                lab.gate.borrow_mut().connect(lab.id.get());
                lab.render("Input off   ·   Take control to type");
            } else {
                lab.disconnect("Could not start the lab. Check Bubblewrap and Linux PTY support.");
            }
        });
    }

    fn poll(&self, buffer: &mut [u8]) {
        if self.im.borrow().is_some() && self.permit().is_none() {
            self.release(if self.focused() {
                "Released after 60 seconds idle   ·   Input off"
            } else {
                "Focus changed   ·   Input off"
            });
        }
        let size = self.size();
        let result = {
            let mut slot = self.shell.borrow_mut();
            let Some(shell) = slot.as_mut() else { return };
            shell.resize(size).and_then(|_| shell.read(buffer))
        };
        if self.grid_size.replace(Some(size)) != Some(size) {
            self.grid
                .set_label(&format!("{} × {}", size.cols, size.rows));
        }
        match result {
            Ok(0) => (),
            Ok(n) => self.term.feed(&buffer[..n]),
            Err(_) => {
                self.disconnect("Shell ended   ·   Reconnect starts a fresh shell with input off")
            }
        }
    }

    fn send(&self, permit: Permit, bytes: &[u8]) {
        if !self
            .gate
            .borrow_mut()
            .accept(permit, self.id.get(), self.focused(), Instant::now())
        {
            return;
        }
        let failed = self
            .shell
            .borrow_mut()
            .as_mut()
            .is_none_or(|shell| shell.send(bytes).is_err());
        if failed {
            self.disconnect("Input interrupted   ·   Reconnect to a new shell");
        } else {
            self.detail
                .set_label("Typing in Bash   ·   Shift + Esc to release");
            if let Some(a) = self.term.vadjustment() {
                a.set_value(a.upper());
            }
        }
    }

    fn text(&self, permit: Permit, text: &str) {
        if single_line(text) {
            self.send(permit, text.as_bytes());
        } else if self.permit() == Some(permit) {
            self.detail
                .set_label("Use one line of plain text, up to 1,024 bytes");
        }
    }

    fn paste(self: &Rc<Self>) {
        let Some(permit) = self.permit() else { return };
        let weak = Rc::downgrade(self);
        self.term
            .clipboard()
            .read_text_async(gtk::gio::Cancellable::NONE, move |result| {
                if let Some(lab) = weak.upgrade()
                    && lab.permit() == Some(permit)
                    && let Ok(Some(text)) = result
                {
                    lab.text(permit, &text);
                }
            });
    }

    fn take(self: &Rc<Self>) {
        if self.im.borrow().is_some() || self.shell.borrow().is_none() {
            return;
        }
        self.term.grab_focus();
        let now = Instant::now();
        if !self
            .gate
            .borrow_mut()
            .take(self.id.get(), self.focused(), now)
        {
            return;
        }
        let Some(permit) = self.permit() else { return };
        // A new IM context per grant prevents old compositions from crossing a
        // release or reconnect. The same serial is checked on every commit.
        let im = gtk::IMMulticontext::new();
        im.set_client_widget(Some(&self.term));
        let weak = Rc::downgrade(self);
        im.connect_commit(move |_, text| {
            if let Some(lab) = weak.upgrade() {
                lab.text(permit, text);
            }
        });
        let weak = Rc::downgrade(self);
        im.connect_preedit_changed(move |im| {
            if let Some(lab) = weak.upgrade()
                && lab.permit() == Some(permit)
            {
                lab.preedit.set_label(&im.preedit_string().0);
            }
        });
        im.focus_in();
        self.im.replace(Some(im));
        self.render("Typing in Bash   ·   Shift + Esc to release");
    }

    fn key(
        self: &Rc<Self>,
        controller: &gtk::EventControllerKey,
        key: Key,
        mods: Mods,
    ) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        let ctrl = mods.contains(Mods::CONTROL_MASK);
        let shift = mods.contains(Mods::SHIFT_MASK);
        let lower = key.to_lower();
        if key == Key::Escape && shift {
            if self.im.borrow().is_some() {
                self.release("Control released   ·   Input off");
            }
            return Stop;
        }
        if ctrl && lower == Key::q {
            if let Some(win) = self.window.upgrade() {
                win.close();
            }
            return Stop;
        }
        if ctrl && shift {
            match lower {
                Key::t => {
                    self.take();
                    return Stop;
                }
                Key::r => {
                    self.start();
                    return Stop;
                }
                Key::v => {
                    self.paste();
                    return Stop;
                }
                Key::c => {
                    self.term.copy_clipboard_format(vte4::Format::Text);
                    return Stop;
                }
                _ => (),
            }
        }
        if !self.term.has_focus() {
            return Proceed;
        }
        let Some(permit) = self.permit() else {
            return Proceed;
        };
        if shift && key == Key::Insert {
            self.paste();
            return Stop;
        }
        let im = self.im.borrow().clone();
        if let (Some(im), Some(event)) = (im, controller.current_event()) {
            let (col, row) = self.term.cursor_position();
            let first = self.term.vadjustment().map_or(0, |a| a.value() as i64);
            im.set_cursor_location(&gdk::Rectangle::new(
                (col * self.term.char_width()) as i32,
                ((row - first) * self.term.char_height()) as i32,
                self.term.char_width() as i32,
                self.term.char_height() as i32,
            ));
            if im.filter_keypress(event) {
                return Stop;
            }
        }
        if let Some(bytes) = control_key(key, mods) {
            self.send(permit, &bytes);
        }
        Stop
    }
}

fn control_key(key: Key, mods: Mods) -> Option<Vec<u8>> {
    if mods.contains(Mods::CONTROL_MASK) {
        let c = key.to_lower().to_unicode()?;
        return c.is_ascii_lowercase().then(|| vec![c as u8 - b'a' + 1]);
    }
    let seq: &[u8] = match key {
        Key::Return | Key::KP_Enter => b"\r",
        Key::BackSpace => b"\x7f",
        Key::Tab => b"\t",
        Key::Escape => b"\x1b",
        Key::Up => b"\x1b[A",
        Key::Down => b"\x1b[B",
        Key::Right => b"\x1b[C",
        Key::Left => b"\x1b[D",
        Key::Home => b"\x1b[H",
        Key::End => b"\x1b[F",
        Key::Delete => b"\x1b[3~",
        _ => return None,
    };
    Some(seq.to_vec())
}

fn button(name: &str, style: &str, hint: &str) -> Button {
    let b = Button::with_label(name);
    b.add_css_class(style);
    b.set_focus_on_click(false);
    b.set_valign(gtk::Align::Center);
    b.set_tooltip_text(Some(hint));
    b
}

pub fn launcher(app: &Application) -> Button {
    let b = button(
        "Shell lab",
        "notes-toggle",
        "Open a disposable Bash shell, separate from Herdr",
    );
    let weak = app.downgrade();
    b.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            open(&app);
        }
    });
    b
}

pub fn open(app: &Application) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Workbench · Shell lab")
        .default_width(1080)
        .default_height(720)
        .build();
    window.add_css_class("workbench");
    let layout = Pane::new(Orientation::Vertical, 0);
    window.set_child(Some(&layout));
    let head = row("head", 12);
    head.append(&logo());
    head.append(&label("Workbench", "brand"));
    head.append(&flexible(label(" /    Shell lab", "sub")));
    head.append(&icon("network-offline"));
    head.append(&label("No network   ·   Temporary files", "sub"));
    layout.append(&head);

    let card = Pane::new(Orientation::Vertical, 0);
    card.set_css_classes(&["split", "card", "terminal"]);
    let bar = row("bar", 10);
    bar.append(&icon("utilities-terminal"));
    bar.append(&label("Bash", "group"));
    bar.append(&flexible(label("/tmp", "id")));
    let preedit = flexible(label("", "preedit"));
    preedit.set_xalign(1.);
    bar.append(&preedit);
    let grid = label("", "id");
    bar.append(&grid);
    let paste = button("Paste", "notes-toggle", "Paste one line   Ctrl + Shift + V");
    bar.append(&paste);
    card.append(&bar);

    let term = vte4::Terminal::new();
    term.set_input_enabled(false);
    term.set_focusable(true);
    term.set_allow_hyperlink(false);
    term.set_audible_bell(false);
    term.set_scrollback_lines(1200);
    term.set_vexpand(true);
    term.set_hexpand(true);
    term.set_font(Some(&pango::FontDescription::from_string(
        "JetBrains Mono 11.5",
    )));
    term.set_cell_height_scale(1.12);
    term.set_color_background(&gdk::RGBA::parse("#0f151d").unwrap());
    term.set_color_foreground(&gdk::RGBA::parse("#edf3f9").unwrap());
    term.set_color_cursor(Some(&gdk::RGBA::parse("#ffbd77").unwrap()));
    let inset = row("inset", 0);
    inset.append(&term);
    let scrollbar = gtk::Scrollbar::new(Orientation::Vertical, term.vadjustment().as_ref());
    scrollbar.add_css_class("lab-scroll");
    inset.append(&scrollbar);
    card.append(&inset);

    let bottom = row("bar-bottom", 12);
    let status = label("Starting", "status");
    bottom.append(&status);
    let detail = flexible(label("", "sub"));
    bottom.append(&detail);
    let take = button("Take control", "take", "Enable typing   Ctrl + Shift + T");
    let release = button("Release", "release", "Stop typing   Shift + Esc");
    let retry = button(
        "Reconnect",
        "notes-toggle",
        "Start a new disposable shell   Ctrl + Shift + R",
    );
    for b in [&take, &release, &retry] {
        bottom.append(b);
    }
    card.append(&bottom);
    layout.append(&card);
    let footer = row("footer", 10);
    footer.append(&flexible(label(
        "This shell is separate from Herdr. Closing the window discards its files.",
        "hint",
    )));
    footer.append(&label(
        "Ctrl Shift T    Take control      ·      Ctrl Q    Close",
        "hint",
    ));
    layout.append(&footer);

    let lab = Rc::new(Lab {
        window: window.downgrade(),
        term,
        card,
        status,
        detail,
        grid,
        grid_size: Cell::new(None),
        preedit,
        take,
        release,
        retry,
        paste,
        gate: RefCell::default(),
        shell: RefCell::default(),
        id: Cell::new(0),
        starting: Cell::new(false),
        im: RefCell::default(),
    });
    let weak = Rc::downgrade(&lab);
    lab.take.connect_clicked(move |_| {
        if let Some(l) = weak.upgrade() {
            l.take();
        }
    });
    let weak = Rc::downgrade(&lab);
    lab.release.connect_clicked(move |_| {
        if let Some(l) = weak.upgrade() {
            l.release("Control released   ·   Input off");
        }
    });
    let weak = Rc::downgrade(&lab);
    lab.paste.connect_clicked(move |_| {
        if let Some(l) = weak.upgrade() {
            l.paste();
        }
    });
    let weak = Rc::downgrade(&lab);
    lab.retry.connect_clicked(move |_| {
        if let Some(l) = weak.upgrade() {
            l.start();
        }
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&lab);
    keys.connect_key_pressed(move |controller, key, _, mods| {
        weak.upgrade()
            .map_or(glib::Propagation::Proceed, |l| l.key(controller, key, mods))
    });
    let weak = Rc::downgrade(&lab);
    keys.connect_key_released(move |controller, _, _, _| {
        if let Some(l) = weak.upgrade()
            && l.permit().is_some()
            && let Some(im) = l.im.borrow().clone()
            && let Some(event) = controller.current_event()
        {
            im.filter_keypress(event);
        }
    });
    window.add_controller(keys);
    let weak = Rc::downgrade(&lab);
    lab.term.connect_has_focus_notify(move |term| {
        if !term.has_focus()
            && let Some(l) = weak.upgrade()
            && l.im.borrow().is_some()
        {
            l.release("Focus changed   ·   Input off");
        }
    });
    let weak = Rc::downgrade(&lab);
    window.connect_is_active_notify(move |win| {
        if !win.is_active()
            && let Some(l) = weak.upgrade()
            && l.im.borrow().is_some()
        {
            l.release("Window inactive   ·   Input off");
        }
    });
    let weak = Rc::downgrade(&lab);
    let mut buffer = vec![0; 65536];
    glib::timeout_add_local(Duration::from_millis(20), move || {
        let Some(lab) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        lab.poll(&mut buffer);
        glib::ControlFlow::Continue
    });
    if gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()) {
        window.add_css_class("revealed");
    }
    lab.start();
    lab.term.grab_focus();
    window.connect_destroy(move |_| {
        lab.gate.borrow_mut().disconnect();
        lab.shell.take();
    });
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_never_includes_an_enter_or_a_terminal_control() {
        assert!(single_line("echo 'ğüşiİçÖ'"));
        assert!(single_line(&"a".repeat(MAX_TEXT)));
        for text in [
            "",
            "test\n",
            "a\rb",
            "a\tb",
            "\x1b[3~",
            "\x7f",
            "\u{85}",
            "\u{2028}",
            "\u{2029}",
            &"ş".repeat(MAX_TEXT),
        ] {
            assert!(!single_line(text));
        }
    }

    #[test]
    fn special_keys_do_not_duplicate_text_input() {
        assert_eq!(control_key(Key::Return, Mods::empty()), Some(vec![13]));
        assert_eq!(control_key(Key::c, Mods::CONTROL_MASK), Some(vec![3]));
        assert_eq!(control_key(Key::Left, Mods::empty()).unwrap(), b"\x1b[D");
        assert_eq!(control_key(Key::a, Mods::empty()), None);
    }
}
