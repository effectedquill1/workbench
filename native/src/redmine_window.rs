//! Read-only Redmine import settings and a separate manual issue dialog.
pub(crate) mod actions;
use super::{
    Application, ApplicationWindow, Button, Orientation, Pane, flexible, glib, icon, label, logo,
    row,
};
use gtk::{Entry, Label, gio};
use sourceview5::prelude::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
};
use workbench_preview::sync::{self, Settings};

type Result<T> = std::result::Result<T, &'static str>;

struct Form {
    body: Pane,
    url: Entry,
    key: Entry,
    vault: Entry,
    list: Pane,
    selected: RefCell<BTreeSet<u64>>,
    count: Label,
    message: Label,
    spinner: gtk::Spinner,
    fetch: Button,
    preview: Button,
    apply: Button,
    plan: RefCell<Option<sync::Plan>>,
    revision: Cell<u64>,
}

impl Form {
    fn settings(&self) -> Settings {
        Settings {
            url: self.url.text().trim().into(),
            key_file: self.key.text().into(),
            vault: self.vault.text().into(),
            projects: self.selected.borrow().iter().copied().collect(),
        }
    }

    fn refresh(&self) {
        let busy = self.spinner.is_spinning();
        let count = self.selected.borrow().len();
        self.count.set_label(&format!("{count} selected"));
        let ready =
            self.url.text().trim().starts_with("https://") && self.key.text().starts_with('/');
        self.fetch.set_sensitive(!busy && ready);
        self.preview
            .set_sensitive(!busy && ready && count > 0 && self.vault.text().starts_with('/'));
        self.apply
            .set_sensitive(!busy && self.plan.borrow().is_some());
    }

    fn notice(&self, message: &str, style: &str) {
        self.message.set_label(message);
        self.message.set_css_classes(&["status", style]);
    }

    fn invalidate(&self, reset: bool) {
        self.revision.set(self.revision.get() + 1);
        self.plan.take();
        if reset {
            self.selected.borrow_mut().clear();
            self.clear();
            self.list
                .append(&label("Fetch projects to choose what to import.", "sub"));
        }
        self.notice("Preview changes before writing to your vault.", "idle");
        self.refresh();
    }

    fn clear(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
    }

    fn populate(self: &Rc<Self>, projects: Vec<(u64, String)>) {
        self.clear();
        let previous = self.selected.take();
        for (id, name) in projects {
            let check = gtk::CheckButton::new();
            let title = row("pane-info", 8);
            let clean = name.replace(char::is_control, " ");
            title.append(&flexible(label(&clean, "subject")));
            title.append(&label(&format!("#{id}"), "id"));
            check.set_child(Some(&title));
            check.set_tooltip_text(Some(&clean));
            if previous.contains(&id) {
                check.set_active(true);
                self.selected.borrow_mut().insert(id);
            }
            let weak = Rc::downgrade(self);
            check.connect_toggled(move |item| {
                let Some(form) = weak.upgrade() else { return };
                if item.is_active() {
                    form.selected.borrow_mut().insert(id);
                } else {
                    form.selected.borrow_mut().remove(&id);
                }
                form.invalidate(false);
            });
            self.list.append(&check);
        }
    }

    fn run<T: Send + 'static>(
        self: &Rc<Self>,
        pending: &str,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        finished: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        if self.spinner.is_spinning() {
            return;
        }
        let revision = self.revision.get();
        self.plan.take();
        self.body.set_sensitive(false);
        self.spinner.start();
        self.notice(pending, "idle");
        self.refresh();
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(work);
        glib::MainContext::default().spawn_local(async move {
            let result = task
                .await
                .unwrap_or(Err("The import worker stopped. Try again."));
            let Some(form) = weak.upgrade() else { return };
            form.spinner.stop();
            form.body.set_sensitive(true);
            if form.revision.get() == revision {
                match result {
                    Ok(value) => finished(&form, value),
                    Err(error) => form.notice(error, "attention"),
                }
            }
            form.refresh();
        });
    }

    fn load(self: &Rc<Self>) {
        self.run(
            "Reading local settings…",
            || {
                let settings = sync::load()?;
                let status = if settings.url.is_empty() {
                    "Choose your vault and key file, or save a new key locally.".into()
                } else {
                    sync::status(&settings).unwrap_or_else(String::from)
                };
                let names = sync::saved_projects(&settings).unwrap_or_default();
                Ok((settings, status, names))
            },
            |form, (settings, status, names)| {
                form.url.set_text(&settings.url);
                form.key.set_text(&settings.key_file);
                form.vault.set_text(&settings.vault);
                if !settings.projects.is_empty() {
                    let saved = settings
                        .projects
                        .iter()
                        .map(|&id| {
                            (
                                id,
                                names
                                    .get(&id)
                                    .cloned()
                                    .unwrap_or_else(|| "Saved project".into()),
                            )
                        })
                        .collect();
                    form.selected
                        .replace(settings.projects.into_iter().collect());
                    form.populate(saved);
                }
                form.notice(&status, "idle");
            },
        );
    }

    fn fetch(self: &Rc<Self>) {
        let settings = self.settings();
        self.run(
            "Fetching projects…",
            move || sync::projects(&settings),
            |form, projects| {
                let n = projects.len();
                form.populate(projects);
                let noun = if n == 1 { "project" } else { "projects" };
                form.notice(
                    &format!("Found {n} {noun}. Select projects to import."),
                    "working",
                );
            },
        );
    }

    fn preview(self: &Rc<Self>) {
        let settings = self.settings();
        self.run(
            "Checking issues and local files…",
            move || {
                let plan = sync::preview(&settings)?;
                Ok((plan.summary(), plan))
            },
            |form, (summary, plan)| {
                if plan.blocked() {
                    form.notice(&summary, "attention");
                } else {
                    form.plan.replace(Some(plan));
                    form.notice(&summary, "working");
                }
            },
        );
    }

    fn apply(self: &Rc<Self>) {
        let Some(plan) = self.plan.take() else { return };
        self.run(
            "Writing Markdown and saving settings…",
            move || sync::apply(plan),
            |form, report| form.notice(&report, "working"),
        );
    }
}

fn button(title: &str) -> Button {
    let b = Button::with_label(title);
    b.add_css_class("notes-toggle");
    b.set_valign(gtk::Align::Center);
    b
}

fn field(parent: &Pane, name: &str, placeholder: &str, folder: Option<bool>) -> Entry {
    let caption = label(name, "subject");
    parent.append(&caption);
    let line = row("pane-info", 8);
    let entry = Entry::builder()
        .placeholder_text(placeholder)
        .hexpand(true)
        .build();
    entry.add_css_class("session-name");
    caption.set_mnemonic_widget(Some(&entry));
    line.append(&entry);
    if let Some(folder) = folder {
        let browse = button("Choose");
        let target = entry.downgrade();
        browse.connect_clicked(move |b| {
            let parent = b.root().and_downcast::<gtk::Window>();
            let dialog = gtk::FileDialog::builder()
                .modal(true)
                .accept_label("Choose")
                .build();
            let target = target.clone();
            let picked = move |result: std::result::Result<gio::File, glib::Error>| {
                if let (Some(field), Ok(file)) = (target.upgrade(), result)
                    && let Some(path) = file.path()
                    && let Some(text) = path.to_str()
                {
                    field.set_text(text);
                }
            };
            if folder {
                dialog.select_folder(parent.as_ref(), gio::Cancellable::NONE, picked);
            } else {
                dialog.open(parent.as_ref(), gio::Cancellable::NONE, picked);
            }
        });
        line.append(&browse);
    }
    parent.append(&line);
    entry
}

pub fn launcher(app: &Application) -> Button {
    let launch = button("Redmine");
    launch.set_tooltip_text(Some("Preview Redmine issues and import Markdown"));
    let weak = app.downgrade();
    launch.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            open(&app);
        }
    });
    launch
}

fn open(app: &Application) {
    let parent = app.active_window();
    let win = ApplicationWindow::builder()
        .application(app)
        .title("Workbench · Redmine")
        .default_width(920)
        .default_height(645)
        .modal(true)
        .build();
    win.set_transient_for(parent.as_ref());
    win.add_css_class("workbench");
    let root = Pane::new(Orientation::Vertical, 0);
    win.set_child(Some(&root));
    let head = row("head", 12);
    head.append(&logo());
    head.append(&label("Redmine", "brand"));
    head.append(&flexible(label(" /    Markdown import", "sub")));
    head.append(&icon("changes-prevent"));
    head.append(&label("Read-only import", "sub"));
    root.append(&head);
    let body = row("split", 16);
    body.set_vexpand(true);
    root.append(&body);

    let left = Pane::new(Orientation::Vertical, 0);
    left.add_css_class("card");
    left.set_width_request(418);
    left.set_hexpand(false);
    let bar = row("bar", 8);
    bar.append(&flexible(label("Connection", "group")));
    let fetch = button("Fetch projects");
    bar.append(&fetch);
    left.append(&bar);
    let inputs = Pane::new(Orientation::Vertical, 9);
    inputs.add_css_class("inset");
    let url = field(&inputs, "Redmine URL", "https://redmine.example.org", None);
    let key = field(
        &inputs,
        "API key file",
        "Absolute path to the key file",
        Some(false),
    );
    inputs.append(&label(
        "Use a private file (0600) outside your vault.",
        "hint",
    ));
    let vault = field(
        &inputs,
        "Obsidian vault",
        "Absolute path to the vault",
        Some(true),
    );
    inputs.append(&label("Markdown goes into Generated/Redmine.", "hint"));
    let expander = gtk::Expander::new(Some("Save a new API key"));
    let storage = Pane::new(Orientation::Vertical, 8);
    storage.set_margin_top(8);
    let credentials = row("pane-info", 8);
    let password = gtk::PasswordEntry::builder()
        .placeholder_text("Redmine API key")
        .hexpand(true)
        .build();
    password.add_css_class("session-name");
    let save_key = button("Save key");
    credentials.append(&password);
    credentials.append(&save_key);
    storage.append(&credentials);
    let explanation = label(
        "Saves a plaintext key file readable only by your account in the Workbench settings folder.",
        "hint",
    );
    explanation.set_wrap(true);
    explanation.set_max_width_chars(44);
    storage.append(&explanation);
    expander.set_child(Some(&storage));
    inputs.append(&expander);
    left.append(&inputs);
    body.append(&left);

    let right = Pane::new(Orientation::Vertical, 0);
    right.add_css_class("card");
    right.set_hexpand(true);
    let bar = row("bar", 8);
    bar.append(&flexible(label("Projects", "group")));
    let count = label("", "sub");
    bar.append(&count);
    right.append(&bar);
    let list = Pane::new(Orientation::Vertical, 12);
    list.add_css_class("inset");
    right.append(
        &gtk::ScrolledWindow::builder()
            .child(&list)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build(),
    );
    body.append(&right);

    let footer = row("footer", 12);
    let spinner = gtk::Spinner::new();
    let message = label("", "status");
    message.set_hexpand(true);
    message.set_wrap(true);
    message.set_max_width_chars(60);
    let preview = button("Preview");
    let apply = button("Apply and save");
    apply.add_css_class("active");
    footer.append(&spinner);
    footer.append(&message);
    footer.append(&preview);
    footer.append(&apply);
    root.append(&footer);

    let form = Rc::new(Form {
        body,
        url,
        key,
        vault,
        list,
        count,
        spinner,
        message,
        fetch,
        preview,
        apply,
        selected: RefCell::default(),
        plan: RefCell::default(),
        revision: Cell::default(),
    });
    for (entry, reset) in [(&form.url, true), (&form.key, true), (&form.vault, false)] {
        let weak = Rc::downgrade(&form);
        entry.connect_changed(move |field| {
            if let Some(form) = weak.upgrade() {
                if *field == form.url {
                    form.key.set_text("");
                }
                form.invalidate(reset);
            }
        });
    }
    for (b, action) in [
        (&form.fetch, Form::fetch as fn(&Rc<Form>)),
        (&form.preview, Form::preview),
        (&form.apply, Form::apply),
    ] {
        let weak = Rc::downgrade(&form);
        b.connect_clicked(move |_| {
            if let Some(form) = weak.upgrade() {
                action(&form);
            }
        });
    }
    let weak = Rc::downgrade(&form);
    let field = password.downgrade();
    let section = expander.downgrade();
    save_key.connect_clicked(move |_| {
        let (Some(form), Some(field)) = (weak.upgrade(), field.upgrade()) else {
            return;
        };
        let settings = form.settings();
        let key = field.text().to_string();
        field.set_text("");
        let section = section.clone();
        form.run(
            "Saving the local key file…",
            move || sync::store_key(&settings, &key),
            move |form, path| {
                form.key.set_text(&path);
                if let Some(section) = section.upgrade() {
                    section.set_expanded(false);
                }
                form.notice(
                    "Key saved locally. Fetch projects to choose what to import.",
                    "working",
                );
            },
        );
    });
    let field = password.downgrade();
    form.url.connect_changed(move |_| {
        if let Some(field) = field.upgrade() {
            field.set_text("");
        }
    });
    let close = gtk::EventControllerKey::new();
    let weak = win.downgrade();
    close.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            if let Some(win) = weak.upgrade() {
                win.close();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(close);
    form.invalidate(true);
    form.load();
    win.connect_destroy(move |_| {
        form.plan.take();
    });
    win.present();
}

/// Pick a saved issue without connecting to Redmine or scanning the vault.
pub fn browse(parent: &gtk::Window, selected: impl Fn(std::path::PathBuf) + 'static) {
    let win = gtk::Window::builder()
        .title("Workbench · Saved issues")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(600)
        .default_height(520)
        .build();
    win.add_css_class("workbench");
    let card = Pane::new(Orientation::Vertical, 12);
    card.set_css_classes(&["split", "card", "inventory"]);
    let head = row("bar", 8);
    head.append(&flexible(label("Saved issues", "group")));
    head.append(&label("Local copy", "sub"));
    card.append(&head);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search by issue, project or status"));
    search.add_css_class("issue-search");
    card.append(&search);
    let rows = Pane::new(Orientation::Vertical, 4);
    card.append(
        &gtk::ScrolledWindow::builder()
            .child(&rows)
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build(),
    );
    let footer = row("footer", 10);
    let count = flexible(label("Reading the last successful import…", "sub"));
    footer.append(&count);
    let cancel = button("Close");
    let weak = win.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(win) = weak.upgrade() {
            win.close();
        }
    });
    footer.append(&cancel);
    card.append(&footer);
    win.set_child(Some(&card));
    let weak = win.downgrade();
    search.connect_stop_search(move |_| {
        if let Some(win) = weak.upgrade() {
            win.close();
        }
    });
    let weak = win.downgrade();
    let task = gio::spawn_blocking(sync::saved_notes);
    let selected = Rc::new(selected);
    glib::MainContext::default().spawn_local(async move {
        let notes = match task
            .await
            .unwrap_or(Err("Could not load the saved issues."))
        {
            Ok(notes) => notes,
            Err(error) => {
                count.set_label(error);
                return;
            }
        };
        let refresh = move |field: &gtk::SearchEntry| {
            while let Some(item) = rows.first_child() {
                rows.remove(&item);
            }
            let query = field.text().to_lowercase();
            let mut matches = 0;
            for note in notes.iter().filter(|note| {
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
                let item = Pane::new(Orientation::Vertical, 4);
                item.append(&flexible(label(&note.title, "subject")));
                item.append(&flexible(label(&note.detail, "sub")));
                b.set_child(Some(&item));
                let weak = weak.clone();
                let path = note.path.clone();
                let selected = selected.clone();
                b.connect_clicked(move |_| {
                    if let Some(win) = weak.upgrade() {
                        win.close();
                        selected(path.clone());
                    }
                });
                rows.append(&b);
            }
            let text = if matches > 100 {
                format!("Showing 100 of {matches}   ·   Refine your search")
            } else {
                match matches {
                    0 => "No matching notes".to_owned(),
                    1 => "1 note   ·   Select to open".to_owned(),
                    _ => format!("{matches} notes   ·   Select one to open it"),
                }
            };
            count.set_label(&text);
        };
        refresh(&search);
        search.connect_search_changed(refresh);
    });
    win.present();
}
