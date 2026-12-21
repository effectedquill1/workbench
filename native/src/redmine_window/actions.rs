//! The issue form and the read-only review share a fixed destination header.
//! GTK never handles a key. Blocking work runs off the GTK thread.
use super::{Button, Entry, Label, Orientation, Pane, button, flexible, gio, glib, label, row};
use gtk::{
    gdk::{Key, ModifierType as Mods},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};
use workbench_preview::sync::actions::{self, Form, Issue, Kind, Review};

const MODES: [(Kind, &str); 4] = [
    (Kind::Comment, "Comment"),
    (Kind::Status, "Status"),
    (Kind::Assign, "Assign"),
    (Kind::Time, "Log time"),
];

fn field(placeholder: &str) -> Entry {
    let entry = Entry::builder()
        .placeholder_text(placeholder)
        .hexpand(true)
        .build();
    entry.add_css_class("session-name");
    entry
}

fn wrapped(text: &str, class: &str) -> Label {
    let l = label(text, class);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l.set_max_width_chars(48);
    l
}

struct Dialog {
    issue: RefCell<Option<Issue>>,
    kind: Cell<Kind>,
    form: RefCell<Option<Form>>,
    pending: RefCell<Option<Review>>,
    sending: Cell<bool>,
    project: Label,
    title: Label,
    info: Label,
    destination: Label,
    editor: Pane,
    tabs: Vec<Button>,
    prompt: Label,
    scroll: gtk::ScrolledWindow,
    comment: gtk::TextView,
    picker: gtk::DropDown,
    time: Pane,
    hours: Entry,
    day: Entry,
    description: Entry,
    summary: Pane,
    heading: Label,
    detail: Label,
    spinner: gtk::Spinner,
    hint: Label,
    back: Button,
    review: Button,
    confirm: Button,
}

impl Dialog {
    fn notice(&self, s: &str, error: bool) {
        self.hint.set_text(s);
        self.hint
            .set_css_classes(&["status", if error { "attention" } else { "sub" }]);
    }

    fn loading(&self, s: &str) {
        self.spinner.start();
        self.editor.set_sensitive(false);
        self.review.set_sensitive(false);
        self.notice(s, false);
    }

    fn start(self: &Rc<Self>, path: PathBuf) {
        self.loading("Checking the issue and signed-in account…");
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || actions::open(path));
        glib::MainContext::default().spawn_local(async move {
            let result = task.await.unwrap_or(Err("Could not read this issue."));
            let Some(d) = weak.upgrade() else { return };
            d.spinner.stop();
            match result {
                Ok(issue) => {
                    d.project.set_text(issue.project());
                    d.title.set_text(&issue.title());
                    d.info
                        .set_text(&format!("{}    /    {}", issue.status(), issue.assignee()));
                    d.destination.set_text(&format!(
                        "{}     /     {}",
                        issue.server(),
                        issue.account()
                    ));
                    d.issue.replace(Some(issue));
                    d.choose(Kind::Comment);
                }
                Err(error) => {
                    d.title.set_text("Issue unavailable");
                    d.finish("Could not open issue", error, true)
                }
            }
        });
    }

    fn choose(self: &Rc<Self>, kind: Kind) {
        if self.spinner.is_spinning() || self.pending.borrow().is_some() {
            return;
        }
        let Some(issue) = self.issue.borrow().clone() else {
            return;
        };
        if self.kind.replace(kind) == kind && self.form.borrow().is_some() {
            self.focus_input();
            return;
        }
        self.form.take();
        for (tab, (k, _)) in self.tabs.iter().zip(MODES) {
            if kind == k {
                tab.add_css_class("active");
            } else {
                tab.remove_css_class("active");
            }
        }
        self.prompt.set_text(match kind {
            Kind::Comment => "Comment on this issue",
            Kind::Status => "New status",
            Kind::Assign => "Assign to a project member",
            Kind::Time => "Activity",
        });
        self.scroll.set_visible(kind == Kind::Comment);
        self.picker.set_visible(kind != Kind::Comment);
        self.picker.set_sensitive(false);
        self.time.set_visible(kind == Kind::Time);
        self.review.set_visible(true);
        self.editor.set_visible(true);
        self.picker
            .set_model(Some(&gtk::StringList::new(&["Choose an option…"])));
        if matches!(kind, Kind::Comment | Kind::Status) {
            self.loaded(issue.form(kind));
            return;
        }
        self.loading(if kind == Kind::Assign {
            "Loading project members…"
        } else {
            "Loading activities…"
        });
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || issue.form(kind));
        glib::MainContext::default().spawn_local(async move {
            let result = task.await.unwrap_or(Err("Could not load choices."));
            if let Some(d) = weak.upgrade() {
                d.loaded(result);
            }
        });
    }

    fn loaded(&self, result: super::Result<Form>) {
        self.spinner.stop();
        self.editor.set_sensitive(true);
        self.review.set_sensitive(result.is_ok());
        match result {
            Err(error) => self.notice(error, true),
            Ok(form) => {
                let list = form.labels();
                if !list.is_empty() {
                    let model = gtk::StringList::new(&["Choose an option…"]);
                    for name in list {
                        model.append(&name);
                    }
                    self.picker.set_model(Some(&model));
                    self.picker.set_selected(0);
                    self.picker.set_sensitive(true);
                }
                self.form.replace(Some(form));
                self.focus_input();
            }
        }
    }

    fn focus_input(&self) {
        let hint = match self.kind.get() {
            Kind::Comment => "Only this comment goes to Redmine.",
            Kind::Status => "Choose a transition allowed by Redmine.",
            Kind::Assign => "Redmine checks assignment permissions when you confirm.",
            Kind::Time => "Enter hours as 1:30 or 1.5, up to 24 hours.",
        };
        self.notice(hint, false);
        if self.kind.get() == Kind::Comment {
            self.comment.grab_focus();
        } else {
            self.picker.grab_focus();
        }
    }

    fn preview(&self) {
        if self.spinner.is_spinning() || self.pending.borrow().is_some() {
            return;
        }
        let form = self.form.borrow();
        let Some(form) = form.as_ref() else { return };
        let message = match self.kind.get() {
            Kind::Comment => {
                let b = self.comment.buffer();
                b.text(&b.start_iter(), &b.end_iter(), true)
            }
            Kind::Time => self.description.text(),
            _ => glib::GString::default(),
        };
        let review = match form.review(
            self.picker.selected(),
            &message,
            &self.hours.text(),
            &self.day.text(),
        ) {
            Ok(review) => review,
            Err(error) => return self.notice(error, true),
        };
        let (title, confirm) = match self.kind.get() {
            Kind::Comment => ("Review comment", "Post comment"),
            Kind::Status => ("Review status change", "Change status"),
            Kind::Assign => ("Review assignment", "Assign issue"),
            Kind::Time => ("Review time entry", "Log time"),
        };
        self.heading.set_text(title);
        self.detail.set_text(review.detail());
        self.pending.replace(Some(review));
        self.back.set_label("Back");
        self.confirm.set_label(confirm);
        self.editor.set_visible(false);
        self.review.set_visible(false);
        self.summary.set_visible(true);
        self.confirm.set_visible(true);
        self.notice(
            if self.kind.get() == Kind::Comment {
                "Anyone who can see the issue can read this comment."
            } else {
                "Confirm to send this change to Redmine."
            },
            false,
        );
        self.back.grab_focus();
    }

    fn go_back(&self, win: &gtk::Window) {
        if self.sending.get() {
            return;
        }
        if self.pending.take().is_none() {
            win.close();
            return;
        }
        self.summary.set_visible(false);
        self.confirm.set_visible(false);
        self.back.set_label("Cancel");
        self.editor.set_visible(true);
        self.review.set_visible(true);
        self.focus_input();
    }

    fn submit(self: &Rc<Self>) {
        let Some(review) = self.pending.take() else {
            return;
        };
        self.sending.set(true);
        self.confirm.set_sensitive(false);
        self.back.set_sensitive(false);
        self.loading("Rechecking the issue and sending your change…");
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || review.confirm());
        glib::MainContext::default().spawn_local(async move {
            let result = task.await.unwrap_or_else(|_| {
                Err("Delivery is uncertain. Check Redmine before trying again.".into())
            });
            let Some(d) = weak.upgrade() else { return };
            d.sending.set(false);
            d.spinner.stop();
            match result {
                Ok(receipt) => {
                    let detail = match d.kind.get() {
                        Kind::Status | Kind::Assign => {
                            format!(
                                "{}\n\nThe saved summary will refresh on the next import.",
                                d.detail.text()
                            )
                        }
                        _ => "View the entry in Redmine. Your local notes are unchanged.".into(),
                    };
                    d.finish(&receipt, &detail, false)
                }
                Err(error) => {
                    let detail = format!("{error}\n\nReviewed change\n{}", d.detail.text());
                    d.finish("Update unconfirmed", &detail, true);
                }
            }
        });
    }

    fn finish(&self, heading: &str, detail: &str, error: bool) {
        self.issue.take();
        self.form.take();
        self.info.set_visible(false);
        self.heading.set_text(heading);
        self.detail.set_text(detail);
        self.editor.set_visible(false);
        self.summary.set_visible(true);
        self.review.set_visible(false);
        self.confirm.set_visible(false);
        self.back.set_sensitive(true);
        self.back.set_label("Close");
        self.notice(if error { "No automatic retry." } else { "" }, error);
        self.back.grab_focus();
    }
}

pub(crate) fn open(parent: &gtk::Window, path: PathBuf) {
    let win = gtk::Window::builder()
        .title("Workbench · Update issue")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(654)
        .default_height(554)
        .build();
    win.add_css_class("workbench");
    win.set_application(parent.application().as_ref());
    let root = Pane::new(Orientation::Vertical, 0);
    root.add_css_class("issue-update");
    win.set_child(Some(&root));
    let head = row("head", 12);
    head.append(&super::logo());
    head.append(&label("Redmine", "brand"));
    head.append(&flexible(label(" /    Update issue", "sub")));
    root.append(&head);

    let card = Pane::new(Orientation::Vertical, 0);
    card.set_css_classes(&["split", "card"]);
    card.set_vexpand(true);
    root.append(&card);
    let header = Pane::new(Orientation::Vertical, 6);
    header.add_css_class("update-header");
    let meta = row("update-meta", 12);
    let project = flexible(label("Redmine", "update-project"));
    let title = wrapped("Loading issue…", "update-title");
    let info = flexible(label("", "sub"));
    info.set_xalign(1.0);
    meta.append(&project);
    meta.append(&info);
    header.append(&meta);
    header.append(&title);
    let destination = wrapped("", "sub");
    header.append(&destination);
    let target = gtk::ScrolledWindow::builder()
        .propagate_natural_height(true)
        .max_content_height(185)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&header)
        .build();
    card.append(&target);

    let editor = Pane::new(Orientation::Vertical, 11);
    editor.set_vexpand(true);
    editor.set_visible(false);
    editor.add_css_class("inset");
    let strip = row("views", 3);
    strip.set_homogeneous(true);
    let mut tabs = vec![];
    for (i, (_, name)) in MODES.iter().enumerate() {
        let tab = Button::with_label(name);
        tab.add_css_class("view");
        tab.set_tooltip_text(Some(&format!("{name}  ·  Ctrl+{}", i + 1)));
        strip.append(&tab);
        tabs.push(tab);
    }
    editor.append(&strip);
    let prompt = label("", "project-name");
    editor.append(&prompt);
    let comment = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .left_margin(12)
        .right_margin(12)
        .top_margin(10)
        .bottom_margin(10)
        .build();
    comment.set_tooltip_text(Some("Public issue comment · Ctrl+Enter to review"));
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .min_content_height(105)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&comment)
        .build();
    scroll.add_css_class("update-text");
    editor.append(&scroll);
    let picker = gtk::DropDown::from_strings(&[]);
    picker.set_enable_search(true);
    picker.set_hexpand(true);
    editor.append(&picker);
    let time = Pane::new(Orientation::Vertical, 10);
    let line = row("update-entry", 10);
    let hours = field("1:30 or 1.5");
    let day = field("YYYY-MM-DD");
    if let Ok(now) = glib::DateTime::now_local()
        && let Ok(value) = now.format("%F")
    {
        day.set_text(&value);
    }
    day.set_tooltip_text(Some("Date worked (YYYY-MM-DD)"));
    line.append(&label("Hours", "sub"));
    line.append(&hours);
    line.append(&label("Date", "sub"));
    line.append(&day);
    time.append(&line);
    let description = field("Description (optional)");
    time.append(&description);
    editor.append(&time);
    card.append(&editor);

    let summary = Pane::new(Orientation::Vertical, 13);
    summary.add_css_class("inset");
    summary.set_vexpand(true);
    summary.set_visible(false);
    let heading = wrapped("", "group");
    let detail = wrapped("", "update-detail");
    detail.set_selectable(true);
    detail.set_yalign(0.);
    let view = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .min_content_height(115)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&detail)
        .build();
    view.add_css_class("update-text");
    summary.append(&heading);
    summary.append(&view);
    card.append(&summary);

    let footer = row("bar-bottom", 10);
    let spinner = gtk::Spinner::new();
    spinner
        .bind_property("spinning", &spinner, "visible")
        .sync_create()
        .build();
    let hint = wrapped("", "sub");
    hint.set_hexpand(true);
    hint.set_justify(gtk::Justification::Center);
    hint.set_xalign(0.5);
    let back = button("Cancel");
    let review = button("Review");
    review.add_css_class("update-primary");
    review.set_tooltip_text(Some("Review this change  ·  Ctrl+Enter"));
    let confirm = button("Confirm");
    confirm.add_css_class("update-commit");
    confirm.set_visible(false);
    review.set_visible(false);
    // Keep the send action away from Review, even on a double click.
    footer.append(&back);
    footer.append(&confirm);
    footer.append(&spinner);
    footer.append(&hint);
    footer.append(&review);
    card.append(&footer);

    let d = Rc::new(Dialog {
        issue: RefCell::default(),
        kind: Cell::new(Kind::Comment),
        form: RefCell::default(),
        pending: RefCell::default(),
        sending: Cell::default(),
        project,
        title,
        info,
        destination,
        editor,
        tabs,
        prompt,
        scroll,
        comment,
        picker,
        time,
        hours,
        day,
        description,
        summary,
        heading,
        detail,
        spinner,
        hint,
        back,
        review,
        confirm,
    });

    for (tab, (kind, _)) in d.tabs.iter().zip(MODES) {
        let weak = Rc::downgrade(&d);
        tab.connect_clicked(move |_| {
            if let Some(d) = weak.upgrade() {
                d.choose(kind)
            }
        });
    }
    let weak = Rc::downgrade(&d);
    let window = win.downgrade();
    d.back.connect_clicked(move |_| {
        if let (Some(d), Some(w)) = (weak.upgrade(), window.upgrade()) {
            d.go_back(&w)
        }
    });
    let weak = Rc::downgrade(&d);
    d.review.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.preview()
        }
    });
    let weak = Rc::downgrade(&d);
    d.confirm.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.submit()
        }
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let window = win.downgrade();
    let weak = Rc::downgrade(&d);
    keys.connect_key_pressed(move |_, key, _, mods| {
        let (Some(d), Some(w)) = (weak.upgrade(), window.upgrade()) else {
            return glib::Propagation::Proceed;
        };
        if key == Key::Escape {
            d.go_back(&w);
        } else if mods.contains(Mods::CONTROL_MASK)
            && !mods.intersects(Mods::ALT_MASK | Mods::SUPER_MASK)
        {
            match key {
                Key::Return | Key::KP_Enter => d.preview(),
                Key::_1 => d.choose(Kind::Comment),
                Key::_2 => d.choose(Kind::Status),
                Key::_3 => d.choose(Kind::Assign),
                Key::_4 => d.choose(Kind::Time),
                _ => return glib::Propagation::Proceed,
            }
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    win.add_controller(keys);
    d.start(path);
    win.connect_close_request(move |_| {
        if d.sending.get() {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    win.present();
}
