//! The observer owns a VTE display only. It never attaches a PTY to it.
mod control;
mod launcher;
mod map;

use super::{
    Application, ApplicationWindow, Button, Label, Orientation, Pane,
    activity::{self, Activity},
    cli::{Options, valid_session},
    flexible, gdk, glib,
    herdr::{Client, Frame, PaneInfo, Problem, Selection, Update},
    icon, label, logo, note, pango, row,
    tools::TOOLS,
};
use sourceview5::prelude::*;
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};
use vte4::TerminalExt;

struct Observer {
    control: OnceCell<Rc<control::Control>>,
    map: OnceCell<Rc<map::Map>>,
    pages: gtk::Stack,
    rail: Pane,
    notes: Rc<note::Watch>,
    client: RefCell<Client>,
    generation: Cell<u64>,
    next: Cell<Instant>,
    panes: RefCell<Vec<PaneInfo>>,
    buttons: Pane,
    online: Cell<bool>,
    launch: Button,
    search: gtk::SearchEntry,
    all: gtk::ToggleButton,
    needs: gtk::ToggleButton,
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
    fn control(&self) -> &Rc<control::Control> {
        self.control
            .get()
            .expect("control is wired before the first poll")
    }

    fn select(self: &Rc<Self>, session: String, target: Option<Selection>) {
        self.control().reset();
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
            self.online.set(false);
            self.panes.take();
            self.search.set_text("");
            self.all.set_active(true);
            self.connection.set_label("Connecting…");
        }
        self.rebuild();
    }

    fn rebuild(self: &Rc<Self>) {
        if let Some(map) = self.map.get() {
            map.inventory_changed();
        }
        let client = self.client.borrow();
        let selected = client.target.as_ref();
        self.clear.set_visible(selected.is_some());
        let panes = self.panes.borrow();
        let online = self.online.get();
        self.launch.set_sensitive(online && !panes.is_empty());
        self.buttons.set_sensitive(online);
        let attention = panes
            .iter()
            .filter(|p| Activity::from_herdr(&p.status, online).needs_you())
            .count();
        self.all.set_label(&format!("All  {}", panes.len()));
        self.needs.set_label(&if online {
            format!("Needs you  {attention}")
        } else {
            "Needs you  –".into()
        });
        if attention > 0 {
            self.needs.add_css_class("waiting");
        } else {
            self.needs.remove_css_class("waiting");
        }
        let query = self.search.text();
        let only_blocked = self.needs.is_active();
        self.heading
            .set_label(selected.map_or("Terminal", |s| &s.id));
        let focus = self.buttons.focus_child().map(|b| b.widget_name());
        while let Some(child) = self.buttons.first_child() {
            self.buttons.remove(&child);
        }
        for pane in panes.iter() {
            let selected = selected == Some(&pane.target);
            if selected {
                self.heading
                    .set_label(&format!("{}   /   {}", pane.tab, pane.target.id));
            }
            let state = Activity::from_herdr(&pane.status, online);
            let agent = TOOLS
                .iter()
                .find(|tool| tool.agent_kind() == Some(pane.agent.as_str()))
                .map_or(pane.agent.as_str(), |tool| tool.label());
            if (only_blocked && !state.needs_you())
                || !(activity::matches(&query, &pane.tab, agent, &pane.target.id)
                    || activity::matches(&query, &pane.workspace, &pane.agent, &pane.workspace_id))
            {
                continue;
            }
            let button = Button::new();
            button.add_css_class("issue");
            button.set_widget_name(pane.target.terminal.as_deref().unwrap_or_default());
            button.set_tooltip_text(Some(&format!(
                "{}   /   {}   ·   {}",
                pane.workspace, pane.tab, pane.target.id
            )));
            if selected {
                button.add_css_class("active");
            }
            let item = Pane::new(Orientation::Vertical, 5);
            let top = row("pane-info", 8);
            top.append(&flexible(label(&pane.tab, "project-name")));
            let tag = label(state.label(), "issue-state");
            tag.add_css_class(state.css());
            top.append(&tag);
            item.append(&top);
            item.append(&flexible(label(
                &format!(
                    "{}  ·  {}",
                    pane.target.id,
                    if pane.tab.eq_ignore_ascii_case(agent) {
                        &pane.workspace
                    } else {
                        agent
                    }
                ),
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
            if focus.as_ref() == Some(&button.widget_name()) {
                button.grab_focus();
            }
        }
        if self.buttons.first_child().is_none() {
            let message = if !online {
                "Waiting for Herdr"
            } else if panes.is_empty() {
                "Open a workspace in Herdr"
            } else if !query.trim().is_empty() {
                "No matching panes"
            } else {
                "No agent needs you"
            };
            let empty = label(message, "sub");
            empty.set_halign(gtk::Align::Center);
            empty.set_margin_top(20);
            self.buttons.append(&empty);
        }
    }

    fn reconnect(&self) {
        self.control().reset();
        // Preserve the pinned identity and stale frame. Re-discover the socket
        // and invalidate any in-flight poll without launching another process.
        let mut client = self.client.borrow_mut();
        *client = Client::new(client.session.clone(), client.target.clone());
        self.generation.set(self.generation.get() + 1);
        self.next.set(Instant::now());
        self.connection.set_label("Reconnecting…");
        self.set_status("Reconnecting…", "idle");
    }

    fn set_status(&self, message: &str, color: &str) {
        self.status.set_label(message);
        self.status.set_tooltip_text(Some(message));
        self.status.set_css_classes(&["status", color]);
    }

    fn problem(&self, error: Problem) {
        self.control().reset();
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

    fn set_grid(&self, cols: i64, rows: i64) {
        self.grid.set_label(&format!("{} × {}", cols, rows));
        // Size the local canvas to the remote grid. The viewport scrolls
        // independently when the window is smaller than the terminal.
        self.terminal.set_size(cols, rows);
        self.terminal.set_size_request(
            (self.terminal.char_width() * cols) as i32 + 6,
            (self.terminal.char_height() * rows) as i32 + 6,
        );
    }

    fn display(&self, frame: Frame) {
        self.received.set(Some(Instant::now()));
        self.control().verified();
        // Keep checking the pinned identity during control. Only the attached
        // stream may paint the display until the grant ends.
        if self.control().streaming() {
            return;
        }
        self.set_status("Live   ·   Visible screen", "working");
        if self.last.borrow().as_ref() == Some(&frame) {
            return;
        }
        let first = self.last.borrow().is_none();
        self.set_grid(frame.cols, frame.rows);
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
                if self.online.replace(false) {
                    self.rebuild();
                }
                self.problem(e);
                self.next.set(Instant::now() + Duration::from_secs(2));
                return;
            }
            Ok(data) => data,
        };
        self.connection
            .set_label(&format!("{session}  ·  Connected"));
        if !self.online.replace(true) || changed || *self.panes.borrow() != received.panes {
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
                    "Select a pane in Desk or Agent map to view its screen"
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
    let modes = row("views", 2);
    head.append(&modes);
    head.append(&flexible(label("", "sub")));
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
    let lock = icon("changes-prevent");
    head.append(&lock);
    let mode = label("Read only", "sub");
    head.append(&mode);
    head.append(&crate::lab::launcher(app));
    head.append(&crate::redmine_window::launcher(app));
    root.append(&head);

    let body = row("workspace", 0);
    body.set_vexpand(true);
    let pages = gtk::Stack::builder()
        .vexpand(true)
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(180)
        .build();
    pages.add_named(&body, Some("desk"));
    root.append(&pages);
    let rail = Pane::new(Orientation::Vertical, 0);
    rail.set_css_classes(&["rail", "sidebar", "inventory"]);
    rail.set_hexpand(false);
    let section = row("section", 10);
    section.append(&flexible(label("Herdr", "group")));
    let launch = action("+  Start");
    launch.add_css_class("launch-start");
    launch.set_tooltip_text(Some("Start a tool in a new Herdr tab"));
    section.append(&launch);
    rail.append(&section);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Find pane or tool")
        .build();
    search.add_css_class("issue-search");
    search.set_tooltip_text(Some("Search panes, agents and workspaces  ·  Ctrl K"));
    rail.append(&search);
    let filters = row("agent-filters", 4);
    let all = gtk::ToggleButton::with_label("All");
    let needs = gtk::ToggleButton::with_label("Needs you");
    needs.set_group(Some(&all));
    all.set_active(true);
    all.set_hexpand(true);
    needs.set_hexpand(true);
    filters.append(&all);
    filters.append(&needs);
    rail.append(&filters);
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
    let reconnect = action("Reconnect");
    reconnect.set_tooltip_text(Some("Refresh this session and keep the selected terminal"));
    line.append(&reconnect);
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
    terminal.set_cursor_blink_mode(vte4::CursorBlinkMode::Off);
    terminal.set_color_cursor(Some(&gdk::RGBA::parse("#ffbd75").unwrap()));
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
    notes.card.set_width_request(365);
    split.set_end_child(Some(&notes.card));
    body.append(&split);
    let foot = row("footer", 12);
    let hint = flexible(label("", "hint"));
    foot.append(&hint);
    foot.append(&label("Ctrl M    Map", "hint"));
    foot.append(&label("Ctrl K    Find", "hint"));
    foot.append(&label("Ctrl Q    Close observer", "hint"));
    root.append(&foot);

    let view = Rc::new(Observer {
        control: OnceCell::new(),
        map: OnceCell::new(),
        pages,
        rail,
        notes,
        client: RefCell::new(Client::new(
            opts.session,
            opts.pane.map(|id| Selection { id, terminal: None }),
        )),
        generation: Cell::new(0),
        next: Cell::new(Instant::now()),
        panes: RefCell::default(),
        buttons,
        online: Cell::new(false),
        launch,
        search,
        all,
        needs,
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
    let control = control::Control::mount(&view, &win, &card, &bottom, lock, mode, hint);
    view.control.set(control).ok().unwrap();
    // A click anywhere in the note card ends terminal input, including
    // non-focusable buttons and text selections.
    let clicks = gtk::GestureClick::new();
    clicks.set_button(0);
    clicks.set_propagation_phase(gtk::PropagationPhase::Capture);
    let control = Rc::downgrade(view.control());
    clicks.connect_pressed(move |_, _, _, _| {
        if let Some(ctl) = control.upgrade() {
            ctl.release("Editing notes   ·   Terminal input off");
        }
    });
    view.notes.card.add_controller(clicks);
    let notes = Rc::downgrade(&view.notes);
    win.connect_close_request(move |win| {
        notes
            .upgrade()
            .map_or(glib::Propagation::Proceed, |notes| notes.close_request(win))
    });
    let graph = map::Map::mount(&view, &win, &modes);
    view.map.set(graph).ok().unwrap();
    let parent = win.downgrade();
    view.launch.connect_clicked(move |_| {
        if let (Some(view), Some(win)) = (weak.upgrade(), parent.upgrade()) {
            launcher::open(&view, &win);
        }
    });
    let weak = Rc::downgrade(&view);
    reconnect.connect_clicked(move |_| {
        if let Some(view) = weak.upgrade() {
            view.reconnect();
        }
    });
    let weak = Rc::downgrade(&view);
    view.needs.connect_toggled(move |_| {
        if let Some(view) = weak.upgrade() {
            view.rebuild();
        }
    });
    let weak = Rc::downgrade(&view);
    view.search.connect_changed(move |_| {
        if let Some(view) = weak.upgrade() {
            view.rebuild();
        }
    });
    let weak = Rc::downgrade(&view);
    view.search.connect_activate(move |_| {
        if let Some(view) = weak.upgrade()
            && let Some(first) = view.buttons.first_child().and_downcast::<Button>()
            && first.is_sensitive()
        {
            first.emit_clicked();
        }
    });
    let find = gtk::gio::SimpleAction::new("find-pane", None);
    let weak = Rc::downgrade(&view);
    find.connect_activate(move |_, _| {
        if let Some(view) = weak.upgrade() {
            if let Some(map) = view.map.get()
                && map.find()
            {
                return;
            }
            if let Some(map) = view.map.get() {
                map.desk();
            }
            view.search.grab_focus();
            view.search.select_region(0, -1);
        }
    });
    win.add_action(&find);
    app.set_accels_for_action("win.find-pane", &["<Control>k"]);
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
        view.control().reset();
        view.generation.set(view.generation.get() + 1);
        view.last.take();
        view.terminal.reset(true, true);
    });
    win.set_focus_visible(false);
    connect_focus.grab_focus();
    win.present();
}
