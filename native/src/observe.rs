//! The observer owns a VTE display only. It never attaches a PTY to it.
use super::{
    Application, ApplicationWindow, Button, Label, Orientation, Pane,
    cli::{Options, valid_session},
    flexible, gdk, glib,
    herdr::{Client, Frame, PaneInfo, Problem, Selection, Update},
    icon, label, logo, note, pango, row,
};
use sourceview5::prelude::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use vte4::TerminalExt;

struct Observer {
    client: RefCell<Client>,
    generation: Cell<u64>,
    next: Cell<Instant>,
    panes: RefCell<Vec<PaneInfo>>,
    buttons: Pane,
    count: Label,
    heading: Label,
    status: Label,
    grid: Label,
    connection: Label,
    empty: Label,
    screens: gtk::Stack,
    terminal: vte4::Terminal,
    clear: Button,
    last: RefCell<Option<Frame>>,
    received: Cell<Option<Instant>>,
    scroll: gtk::ScrolledWindow,
}

impl Observer {
    fn select(self: &Rc<Self>, session: String, target: Option<Selection>) {
        // Ignore any old session's in-flight reply. Never show a frame from a
        // previous selection under the new title, even during a disconnect.
        self.generation.set(self.generation.get() + 1);
        self.next.set(Instant::now());
        let switched = self.client.borrow().session != session;
        self.client.replace(Client::new(session, target));
        self.last.take();
        self.received.set(None);
        self.terminal.reset(true, true);
        self.terminal.set_input_enabled(false);
        self.grid.set_label("");
        self.screens.set_visible_child_name("empty");
        self.empty.set_label("Waiting for Herdr…");
        self.set_status("Connecting…", "idle");
        if switched {
            self.panes.take();
            self.connection.set_label("Connecting…");
        }
        self.rebuild();
    }

    fn rebuild(self: &Rc<Self>) {
        let client = self.client.borrow();
        let selected = client.target.as_ref();
        self.clear.set_visible(selected.is_some());
        let panes = self.panes.borrow();
        self.count.set_label(&panes.len().to_string());
        self.heading
            .set_label(selected.map_or("Terminal", |s| &s.id));
        while let Some(child) = self.buttons.first_child() {
            self.buttons.remove(&child);
        }
        for pane in panes.iter() {
            let button = Button::new();
            button.add_css_class("issue");
            if selected == Some(&pane.target) {
                button.add_css_class("active");
                self.heading
                    .set_label(&format!("{}   /   {}", pane.tab, pane.target.id));
            }
            let item = Pane::new(Orientation::Vertical, 5);
            let agent = match pane.agent.as_str() {
                "claude" => "Claude Code",
                "codex" => "Codex",
                "agy" => "Antigravity",
                "gemini" => "Gemini",
                other => other,
            };
            let top = row("pane-info", 8);
            top.append(&flexible(label(&pane.tab, "project-name")));
            let (status, color) = match pane.status.as_str() {
                "unknown" if pane.agent == "Shell" => ("", "idle"),
                "working" => ("Working", "working"),
                "blocked" => ("Needs you", "attention"),
                "done" => ("Done", "working"),
                "idle" => ("Idle", "idle"),
                _ => ("Unknown", "idle"),
            };
            let tag = label(status, "issue-state");
            tag.add_css_class(color);
            top.append(&tag);
            item.append(&top);
            item.append(&flexible(label(
                &format!("{}    ·    {}", pane.target.id, agent),
                "id",
            )));
            button.set_child(Some(&item));
            let target = pane.target.clone();
            let weak = Rc::downgrade(self);
            let session = client.session.clone();
            button.connect_clicked(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.select(session.clone(), Some(target.clone()));
                }
            });
            self.buttons.append(&button);
        }
    }

    fn set_status(&self, message: &str, color: &str) {
        self.status.set_label(message);
        self.status.set_tooltip_text(Some(message));
        self.status.set_css_classes(&["status", color]);
    }

    fn problem(&self, error: Problem) {
        if let Some(last) = self.received.get() {
            self.set_status(
                &format!(
                    "Stale · {}s ago    /    {}",
                    last.elapsed().as_secs(),
                    error.message()
                ),
                "attention",
            );
        } else {
            self.empty.set_label(error.message());
            self.set_status("Waiting for a screen", "attention");
        }
    }

    fn display(&self, frame: Frame) {
        self.received.set(Some(Instant::now()));
        self.set_status("Live   ·   Visible screen", "working");
        if self.last.borrow().as_ref() == Some(&frame) {
            return;
        }
        let first = self.last.borrow().is_none();
        self.grid
            .set_label(&format!("{} × {}", frame.cols, frame.rows));
        // Size the local canvas to the remote grid. The viewport scrolls
        // independently when the window is smaller than the terminal.
        self.terminal.set_size(frame.cols, frame.rows);
        self.terminal.set_size_request(
            (self.terminal.char_width() * frame.cols) as i32 + 6,
            (self.terminal.char_height() * frame.rows) as i32 + 6,
        );
        self.screens.set_visible_child_name("screen");
        self.terminal
            .feed(format!("\x1b[2J\x1b[H\x1b[3J\x1b[?25l{}", frame.text).as_bytes());
        self.last.replace(Some(frame));
        if first {
            self.scroll.hadjustment().set_value(0.);
            self.scroll.vadjustment().set_value(0.);
        }
    }

    fn update(self: &Rc<Self>, result: Result<Update, Problem>, changed: bool) {
        let session = self.client.borrow().session.clone();
        let received = match result {
            Err(e) => {
                self.connection.set_label(&format!("{session}  ·  Offline"));
                self.buttons.set_sensitive(false);
                self.problem(e);
                self.next.set(Instant::now() + Duration::from_secs(2));
                return;
            }
            Ok(data) => data,
        };
        self.connection
            .set_label(&format!("{session}  ·  Connected"));
        self.buttons.set_sensitive(true);
        if changed || *self.panes.borrow() != received.panes {
            self.panes.replace(received.panes);
            self.rebuild();
        }
        let delay = match received.screen {
            Ok(Some(frame)) => {
                self.display(frame);
                500
            }
            Ok(None) => {
                self.empty.set_label(if self.panes.borrow().is_empty() {
                    "No panes in this session"
                } else {
                    "Select a pane to view its screen"
                });
                self.set_status("No pane selected", "idle");
                1200
            }
            Err(e) => {
                self.problem(e);
                1200
            }
        };
        self.next.set(Instant::now() + Duration::from_millis(delay));
    }

    fn start(self: &Rc<Self>) {
        self.rebuild();
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            loop {
                // One outstanding poll at most. Never hold a strong widget
                // reference across the await, including during a slow reconnect.
                let Some(view) = weak.upgrade() else { break };
                if view.next.get() > Instant::now() {
                    drop(view);
                    glib::timeout_future(Duration::from_millis(100)).await;
                    continue;
                }
                let generation = view.generation.get();
                let mut client = view.client.borrow().clone();
                drop(view);
                let job = gtk::gio::spawn_blocking(move || {
                    let result = client.poll();
                    (client, result)
                })
                .await;
                let Some(view) = weak.upgrade() else { break };
                if generation != view.generation.get() {
                    continue;
                }
                if let Ok((client, result)) = job {
                    let changed = view.client.borrow().target != client.target;
                    view.client.replace(client);
                    view.update(result, changed);
                } else {
                    view.update(Err(Problem::Disconnected), false);
                }
            }
        });
    }
}

fn action(text: &str) -> Button {
    let b = Button::with_label(text);
    b.set_valign(gtk::Align::Center);
    b.add_css_class("notes-toggle");
    b
}

pub fn open(app: &Application, opts: Options) {
    let win = ApplicationWindow::builder()
        .application(app)
        .title("Workbench · Live observer")
        .default_width(1570)
        .default_height(944)
        .build();
    win.add_css_class("workbench");
    let root = Pane::new(Orientation::Vertical, 0);
    win.set_child(Some(&root));
    let head = row("head", 12);
    head.append(&logo());
    head.append(&label("Workbench", "brand"));
    head.append(&flexible(label(" /    Live observer", "sub")));
    head.append(&label("Session", "sub"));
    let session = gtk::Entry::builder()
        .text(&opts.session)
        .max_length(129)
        .width_chars(14)
        .build();
    session.add_css_class("session-name");
    head.append(&session);
    let connect = action("Connect");
    connect.set_tooltip_text(Some("List panes in a local Herdr session"));
    head.append(&connect);
    head.append(&icon("changes-prevent"));
    head.append(&label("Read only", "sub"));
    head.append(&crate::lab::launcher(app));
    head.append(&crate::redmine_window::launcher(app));
    root.append(&head);

    let body = row("workspace", 0);
    body.set_vexpand(true);
    root.append(&body);
    let rail = Pane::new(Orientation::Vertical, 0);
    rail.set_css_classes(&["rail", "sidebar", "inventory"]);
    rail.set_hexpand(false);
    let section = row("section", 10);
    section.append(&flexible(label("Herdr", "group")));
    let count = label("", "sub");
    section.append(&count);
    rail.append(&section);
    let buttons = Pane::new(Orientation::Vertical, 4);
    rail.append(
        &gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&buttons)
            .build(),
    );
    let connection = flexible(label("Connecting…", "sub"));
    let line = row("repo", 8);
    line.append(&icon("network-wired"));
    line.append(&connection);
    rail.append(&line);
    body.append(&rail);

    let split = gtk::Paned::new(Orientation::Horizontal);
    split.set_hexpand(true);
    split.add_css_class("split");
    split.set_resize_end_child(false);
    split.set_shrink_end_child(false);
    split.set_shrink_start_child(false);
    let card = Pane::new(Orientation::Vertical, 0);
    card.set_css_classes(&["terminal", "card"]);
    card.set_width_request(330);
    let bar = row("bar", 10);
    bar.append(&icon("utilities-terminal"));
    let heading = flexible(label("Terminal", "group"));
    bar.append(&heading);
    let clear = action("Stop viewing");
    bar.append(&clear);
    card.append(&bar);

    let screens = gtk::Stack::new();
    screens.set_vexpand(true);
    let empty = label("Waiting for Herdr…", "sub");
    empty.set_halign(gtk::Align::Center);
    screens.add_named(&empty, Some("empty"));
    let terminal = vte4::Terminal::new();
    terminal.set_input_enabled(false);
    terminal.set_audible_bell(false);
    terminal.set_scrollback_lines(0);
    terminal.set_font(Some(&pango::FontDescription::from_string(
        "JetBrains Mono 10.5",
    )));
    terminal.set_color_background(&gdk::RGBA::parse("#0f151d").unwrap());
    terminal.set_color_foreground(&gdk::RGBA::parse("#edf3f9").unwrap());
    let viewport = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    viewport.set_child(Some(&terminal));
    let scroll = gtk::ScrolledWindow::builder().child(&viewport).build();
    scroll.add_css_class("inset");
    screens.add_named(&scroll, Some("screen"));
    card.append(&screens);
    let bottom = row("bar-bottom", 10);
    bottom.append(&icon("view-refresh"));
    let status = flexible(label("Connecting…", "status"));
    bottom.append(&status);
    let grid = label("", "id");
    bottom.append(&grid);
    card.append(&bottom);
    split.set_start_child(Some(&card));
    let notes = note::pane(opts.note);
    notes.set_width_request(365);
    split.set_end_child(Some(&notes));
    body.append(&split);
    let foot = row("footer", 12);
    foot.append(&flexible(label(
        "Only the selected pane and note are displayed. No input or resize is sent.",
        "hint",
    )));
    foot.append(&label("Ctrl Q    Close observer", "hint"));
    root.append(&foot);

    let view = Rc::new(Observer {
        client: RefCell::new(Client::new(
            opts.session,
            opts.pane.map(|id| Selection { id, terminal: None }),
        )),
        generation: Cell::new(0),
        next: Cell::new(Instant::now()),
        panes: RefCell::default(),
        buttons,
        count,
        heading,
        status,
        grid,
        connection,
        empty,
        screens,
        terminal,
        clear,
        last: RefCell::default(),
        received: Cell::new(None),
        scroll,
    });
    let weak = Rc::downgrade(&view);
    view.clear.connect_clicked(move |_| {
        if let Some(v) = weak.upgrade() {
            let session = v.client.borrow().session.clone();
            v.select(session, None);
        }
    });
    let weak = Rc::downgrade(&view);
    let name = session.clone();
    connect.connect_clicked(move |_| {
        if let Some(v) = weak.upgrade() {
            v.select(name.text().into(), None);
        }
    });
    let submit = connect.clone();
    session.connect_activate(move |_| {
        if submit.is_sensitive() {
            submit.emit_clicked();
        }
    });
    let connect_focus = connect.clone();
    session.connect_changed(move |s| {
        let valid = valid_session(&s.text());
        connect.set_sensitive(valid);
        if valid {
            s.remove_css_class("error");
        } else {
            s.add_css_class("error");
        }
    });
    let quit = gtk::gio::SimpleAction::new("close-observer", None);
    let weak = win.downgrade();
    quit.connect_activate(move |_, _| {
        if let Some(win) = weak.upgrade() {
            win.close();
        }
    });
    win.add_action(&quit);
    app.set_accels_for_action("win.close-observer", &["<Control>q"]);
    if gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()) {
        win.add_css_class("revealed");
    }
    view.start();
    // The window owns the only long-lived strong reference to this state.
    win.connect_destroy(move |_| {
        view.generation.set(view.generation.get() + 1);
        view.last.take();
        view.terminal.reset(true, true);
    });
    win.set_focus_visible(false);
    connect_focus.grab_focus();
    win.present();
}
