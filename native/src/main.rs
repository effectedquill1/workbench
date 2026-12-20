use gtk::{
    Application, ApplicationWindow, Box as Pane, Button, Label, Orientation, gdk, glib, pango,
};
use sourceview5::prelude::*;
use std::{cell::Cell, rc::Rc, time::Duration};
use vte4::TerminalExt;

const PEACH: &str = "\x1b[38;2;255;180;132m";
const MINT: &str = "\x1b[38;2;144;215;185m";
const VIOLET: &str = "\x1b[38;2;190;168;239m";
const GREY: &str = "\x1b[38;2;164;167;175m";
const END: &str = "\x1b[0m";
const AGENTS: [&str; 3] = ["Claude Code", "Codex", "Fish"];

mod activity;
mod cli;
mod fixtures;
mod gate;
mod geometry;
mod herdr;
mod keys;
mod lab;
mod note;
mod observe;
mod pty;
mod redmine_window;
mod sandbox;
mod screen;
mod tools;
mod wire;
use fixtures::{ISSUES, Issue};

// Draw the same angular monogram at any display scale.
fn logo() -> gtk::DrawingArea {
    let mark = gtk::DrawingArea::builder()
        .content_width(36)
        .content_height(34)
        .build();
    mark.set_draw_func(|_, c, w, h| {
        c.translate((w - 36) as f64 / 2.0, (h - 34) as f64 / 2.0);
        c.set_line_join(gtk::cairo::LineJoin::Round);
        c.set_line_cap(gtk::cairo::LineCap::Round);
        c.set_line_width(3.0);
        c.set_source_rgb(0.93, 0.95, 0.98);
        c.move_to(3.0, 8.0);
        c.line_to(10.0, 27.0);
        c.line_to(22.0, 4.0);
        c.line_to(15.0, 4.0);
        c.line_to(10.0, 14.0);
        c.move_to(33.0, 8.0);
        c.line_to(25.0, 27.0);
        c.line_to(19.0, 16.0);
        let _ = c.stroke();
    });
    mark
}

fn icon(name: &str) -> gtk::Image {
    gtk::Image::from_icon_name(&format!("{name}-symbolic"))
}

fn label(text: &str, class: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l.add_css_class(class);
    l
}

fn row(class: &str, gap: i32) -> Pane {
    let p = Pane::new(Orientation::Horizontal, gap);
    p.add_css_class(class);
    p
}

fn flexible(l: Label) -> Label {
    l.set_hexpand(true);
    l.set_ellipsize(pango::EllipsizeMode::End);
    l
}

impl Issue {
    fn note(&self) -> sourceview5::Buffer {
        let b = sourceview5::Buffer::new(None);
        b.set_language(
            sourceview5::LanguageManager::default()
                .language("markdown")
                .as_ref(),
        );
        b.set_highlight_syntax(false);
        b.set_style_scheme(
            sourceview5::StyleSchemeManager::default()
                .scheme("Adwaita-dark")
                .as_ref(),
        );
        b.set_text(&format!("# {}\n\n{}\n\n## Test checklist\n\n- [x] Reproduce the issue\n- [ ] {}\n- [ ] Review the patch\n\n## Working notes\n\n{}\n\nStart in `{}`.\n\n",self.title,self.hint,self.test,self.draft,self.file));
        let heading = gtk::TextTag::builder()
            .foreground("#d1bcfb")
            .weight(650)
            .build();
        let checked = gtk::TextTag::builder()
            .foreground("#a9b7c5")
            .strikethrough(true)
            .build();
        b.tag_table().add(&heading);
        b.tag_table().add(&checked);
        let mark_lines = move |buffer: &sourceview5::Buffer| {
            let (start, end) = buffer.bounds();
            buffer.remove_tag(&heading, &start, &end);
            buffer.remove_tag(&checked, &start, &end);
            let mut line = start;
            loop {
                let mut until = line;
                if !until.ends_line() {
                    until.forward_to_line_end();
                }
                let text = buffer.text(&line, &until, false);
                if text.starts_with('#') {
                    buffer.apply_tag(&heading, &line, &until);
                }
                if text.starts_with("- [x] ") {
                    buffer.apply_tag(&checked, &line, &until);
                }
                if !line.forward_line() {
                    break;
                }
            }
        };
        mark_lines(&b);
        b.connect_changed(mark_lines);
        b.place_cursor(&b.start_iter());
        b
    }

    fn screen(&self, agent: usize) -> String {
        let dir = format!("{MINT}~/Projects/{}{END}", self.repo);
        let file = format!("{VIOLET}{}{END}", self.file);
        let request = format!("#{}  {}", self.id, self.title);
        let response = match agent {
            0 => format!(
                "{PEACH}✳  Claude Code{END}   {GREY}·{END}   {dir}\n\n{GREY}❯{END}  {request}\n\n{MINT}●{END}  Read {file}\n   {GREY}└ Found the relevant code.{END}\n\n{MINT}●{END}  Inspect regression tests\n   {GREY}└ 3 test cases found{END}\n\n{PEACH}✳{END}  Writing a test\n   {}",
                self.test
            ),
            1 => format!(
                "{VIOLET}◇  Codex{END}   {GREY}·{END}   {dir}\n\n{GREY}›{END}  Review {request}\n\n{MINT}✓{END}  Inspected {file}\n\n{}\n\n{VIOLET}Suggested test{END}\n{}.",
                self.hint, self.test
            ),
            _ => format!(
                "{dir}  {VIOLET}main{END}\n{MINT}❯{END} git status --short --branch\n## main...origin/main\n\n{MINT}❯{END} git ls-files {}\n{file}",
                self.file
            ),
        };
        format!("\x1b[2J\x1b[H\x1b[3J\x1b[?25l{response}\n\n{PEACH}❯{END} ").replace('\n', "\r\n")
    }
}

/// What the offline preview prints for one VTE commit while the user holds control.
/// Nothing is executed. Escape sequences are dropped and control characters filtered,
/// so pasted or typed input can never move the cursor, set a title or touch the clipboard.
fn local_echo(data: &str) -> Option<String> {
    if data.starts_with('\x1b') {
        return None;
    }
    Some(match data {
        "\r" | "\n" => format!("\r\n{GREY}Preview only · nothing executed{END}\r\n{PEACH}❯{END} "),
        "\x7f" | "\x08" => "\x08 \x08".to_owned(),
        _ => data.chars().filter(|c| !c.is_control()).collect(),
    })
}

struct Desk {
    issue: Cell<usize>,
    sessions: [Cell<usize>; ISSUES.len()],
    control: Cell<bool>,
    timer: Cell<Option<glib::SourceId>>,
    issues: Vec<Button>,
    issue_states: Vec<Label>,
    folders: Vec<(Pane, &'static str)>,
    empty: Pane,
    search: gtk::SearchEntry,
    role: Label,
    session_status: Label,
    words: Label,
    tabs: Vec<Button>,
    notes: [sourceview5::Buffer; ISSUES.len()],
    title: Label,
    crumb: Label,
    path: Label,
    filename: Label,
    status: Label,
    take: Button,
    release: Button,
    terminal: vte4::Terminal,
    pane: Pane,
    editor: sourceview5::View,
    focus_view: Cell<bool>,
    notes_open: Cell<bool>,
    desk_split: Cell<i32>,
    views: [Button; 2],
    rail: gtk::Revealer,
    split: gtk::Paned,
    right: Pane,
    notes_toggle: Button,
}

impl Desk {
    fn filter(&self) {
        let text = self.search.text();
        let mut count = 0;
        for (item, button) in ISSUES.iter().zip(&self.issues) {
            let matched = item.matches(text.as_str());
            button.set_visible(matched);
            count += usize::from(matched);
        }
        for (row, project) in &self.folders {
            row.set_visible(
                ISSUES
                    .iter()
                    .any(|item| item.project == *project && item.matches(text.as_str())),
            );
        }
        self.empty.set_visible(count == 0);
    }

    fn update_role(&self) {
        let owner = if self.control.get() {
            "Terminal preview"
        } else if self.editor.has_focus() {
            "Obsidian note"
        } else if self.search.has_focus() || self.search.has_css_class("filtering") {
            "Issue search"
        } else {
            "Navigation"
        };
        self.role.set_label(owner);
        if self.control.get() {
            self.role.add_css_class("echo")
        } else {
            self.role.remove_css_class("echo")
        }
    }

    fn update_count(&self) {
        let note = &self.notes[self.issue.get()];
        let count = note
            .text(&note.start_iter(), &note.end_iter(), false)
            .split_whitespace()
            .filter(|word| word.chars().any(char::is_alphanumeric))
            .count();
        self.words.set_label(&format!(
            "{} {}",
            count,
            if count == 1 { "word" } else { "words" }
        ));
    }

    fn show(self: &Rc<Self>, idx: usize, session: usize) {
        self.set_control(false);
        self.issue.set(idx);
        if !self.search.text().is_empty() {
            self.search.set_text("");
        }
        self.sessions[idx].set(session);
        for (list, selected) in [(&self.issues, idx), (&self.tabs, session)] {
            for (i, b) in list.iter().enumerate() {
                if i == selected {
                    b.add_css_class("active")
                } else {
                    b.remove_css_class("active")
                }
            }
        }
        let item = &ISSUES[idx];
        self.crumb
            .set_label(&format!("{}    /    #{}", item.project, item.id));
        self.title.set_label(item.title);
        let status = if item.agent == session {
            item.status
        } else {
            "Idle"
        };
        self.session_status.set_label(status);
        for (n, item) in ISSUES.iter().enumerate() {
            let status = if self.sessions[n].get() == item.agent {
                item.status
            } else {
                "Idle"
            };
            let l = &self.issue_states[n];
            l.set_label(status);
            l.set_css_classes(&[
                "issue-state",
                match status {
                    "Working" => "working",
                    "Needs you" => "attention",
                    _ => "idle",
                },
            ]);
        }
        self.session_status.set_css_classes(&[
            "status",
            match status {
                "Working" => "working",
                "Needs you" => "attention",
                _ => "idle",
            },
        ]);
        self.update_count();
        self.path.set_label(&format!("~/Projects/{}", item.repo));
        self.filename.set_label(&format!("Notes / {}.md", item.id));
        self.editor.set_buffer(Some(&self.notes[idx]));
        self.terminal.reset(true, true);
        self.terminal.feed(item.screen(session).as_bytes());
    }

    fn renew_timer(self: &Rc<Self>) {
        if let Some(source) = self.timer.take() {
            source.remove();
        }
        if self.control.get() {
            let weak = Rc::downgrade(self);
            self.timer.set(Some(glib::timeout_add_local_once(
                Duration::from_secs(60),
                move || {
                    if let Some(d) = weak.upgrade() {
                        d.timer.take();
                        d.set_control(false);
                        d.status.set_label("Viewing   /   Released after 60 s idle");
                    }
                },
            )));
        }
    }

    fn set_control(self: &Rc<Self>, active: bool) {
        self.control.set(active);
        self.renew_timer();
        self.take.set_visible(!active);
        self.release.set_visible(active);
        self.terminal.set_input_enabled(active);
        if active {
            self.terminal.grab_focus();
            self.terminal.feed(b"\x1b[?25h");
            self.pane.add_css_class("typing");
            self.status
                .set_label("Typing locally    ·    Shift + Esc to release");
        } else {
            self.terminal.feed(b"\x1b[?25l");
            self.pane.remove_css_class("typing");
            self.status.set_label("Viewing    ·    Input off");
        }
        self.update_role();
    }

    /// Desk shows issues, terminal and note. Focus gives the terminal the full width and
    /// keeps the note as an optional drawer. Any view change revokes terminal input first.
    fn set_view(self: &Rc<Self>, focus: bool) {
        self.set_control(false);
        if focus == self.focus_view.get() {
            return;
        }
        if focus {
            self.desk_split.set(self.split.position());
        }
        self.focus_view.set(focus);
        for (i, b) in self.views.iter().enumerate() {
            if (i == 1) == focus {
                b.add_css_class("active")
            } else {
                b.remove_css_class("active")
            }
        }
        self.rail.set_reveal_child(!focus);
        self.notes_toggle.set_visible(focus);
        self.apply_notes();
    }

    fn apply_notes(&self) {
        let focus = self.focus_view.get();
        let open = self.notes_open.get();
        self.right.set_visible(!focus || open);
        if open {
            self.notes_toggle.add_css_class("active")
        } else {
            self.notes_toggle.remove_css_class("active")
        }
        if !focus {
            self.split.set_position(self.desk_split.get());
        } else if open {
            // A narrower drawer than on Desk; observers never resize a live session.
            self.split
                .set_position((self.split.width() - 440).max(self.desk_split.get()));
        }
    }
}

fn install_style() {
    let css = gtk::CssProvider::new();
    let skyline = glib::base64_encode(include_bytes!("../../assets/harbor.svg"));
    css.load_from_string(&include_str!("style.css").replace("DUSK_BASE64", &skyline));
    gtk::style_context_add_provider_for_display(
        &gdk::Display::default().unwrap(),
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn build(app: &Application) {
    let win = ApplicationWindow::builder()
        .application(app)
        .title("Workbench 3 · Native preview")
        .default_width(1570)
        .default_height(944)
        .build();
    win.add_css_class("workbench");
    let layout = Pane::new(Orientation::Vertical, 0);
    win.set_child(Some(&layout));

    let head = row("head", 12);
    head.append(&logo());
    head.append(&label("Workbench 3", "brand"));
    head.append(&flexible(label(" /    Native preview", "sub")));
    let switcher = row("views", 2);
    let views = ["Desk", "Focus"].map(|name| {
        let b = Button::with_label(name);
        b.add_css_class("view");
        b.set_focus_on_click(false);
        switcher.append(&b);
        b
    });
    views[0].add_css_class("active");
    views[0].set_tooltip_text(Some("Issues, terminal and note"));
    views[1].set_tooltip_text(Some("Terminal at full width. Notes on request."));
    head.append(&switcher);
    let spacer = label("", "sub");
    spacer.set_hexpand(true);
    head.append(&spacer);
    head.append(&icon("network-offline"));
    head.append(&label("Offline sample", "sub"));
    let live = Button::with_label("Observe live");
    live.add_css_class("notes-toggle");
    live.set_tooltip_text(Some("Open Herdr and Markdown with terminal input off"));
    let application = app.downgrade();
    live.connect_clicked(move |_| {
        if let Some(app) = application.upgrade() {
            observe::open(&app, cli::Options::default());
        }
    });
    head.append(&live);
    head.append(&lab::launcher(app));
    head.append(&redmine_window::launcher(app));
    layout.append(&head);

    let body = row("workspace", 0);
    layout.append(&body);
    let sidebar = Pane::new(Orientation::Vertical, 0);
    sidebar.add_css_class("sidebar");
    sidebar.set_hexpand(false);
    let section = row("section", 10);
    section.append(&flexible(label("Redmine", "group")));
    section.append(&label("6 issues", "sub"));
    sidebar.append(&section);
    let search = gtk::SearchEntry::new();
    search.add_css_class("issue-search");
    search.set_search_delay(0);
    search.set_placeholder_text(Some("Find project or issue"));
    search.set_tooltip_text(Some("Search name, number or status   /"));
    sidebar.append(&search);
    let listing = Pane::new(Orientation::Vertical, 2);
    let mut issues = vec![];
    let mut issue_states = vec![];
    let mut folders = vec![];
    for (i, item) in ISSUES.iter().enumerate() {
        if i == 0 || item.project != ISSUES[i - 1].project {
            let r = row("project", 10);
            r.append(&icon("folder"));
            r.append(&flexible(label(item.project, "project-name")));
            listing.append(&r);
            folders.push((r, item.project));
        }
        let b = Button::new();
        b.add_css_class("issue");
        let info = Pane::new(Orientation::Vertical, 4);
        let refline = row("refline", 8);
        refline.append(&flexible(label(&format!("#{}", item.id), "id")));
        let state = label(item.status, "issue-state");
        state.add_css_class(match item.status {
            "Working" => "working",
            "Needs you" => "attention",
            _ => "idle",
        });
        refline.append(&state);
        issue_states.push(state);
        info.append(&refline);
        info.append(&flexible(label(item.title, "subject")));
        b.set_child(Some(&info));
        listing.append(&b);
        issues.push(b);
    }
    let empty = Pane::new(Orientation::Vertical, 14);
    empty.add_css_class("empty");
    empty.set_visible(false);
    empty.append(&label("No matching issues", "project-name"));
    let clear = Button::with_label("Clear search");
    clear.add_css_class("clear");
    empty.append(&clear);
    listing.append(&empty);
    let scroll_issues = gtk::ScrolledWindow::builder()
        .child(&listing)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    sidebar.append(&scroll_issues);
    let repo = row("repo", 9);
    repo.append(&icon("folder-open"));
    repo.append(&label("Repository", "sub"));
    sidebar.append(&repo);
    let path = label("", "filepath");
    sidebar.append(&path);
    let rail = gtk::Revealer::builder()
        .child(&sidebar)
        .reveal_child(true)
        .transition_type(gtk::RevealerTransitionType::SlideRight)
        .transition_duration(220)
        .build();
    rail.add_css_class("rail");
    body.append(&rail);

    let content = Pane::new(Orientation::Vertical, 0);
    content.add_css_class("content");
    let crumb = label("", "crumb");
    let title = flexible(label("", "headline"));
    let horizon = Pane::new(Orientation::Vertical, 7);
    horizon.add_css_class("horizon");
    horizon.append(&crumb);
    horizon.append(&title);
    content.append(&horizon);
    body.append(&content);

    let split = gtk::Paned::new(Orientation::Horizontal);
    split.set_hexpand(true);
    split.set_vexpand(true);
    split.set_position(731);
    split.add_css_class("split");
    split.set_shrink_start_child(false);
    split.set_shrink_end_child(false);
    content.append(&split);

    let pane = Pane::new(Orientation::Vertical, 0);
    pane.add_css_class("terminal");
    pane.set_overflow(gtk::Overflow::Hidden);
    pane.add_css_class("card");
    pane.set_size_request(365, -1);
    let h = row("bar", 10);
    h.append(&label(">_", "prompt"));
    h.append(&flexible(label("Herdr", "group")));
    let session_status = label("Working", "status");
    h.append(&session_status);
    let notes_toggle = Button::with_label("Notes");
    notes_toggle.add_css_class("notes-toggle");
    notes_toggle.set_focus_on_click(false);
    notes_toggle.set_valign(gtk::Align::Center);
    notes_toggle.set_tooltip_text(Some("Show or hide the note drawer"));
    notes_toggle.set_visible(false);
    h.append(&notes_toggle);
    pane.append(&h);
    let tabrow = row("tabs", 5);
    let tabs = AGENTS
        .iter()
        .map(|name| {
            let b = Button::with_label(name);
            b.add_css_class("tab");
            tabrow.append(&b);
            b
        })
        .collect();
    pane.append(&tabrow);
    let terminal = vte4::Terminal::new();
    terminal.set_size(65, 20);
    terminal.set_hexpand(true);
    terminal.set_vexpand(true);
    terminal.set_font(Some(&pango::FontDescription::from_string(
        "JetBrains Mono 11.5",
    )));
    terminal.set_cell_height_scale(1.16);
    terminal.set_color_background(&gdk::RGBA::parse("#0f151d").unwrap());
    terminal.set_color_foreground(&gdk::RGBA::parse("#f2f6fa").unwrap());
    terminal.set_color_cursor(Some(&gdk::RGBA::parse("#ffb484").unwrap()));
    terminal.set_audible_bell(false);
    let inset = row("inset", 0);
    inset.append(&terminal);
    pane.append(&inset);
    let bottom = row("bar-bottom", 8);
    let status = flexible(label("", "sub"));
    bottom.append(&icon("input-keyboard"));
    bottom.append(&status);
    // Separate actions so a focus loss before a Release click cannot reacquire control.
    let take = Button::with_label("Take control");
    let release = Button::with_label("Release");
    take.add_css_class("take");
    release.add_css_class("release");
    release.set_visible(false);
    for action in [&take, &release] {
        action.set_focus_on_click(false);
        action.set_valign(gtk::Align::Center);
        bottom.append(action);
    }
    pane.append(&bottom);
    split.set_start_child(Some(&pane));

    let right = Pane::new(Orientation::Vertical, 0);
    right.set_overflow(gtk::Overflow::Hidden);
    right.add_css_class("card");
    right.add_css_class("notes");
    right.set_size_request(285, -1);
    let notehead = row("bar", 10);
    notehead.add_css_class("notehead");
    let filename = flexible(label("", "filename"));
    filename.set_xalign(1.0);
    notehead.append(&icon("document-edit"));
    notehead.append(&label("Obsidian", "group"));
    notehead.append(&filename);
    right.append(&notehead);
    let note_meta = row("tabs", 0);
    note_meta.append(&flexible(label("Markdown", "selected-note")));
    let words = label("", "id");
    note_meta.append(&words);
    right.append(&note_meta);
    let notes = std::array::from_fn(|i| ISSUES[i].note());
    let editor = sourceview5::View::with_buffer(&notes[0]);
    editor.set_wrap_mode(gtk::WrapMode::WordChar);
    editor.set_left_margin(22);
    editor.set_right_margin(22);
    editor.set_top_margin(22);
    editor.set_bottom_margin(15);
    editor.set_pixels_below_lines(5);
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&editor)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    right.append(&scroll);
    let notefoot = row("bar-bottom", 8);
    notefoot.append(&icon("document-edit"));
    notefoot.append(&label("Editable    ·    Drafts reset on close", "sub"));
    right.append(&notefoot);
    split.set_end_child(Some(&right));

    let foot = row("footer", 8);
    foot.append(&icon("input-keyboard"));
    foot.append(&label("Keyboard", "hint"));
    let role = label("Navigation", "role");
    foot.append(&role);
    let hint = flexible(label("Commands never run. Notes stay in memory.", "hint"));
    hint.set_xalign(1.0);
    foot.append(&hint);
    layout.append(&foot);

    let desk = Rc::new(Desk {
        issue: Cell::new(0),
        sessions: std::array::from_fn(|i| Cell::new(ISSUES[i].agent)),
        control: Cell::new(false),
        timer: Cell::new(None),
        issues,
        issue_states,
        folders,
        empty,
        search,
        role,
        session_status,
        words,
        tabs,
        notes,
        title,
        crumb,
        path,
        filename,
        status,
        take,
        release,
        terminal,
        pane,
        editor,
        focus_view: Cell::new(false),
        notes_open: Cell::new(false),
        desk_split: Cell::new(731),
        views,
        rail,
        split,
        right,
        notes_toggle,
    });
    for (i, b) in desk.views.iter().enumerate() {
        let weak = Rc::downgrade(&desk);
        b.connect_clicked(move |_| {
            if let Some(d) = weak.upgrade() {
                d.set_view(i == 1);
            }
        });
    }
    let weak = Rc::downgrade(&desk);
    desk.notes_toggle.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.set_control(false);
            d.notes_open.set(!d.notes_open.get());
            d.apply_notes();
        }
    });
    // The split width changes while the rail slides. Settle the divider once it has finished.
    let weak = Rc::downgrade(&desk);
    desk.rail.connect_child_revealed_notify(move |_| {
        if let Some(d) = weak.upgrade() {
            d.apply_notes();
        }
    });
    let weak = Rc::downgrade(&desk);
    desk.search.connect_changed(move |_| {
        if let Some(d) = weak.upgrade() {
            d.filter();
        }
    });
    let weak = Rc::downgrade(&desk);
    desk.search.connect_activate(move |entry| {
        let Some(d) = weak.upgrade() else { return };
        if let Some(i) = ISSUES.iter().position(|item| item.matches(&entry.text())) {
            d.show(i, d.sessions[i].get());
            d.issues[i].grab_focus();
        }
    });
    let weak = Rc::downgrade(&desk);
    clear.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.search.set_text("");
            d.search.grab_focus();
        }
    });
    desk.search.connect_stop_search(|entry| entry.set_text(""));
    let search_focus = gtk::EventControllerFocus::new();
    let weak = Rc::downgrade(&desk);
    search_focus.connect_enter(move |_| {
        if let Some(d) = weak.upgrade() {
            d.search.add_css_class("filtering");
            d.update_role();
        }
    });
    let weak = Rc::downgrade(&desk);
    search_focus.connect_leave(move |_| {
        if let Some(d) = weak.upgrade() {
            d.search.remove_css_class("filtering");
            d.update_role();
        }
    });
    desk.search.add_controller(search_focus);
    let weak = Rc::downgrade(&desk);
    desk.editor.connect_has_focus_notify(move |_| {
        if let Some(d) = weak.upgrade() {
            d.update_role();
        }
    });
    let shortcut = gtk::EventControllerKey::new();
    shortcut.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&desk);
    shortcut.connect_key_pressed(move |_, key, _, mods| {
        if key == gdk::Key::slash
            && mods.is_empty()
            && let Some(d) = weak.upgrade()
            && !d.control.get()
            && !d.terminal.has_focus()
            && !d.editor.has_focus()
            && !d.search.has_css_class("filtering")
        {
            // Search lives on Desk. From Focus, return to Desk first.
            d.set_view(false);
            let weak = Rc::downgrade(&d);
            glib::idle_add_local_once(move || {
                if let Some(d) = weak.upgrade() {
                    d.search.grab_focus();
                }
            });
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(shortcut);
    let arrows = gtk::EventControllerKey::new();
    arrows.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&desk);
    arrows.connect_key_pressed(move |_, key, _, mods| {
        let Some(d) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if !mods.is_empty() || d.control.get() || d.editor.has_focus() || d.terminal.has_focus() {
            return glib::Propagation::Proceed;
        }
        if matches!(key, gdk::Key::Left | gdk::Key::Right)
            && let Some(i) = d.tabs.iter().position(|b| b.has_focus())
        {
            let j = (i + if key == gdk::Key::Left {
                d.tabs.len() - 1
            } else {
                1
            }) % d.tabs.len();
            d.show(d.issue.get(), j);
            d.tabs[j].grab_focus();
            return glib::Propagation::Stop;
        }
        if matches!(key, gdk::Key::Up | gdk::Key::Down) {
            let buttons: Vec<_> = d
                .issues
                .iter()
                .filter(|b| b.get_visible() && b.is_mapped())
                .collect();
            if buttons.is_empty() {
                return glib::Propagation::Proceed;
            }
            let i = buttons.iter().position(|b| b.has_focus());
            let to = match (i, key) {
                (Some(i), gdk::Key::Down) => (i + 1) % buttons.len(),
                (Some(i), _) => (i + buttons.len() - 1) % buttons.len(),
                (None, gdk::Key::Down) if d.search.has_css_class("filtering") => 0,
                _ => return glib::Propagation::Proceed,
            };
            buttons[to].grab_focus();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(arrows);
    for buffer in &desk.notes {
        let weak = Rc::downgrade(&desk);
        buffer.connect_changed(move |_| {
            if let Some(d) = weak.upgrade() {
                d.update_count()
            }
        });
    }
    for (idx, b) in desk.issues.iter().enumerate() {
        let weak = Rc::downgrade(&desk);
        b.connect_clicked(move |_| {
            if let Some(d) = weak.upgrade() {
                d.show(idx, d.sessions[idx].get())
            }
        });
    }
    for (idx, b) in desk.tabs.iter().enumerate() {
        let weak = Rc::downgrade(&desk);
        b.connect_clicked(move |_| {
            if let Some(d) = weak.upgrade() {
                d.show(d.issue.get(), idx)
            }
        });
    }
    let weak = Rc::downgrade(&desk);
    desk.take.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.set_control(true);
        }
    });
    let weak = Rc::downgrade(&desk);
    desk.release.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.set_control(false);
        }
    });
    let weak = Rc::downgrade(&desk);
    let focus = gtk::EventControllerFocus::new();
    focus.connect_leave(move |_| {
        if let Some(d) = weak.upgrade() {
            d.set_control(false)
        }
    });
    desk.terminal.add_controller(focus);
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&desk);
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let Some(d) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if key == gdk::Key::Escape && modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
            d.set_control(false);
            d.take.grab_focus();
            return glib::Propagation::Stop;
        }
        d.renew_timer();
        glib::Propagation::Proceed
    });
    desk.terminal.add_controller(keys);

    // VTE has no child or PTY. Only printable text is echoed, never escape sequences.
    let weak = Rc::downgrade(&desk);
    desk.terminal.connect_commit(move |term, data, _| {
        let Some(d) = weak.upgrade() else { return };
        if !d.control.get() || !term.has_focus() {
            return;
        }
        if let Some(echo) = local_echo(data) {
            d.renew_timer();
            term.feed(echo.as_bytes());
        }
    });
    // Reveal once on map. Without the class, or with animations off, panels simply appear.
    if gtk::Settings::default().is_some_and(|s| s.is_gtk_enable_animations()) {
        win.add_css_class("revealed");
    }
    win.present();
    let initial = desk.clone();
    glib::idle_add_local_once(move || {
        initial.show(0, 0);
        initial.issues[0].grab_focus();
    });
    win.connect_is_active_notify(move |w| {
        if !w.is_active() {
            desk.set_control(false)
        }
    });
}

fn main() -> glib::ExitCode {
    let start = match cli::parse(std::env::args_os().skip(1)) {
        Ok(cli::Start::Help) => {
            println!("{}", cli::HELP);
            return glib::ExitCode::SUCCESS;
        }
        Ok(start) => start,
        Err(message) => {
            eprintln!("{message}\n{}", cli::HELP);
            return glib::ExitCode::from(2);
        }
    };
    let app = Application::builder()
        .application_id("local.workbench.NativePreview2")
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        install_style();
        match &start {
            cli::Start::Observe(options) => observe::open(app, options.clone()),
            cli::Start::Sample => build(app),
            cli::Start::ShellLab => lab::open(app),
            cli::Start::Help => unreachable!(),
        }
    });
    app.run_with_args(&["workbench-preview"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_drops_escape_sequences() {
        assert_eq!(local_echo("\x1b[2J"), None);
        assert_eq!(local_echo("\x1b]52;c;aGk=\x07"), None);
        assert_eq!(local_echo("\x1b"), None);
    }

    #[test]
    fn echo_filters_control_characters() {
        assert_eq!(local_echo("ls\x07\x00 -l").as_deref(), Some("ls -l"));
        assert_eq!(local_echo("a\tb").as_deref(), Some("ab"));
    }

    #[test]
    fn echo_keeps_turkish_text() {
        assert_eq!(
            local_echo("Merhaba ğ ş ı İ").as_deref(),
            Some("Merhaba ğ ş ı İ")
        );
    }

    #[test]
    fn enter_never_executes() {
        let line = local_echo("\r").unwrap();
        assert!(line.contains("nothing executed"));
        assert_eq!(local_echo("\n"), local_echo("\r"));
        assert_eq!(local_echo("\x7f").as_deref(), Some("\x08 \x08"));
    }

    #[test]
    fn sample_screens_hide_the_cursor_and_use_crlf() {
        for issue in &ISSUES {
            for agent in 0..AGENTS.len() {
                let screen = issue.screen(agent);
                assert!(screen.starts_with("\x1b[2J\x1b[H\x1b[3J\x1b[?25l"));
                assert!(!screen.replace("\r\n", "").contains('\n'));
                assert!(!screen.contains("\x1b]"), "no OSC sequences in fixtures");
            }
        }
    }

    #[test]
    fn stylesheet_embeds_the_wallpaper() {
        let css = include_str!("style.css");
        assert_eq!(css.matches("DUSK_BASE64").count(), 1);
        assert!(css.contains("window.workbench"));
        assert!(!css.contains("backdrop-filter"));
    }
}
