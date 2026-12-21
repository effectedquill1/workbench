//! Open a local snapshot first. Only Preview sync contacts Redmine.
//! Applying consumes the displayed plan and checks for intervening timer runs.
use super::{
    Button, Label, Orientation, Pane, age, button, flexible, gio, glib, icon, label, row, sync,
    timer,
};
use gtk::{
    gdk::{Key, ModifierType as Mods},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Idle,
    Reading,
    Previewing,
    Reviewing,
    Applying,
}

struct Picker {
    window: glib::WeakRef<gtk::Window>,
    selected: Box<dyn Fn(PathBuf)>,
    list: RefCell<Option<sync::SavedList>>,
    plan: RefCell<Option<sync::Plan>>,
    step: Cell<Step>,
    age: Label,
    timer: Label,
    checking_timer: Cell<bool>,
    reload: Button,
    preview: Button,
    search: gtk::SearchEntry,
    results: gtk::ScrolledWindow,
    review: Pane,
    files: gtk::TextView,
    rows: Pane,
    count: Label,
    busy: gtk::Spinner,
    message: Label,
    destination: Label,
    close: Button,
    apply: Button,
}

impl Picker {
    fn enter(&self, step: Step, text: &str, error: bool) {
        self.step.set(step);
        let idle = step == Step::Idle;
        let review = step == Step::Reviewing;
        // Let the search entry finish editing before it becomes insensitive.
        if matches!(step, Step::Reading | Step::Previewing) {
            self.close.grab_focus();
        }
        self.reload.set_sensitive(idle);
        self.preview
            .set_sensitive(idle && self.list.borrow().is_some());
        self.rows.set_sensitive(idle);
        self.search.set_sensitive(idle);
        self.search.set_visible(!review);
        self.results.set_visible(!review);
        self.review.set_visible(review);
        self.count.set_visible(!review);
        self.close.set_sensitive(step != Step::Applying);
        self.close
            .set_label(if review { "Cancel" } else { "Close" });
        self.apply.set_visible(review);
        self.destination.set_visible(review);
        self.message.set_visible(!text.is_empty());
        self.message.set_text(text);
        self.message.set_css_classes(&[
            "status",
            if error {
                "attention"
            } else if review {
                "working"
            } else {
                "sub"
            },
        ]);
        self.busy.set_spinning(!idle && !review);
        if review {
            self.close.grab_focus();
        }
    }

    fn render(self: &Rc<Self>) {
        while let Some(item) = self.rows.first_child() {
            self.rows.remove(&item);
        }
        let query = self.search.text().trim().to_lowercase();
        let list = self.list.borrow();
        let Some(list) = list.as_ref() else {
            self.count.set_text("Local copy");
            return;
        };
        let mut matches = 0;
        for note in list.notes.iter().filter(|note| {
            query.is_empty()
                || note.title.to_lowercase().contains(&query)
                || note.detail.to_lowercase().contains(&query)
        }) {
            matches += 1;
            if matches > 100 {
                continue;
            }
            let b = Button::new();
            b.add_css_class("issue");
            let line = row("saved-row", 13);
            line.append(&icon(if note.path.ends_with("Redmine/Index.md") {
                "folder"
            } else {
                "text-x-generic"
            }));
            let item = Pane::new(Orientation::Vertical, 4);
            item.append(&flexible(label(&note.title, "subject")));
            item.append(&flexible(label(&note.detail, "sub")));
            line.append(&item);
            line.append(&icon("go-next"));
            b.set_child(Some(&line));
            let weak = Rc::downgrade(self);
            let path = note.path.clone();
            b.connect_clicked(move |_| {
                if let Some(p) = weak.upgrade()
                    && p.step.get() == Step::Idle
                    && let Some(win) = p.window.upgrade()
                {
                    win.close();
                    (p.selected)(path.clone());
                }
            });
            self.rows.append(&b);
        }
        let text = match matches {
            0 => "No matching notes".into(),
            1 => "1 note".into(),
            2..=100 => format!("{matches} notes"),
            _ => format!("100 of {matches} notes"),
        };
        self.count.set_text(&text);
    }

    fn update_age(&self) {
        let list = self.list.borrow();
        let Some(list) = list.as_ref() else { return };
        if let (Ok(checked), Ok(now)) = (
            glib::DateTime::from_iso8601(&list.checked, None),
            glib::DateTime::now_utc(),
        ) {
            self.age
                .set_text(&age::last_import(checked.to_unix(), now.to_unix()));
            self.age.set_tooltip_text(Some(&format!(
                "Last successful import   ·   {}",
                list.checked
            )));
        }
    }

    fn reload(self: &Rc<Self>, after_apply: bool) {
        if self.step.get() != Step::Idle && !after_apply {
            return;
        }
        self.enter(Step::Reading, "Reading saved issues…", false);
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(sync::saved_list);
        glib::MainContext::default().spawn_local(async move {
            let result = task.await.unwrap_or(Err("Could not load saved issues."));
            let Some(p) = weak.upgrade() else { return };
            match result {
                Ok(list) => {
                    p.list.replace(Some(list));
                    p.update_age();
                    p.enter(
                        Step::Idle,
                        if after_apply {
                            "Import saved. The list is up to date."
                        } else {
                            ""
                        },
                        false,
                    );
                }
                Err(err) => {
                    p.list.take();
                    p.age.set_text("No saved import available");
                    p.age.set_tooltip_text(None);
                    p.enter(Step::Idle, err, true);
                }
            }
            p.render();
            p.search.grab_focus();
        });
        // A missing session bus or user manager must never delay local browsing.
        if !self.checking_timer.replace(true) {
            self.timer.set_text("Checking timer…");
            let task = gio::spawn_blocking(timer::status);
            let weak = Rc::downgrade(self);
            glib::MainContext::default().spawn_local(async move {
                let status = task.await.unwrap_or("Timer unavailable");
                if let Some(p) = weak.upgrade() {
                    p.checking_timer.set(false);
                    p.timer.set_text(status);
                    if status == "Timer active" {
                        p.timer.add_css_class("working");
                    } else {
                        p.timer.remove_css_class("working");
                    }
                }
            });
        }
    }

    fn preview(self: &Rc<Self>) {
        if self.step.get() != Step::Idle {
            return;
        }
        let Some(settings) = self.list.borrow().as_ref().map(|l| l.settings.clone()) else {
            return;
        };
        self.enter(Step::Previewing, "Checking Redmine and local files…", false);
        let target = format!("{}   →   {}", settings.url, settings.vault);
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || sync::preview_saved(&settings));
        glib::MainContext::default().spawn_local(async move {
            let result = task
                .await
                .unwrap_or(Err("Preview failed. Your saved issues are unchanged."));
            let Some(p) = weak.upgrade() else { return };
            match result {
                Ok(plan) if plan.blocked() => p.enter(Step::Idle, &plan.summary(), true),
                Ok(plan) => {
                    let message = plan.summary();
                    p.destination.set_text(&target);
                    p.destination.set_tooltip_text(Some(&target));
                    let mut paths = String::new();
                    for (change, names) in
                        [("New", plan.new_files()), ("Changed", plan.changed_files())]
                    {
                        for name in names {
                            paths.push_str(&format!("{change:<10}{name}\n"));
                        }
                    }
                    if paths.is_empty() {
                        paths.push_str("No Markdown changes. Apply to refresh the import time.");
                    }
                    let buf = p.files.buffer();
                    buf.set_text(&paths);
                    let mut start = buf.start_iter();
                    buf.place_cursor(&start);
                    p.files.scroll_to_iter(&mut start, 0., true, 0., 0.);
                    p.plan.replace(Some(plan));
                    p.enter(Step::Reviewing, &message, false);
                }
                Err(err) => p.enter(Step::Idle, err, true),
            }
        });
    }

    fn apply(self: &Rc<Self>) {
        let Some(plan) = self.plan.take() else { return };
        self.enter(Step::Applying, "Saving the reviewed import…", false);
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || sync::apply(plan));
        glib::MainContext::default().spawn_local(async move {
            let result = task
                .await
                .unwrap_or(Err("Could not finish the import. Reload the saved list."));
            let Some(p) = weak.upgrade() else { return };
            match result {
                Ok(_) => p.reload(true),
                Err(err) => p.enter(Step::Idle, err, true),
            }
        });
    }

    fn back(&self) {
        if self.plan.take().is_some() {
            self.enter(Step::Idle, "", false);
            self.search.grab_focus();
        } else if let Some(win) = self.window.upgrade() {
            win.close();
        }
    }
}

pub fn browse(parent: &gtk::Window, selected: impl Fn(PathBuf) + 'static) {
    let win = gtk::Window::builder()
        .title("Workbench · Saved issues")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(655)
        .default_height(570)
        .build();
    win.set_application(parent.application().as_ref());
    win.add_css_class("workbench");
    let card = Pane::new(Orientation::Vertical, 0);
    card.set_css_classes(&["split", "card", "inventory", "saved-issues"]);
    win.set_child(Some(&card));

    let header = row("bar", 10);
    header.append(&flexible(label("Saved issues", "group")));
    let reload = button("Reload");
    reload.set_tooltip_text(Some("Reread local issues and timer status  ·  F5"));
    let preview = button("Preview sync");
    preview.add_css_class("launch-start");
    preview.set_tooltip_text(Some(
        "Check Redmine for changes to saved projects  ·  Ctrl+R",
    ));
    header.append(&reload);
    header.append(&preview);
    card.append(&header);
    let status = row("saved-state", 8);
    status.append(&icon("document-open-recent"));
    let age = flexible(label("Reading local copy…", "sub"));
    status.append(&age);
    let timer = label("", "sub");
    timer.set_tooltip_text(Some(
        "Status of the workbench-sync.timer user unit  ·  F5 to reload",
    ));
    status.append(&timer);
    card.append(&status);

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search by issue, project or status"));
    search.add_css_class("issue-search");
    card.append(&search);
    let rows = Pane::new(Orientation::Vertical, 2);
    rows.add_css_class("saved-list");
    let results = gtk::ScrolledWindow::builder()
        .child(&rows)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    card.append(&results);
    let review = Pane::new(Orientation::Vertical, 10);
    review.add_css_class("saved-review");
    review.append(&label("Review Obsidian changes", "group"));
    review.append(&label(
        "Review the generated files below. Personal notes stay untouched.",
        "sub",
    ));
    let files = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(14)
        .right_margin(14)
        .pixels_above_lines(4)
        .pixels_below_lines(4)
        .build();
    let changes = gtk::ScrolledWindow::builder()
        .child(&files)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    changes.add_css_class("update-text");
    review.append(&changes);
    card.append(&review);

    let footer = Pane::new(Orientation::Vertical, 7);
    footer.add_css_class("saved-footer");
    let destination = flexible(label("", "hint"));
    destination.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    footer.append(&destination);
    let message = label("", "status");
    message.set_wrap(true);
    message.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    message.set_max_width_chars(62);
    footer.append(&message);
    let controls = row("saved-controls", 10);
    let busy = gtk::Spinner::new();
    busy.bind_property("spinning", &busy, "visible")
        .sync_create()
        .build();
    controls.append(&busy);
    let count = flexible(label("Local copy", "sub"));
    let left = Pane::new(Orientation::Horizontal, 0);
    left.set_hexpand(true);
    left.append(&count);
    controls.append(&left);

    let close = button("Close");
    let apply = button("Apply sync");
    apply.add_css_class("launch-start");
    apply.set_tooltip_text(Some("Save the reviewed summaries and index to your vault"));
    controls.append(&close);
    controls.append(&apply);
    footer.append(&controls);
    card.append(&footer);

    let p = Rc::new(Picker {
        window: win.downgrade(),
        selected: Box::new(selected),
        list: RefCell::default(),
        plan: RefCell::default(),
        step: Cell::new(Step::Idle),
        age,
        timer,
        checking_timer: Cell::new(false),
        reload,
        preview,
        search,
        results,
        review,
        files,
        rows,
        count,
        busy,
        message,
        destination,
        close,
        apply,
    });
    let weak = Rc::downgrade(&p);
    p.search.connect_search_changed(move |_| {
        if let Some(p) = weak.upgrade() {
            p.render()
        }
    });
    let weak = Rc::downgrade(&p);
    p.reload.connect_clicked(move |_| {
        if let Some(p) = weak.upgrade() {
            p.reload(false)
        }
    });
    let weak = Rc::downgrade(&p);
    p.preview.connect_clicked(move |_| {
        if let Some(p) = weak.upgrade() {
            p.preview()
        }
    });
    let weak = Rc::downgrade(&p);
    p.close.connect_clicked(move |_| {
        if let Some(p) = weak.upgrade() {
            p.back()
        }
    });
    let weak = Rc::downgrade(&p);
    p.apply.connect_clicked(move |_| {
        if let Some(p) = weak.upgrade() {
            p.apply()
        }
    });
    let weak = Rc::downgrade(&p);
    glib::timeout_add_seconds_local(30, move || {
        let Some(p) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        p.update_age();
        glib::ControlFlow::Continue
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(&p);
    keys.connect_key_pressed(move |_, key, _, mods| {
        let Some(p) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match key.to_lower() {
            Key::Escape => p.back(),
            Key::F5 => p.reload(false),
            Key::r
                if mods.contains(Mods::CONTROL_MASK)
                    && !mods.intersects(Mods::SHIFT_MASK | Mods::ALT_MASK | Mods::SUPER_MASK) =>
            {
                p.preview()
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    win.add_controller(keys);
    p.reload(false);
    win.connect_close_request(move |_| {
        if p.step.get() == Step::Applying {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    win.present();
}
