//! Guided setup. Only an explicit confirmation publishes the reviewed files
//! or changes the user's timer. Changing servers also clears the credential.
mod layout;

use super::{
    Application, ApplicationWindow, Button, Entry, Label, Orientation, Pane, Result, button, field,
    flexible, gio, glib, icon, label, logo, project_search, row, sync, timer,
};
use gtk::{
    gdk::{Key, ModifierType as Mods},
    prelude::*,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    path::{Path, PathBuf},
    rc::Rc,
};
use sync::Settings;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Connection,
    Projects,
    Review,
    Background,
    ConfirmTimer(bool),
}

struct Wizard {
    win: glib::WeakRef<ApplicationWindow>,
    pages: gtk::Stack,
    stages: Vec<Label>,
    step: Cell<Step>,
    url: Entry,
    vault: Entry,
    key: Entry,
    secret: gtk::PasswordEntry,
    use_file: gtk::CheckButton,
    manage: Button,
    account: Label,
    search: gtk::SearchEntry,
    rows: Pane,
    count: Label,
    projects: RefCell<Vec<(u64, String)>>,
    selected: RefCell<BTreeSet<u64>>,
    destination: Label,
    files: gtk::TextView,
    plan: RefCell<Option<sync::Plan>>,
    verified: RefCell<Option<sync::VerifiedKey>>,
    previewing: Cell<bool>,
    saved: RefCell<Option<Settings>>,
    schedule_title: Label,
    schedule_detail: Label,
    schedule_status: Label,
    spinner: gtk::Spinner,
    message: Label,
    back: Button,
    next: Button,
    secondary: Button,
    confirm: Button,
}

pub(crate) fn open(app: &Application) {
    let (win, wizard) = layout::build(app);
    wizard.wire(&win);
    wizard.load();
    win.connect_close_request(move |_| {
        if wizard.busy() && !wizard.previewing.get() {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    win.present();
}

impl Wizard {
    fn settings(&self) -> Settings {
        Settings {
            url: self.url.text().trim().to_owned(),
            key_file: self.key.text().into(),
            vault: self.vault.text().into(),
            projects: self.selected.borrow().iter().copied().collect(),
        }
    }

    fn busy(&self) -> bool {
        self.spinner.is_spinning()
    }

    fn notice(&self, text: &str, error: bool) {
        self.message.set_text(text);
        self.message
            .set_css_classes(&["status", if error { "attention" } else { "sub" }]);
    }

    fn refresh(&self) {
        let file = self.use_file.is_active();
        let count = self.selected.borrow().len();
        self.count.set_text(&format!("{count} selected"));
        let idle = !self.busy();
        self.back.set_sensitive(idle || self.previewing.get());
        self.confirm.set_sensitive(idle);
        self.secondary.set_sensitive(idle);
        self.manage.set_sensitive(idle);
        let ready = match self.step.get() {
            Step::Connection => {
                self.next.set_label(if file {
                    "Connect"
                } else {
                    "Connect and save key"
                });
                !self.url.text().trim().is_empty()
                    && !self.vault.text().is_empty()
                    && if file {
                        !self.key.text().is_empty()
                    } else {
                        !self.secret.text().is_empty()
                    }
            }
            Step::Projects => (1..=500).contains(&count),
            _ => true,
        };
        self.next.set_sensitive(idle && ready);
    }

    fn show(&self, step: Step) {
        self.step.set(step);
        let (page, index, back) = match step {
            Step::Connection => ("connection", 0, "Close"),
            Step::Projects => ("projects", 1, "Back"),
            Step::Review => ("review", 2, "Back"),
            Step::Background => ("background", 3, "Finish"),
            Step::ConfirmTimer(_) => ("background", 3, "Cancel"),
        };
        for (i, stage) in self.stages.iter().enumerate() {
            stage.set_css_classes(&[
                "setup-step",
                if i == index {
                    "current"
                } else if i < index {
                    "passed"
                } else {
                    "upcoming"
                },
            ]);
        }
        self.back.set_label(back);
        self.manage
            .set_visible(step == Step::Connection && self.saved.borrow().is_some());
        self.pages.set_visible_child_name(page);
        self.next
            .set_visible(matches!(step, Step::Connection | Step::Projects));
        self.secondary.set_visible(false);
        self.confirm
            .set_visible(matches!(step, Step::Review | Step::ConfirmTimer(_)));
        self.refresh();
        self.notice("", false);
        match step {
            Step::Connection => {
                self.url.grab_focus();
            }
            Step::Projects => {
                self.next.set_label("Preview import");
                self.search.grab_focus();
            }
            Step::Review => {
                self.confirm.set_label("Apply and save");
                self.back.grab_focus();
            }
            Step::Background | Step::ConfirmTimer(_) => {
                self.back.grab_focus();
            }
        }
    }

    fn run<T: Send + 'static>(
        self: &Rc<Self>,
        pending: &str,
        task: impl FnOnce() -> Result<T> + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + 'static,
    ) {
        if self.busy() {
            return;
        }
        self.back.grab_focus();
        self.spinner.start();
        self.pages.set_sensitive(false);
        self.refresh();
        self.notice(pending, false);
        let weak = Rc::downgrade(self);
        let work = gio::spawn_blocking(task);
        glib::MainContext::default().spawn_local(async move {
            let result = work.await.unwrap_or(Err(
                "Setup stopped unexpectedly. Check the current state before trying again.",
            ));
            let Some(w) = weak.upgrade() else { return };
            if w.previewing.replace(false) {
                w.back.set_label("Back");
            }
            w.spinner.stop();
            w.pages.set_sensitive(true);
            w.refresh();
            match result {
                Ok(value) => done(&w, value),
                Err(error) => {
                    if w.step.get() == Step::Review && w.plan.borrow().is_none() {
                        w.show(Step::Projects);
                    }
                    w.notice(error, true);
                    w.back.grab_focus();
                }
            }
        });
    }

    fn load(self: &Rc<Self>) {
        self.show(Step::Connection);
        self.run(
            "Reading local settings…",
            || {
                let settings = sync::load()?;
                let status = if settings.url.is_empty() {
                    String::new()
                } else {
                    sync::status(&settings).unwrap_or_else(String::from)
                };
                Ok((settings, status))
            },
            |w, (s, status)| {
                if !s.url.is_empty() {
                    w.url.set_text(&s.url);
                    w.vault.set_text(&s.vault);
                    w.use_file.set_active(true);
                    w.key.set_text(&s.key_file);
                    w.selected.replace(s.projects.iter().copied().collect());
                    w.saved.replace(Some(s));
                }
                w.show(Step::Connection);
                w.notice(&status, false);
            },
        );
    }

    fn connect(self: &Rc<Self>) {
        let settings = self.settings();
        let secret = (!self.use_file.is_active()).then(|| self.secret.text().to_string());
        self.run(
            "Checking the account and loading projects…",
            move || sync::connect(&settings, secret.as_deref()),
            |w, connection| {
                w.verified.replace(Some(connection.verified));
                w.secret.set_text("");
                w.use_file.set_active(true);
                w.key.set_text(&connection.key_file);
                w.account.set_text(&format!(
                    "{}    /    {}",
                    w.url.text().trim(),
                    connection.account
                ));
                let ids: BTreeSet<_> = connection.projects.iter().map(|p| p.0).collect();
                w.selected.borrow_mut().retain(|id| ids.contains(id));
                w.projects.replace(connection.projects);
                w.search.set_text("");
                w.filter();
                w.show(Step::Projects);
            },
        );
    }

    fn filter(self: &Rc<Self>) {
        while let Some(c) = self.rows.first_child() {
            self.rows.remove(&c);
        }
        let query = self.search.text();
        let projects = self.projects.borrow();
        let mut n = 0;
        for (id, name) in projects
            .iter()
            .filter(|(id, name)| project_search::matches(*id, name, &query))
        {
            n += 1;
            if n > 150 {
                break;
            }
            let id = *id;
            let pick = gtk::CheckButton::new();
            let line = row("setup-project", 10);
            line.append(&flexible(label(name, "subject")));
            line.append(&label(&format!("#{id}"), "id"));
            pick.set_child(Some(&line));
            pick.set_active(self.selected.borrow().contains(&id));
            pick.set_tooltip_text(Some(name));
            let weak = Rc::downgrade(self);
            pick.connect_toggled(move |b| {
                let Some(w) = weak.upgrade() else { return };
                if b.is_active() {
                    w.selected.borrow_mut().insert(id);
                } else {
                    w.selected.borrow_mut().remove(&id);
                }
                w.refresh();
                w.notice(
                    if w.selected.borrow().len() > 500 {
                        "Select up to 500 projects."
                    } else {
                        ""
                    },
                    w.selected.borrow().len() > 500,
                );
            });
            self.rows.append(&pick);
        }
        if n == 0 {
            self.rows
                .append(&label("No projects match this search.", "sub"));
        }
        if n > 150 {
            self.rows.append(&label(
                "Showing 150 projects. Refine your search for more.",
                "sub",
            ));
        }
    }

    fn preview(self: &Rc<Self>) {
        let Some(verified) = self.verified.borrow().clone() else {
            return;
        };
        self.previewing.set(true);
        self.back.set_label("Close");
        let settings = self.settings();
        self.run(
            "Checking issues and local files…",
            move || sync::preview_verified(&settings, &verified),
            |w, plan| {
                if plan.blocked() {
                    w.notice(&plan.summary(), true);
                    return;
                }
                let target = format!("{}    →    {}", w.account.text(), w.vault.text());
                w.destination.set_text(&target);
                w.destination.set_tooltip_text(Some(&target));
                let mut text = String::new();
                let selection = w.selected.borrow();
                for (id, name) in w
                    .projects
                    .borrow()
                    .iter()
                    .filter(|(id, _)| selection.contains(id))
                {
                    text.push_str(&format!("#{id}  {name}\n"));
                }
                text.push('\n');
                super::append_changes(&mut text, &plan);
                let summary = plan.summary();
                w.plan.replace(Some(plan));
                super::show_changes(&w.files, &text);
                w.show(Step::Review);
                w.notice(&summary, false);
            },
        );
    }

    fn apply(self: &Rc<Self>) {
        let Some(plan) = self.plan.take() else { return };
        let settings = self.settings();
        self.confirm.set_visible(false);
        self.run(
            "Writing Markdown and saving settings…",
            move || sync::apply(plan),
            move |w, report| {
                w.saved.replace(Some(settings));
                w.background(&report);
            },
        );
    }

    fn background(self: &Rc<Self>, report: &str) {
        self.show(Step::Background);
        self.schedule_title.set_text("Background sync");
        self.schedule_status.set_text("Checking timer…");
        self.schedule_detail
            .set_text("Your saved projects can refresh while Workbench and Obsidian are closed.");
        let report = report.to_owned();
        let saved = self.saved.borrow().clone();
        self.run(
            "Checking the systemd user timer…",
            move || Ok((timer::inspect(), check_ready(saved.as_ref()).err())),
            move |w, (state, warning)| {
                w.schedule_status.set_text(state.label);
                w.next.set_visible(state.can_enable && warning.is_none());
                w.next.set_label("Enable sync…");
                w.secondary.set_visible(state.can_disable);
                let detail = if let Some(reason) = warning {
                    reason
                } else if state.can_enable || state.can_disable {
                    "The timer imports your saved projects into Obsidian while both apps are closed. \
                     The default interval is five minutes. It never posts changes to Redmine."
                } else {
                    "Manual import still works. Check that the Workbench user service and timer \
                     are installed and that your user session is running."
                };
                w.schedule_detail.set_text(detail);
                w.notice(&report, false);
                w.back.grab_focus();
            },
        );
    }

    fn timer_review(&self, enable: bool) {
        let Some(s) = self.saved.borrow().clone() else {
            return;
        };
        self.show(Step::ConfirmTimer(enable));
        let (title, text, action) = if enable {
            (
                "Enable background sync?",
                format!(
                    "The user timer can run immediately and on future sign-ins. It will fetch the saved projects from {} and update generated files in {}. Personal notes stay separate.",
                    s.url, s.vault
                ),
                "Enable now",
            )
        } else {
            (
                "Disable background sync?",
                "Stop future automatic imports for this user, including after sign-in. \
                 A running import may still finish. Your notes and settings will stay available."
                    .into(),
                "Disable now",
            )
        };
        self.schedule_title.set_text(title);
        self.schedule_detail.set_text(&text);
        self.confirm.set_label(action);
        self.back.grab_focus();
    }

    fn change_timer(self: &Rc<Self>, enable: bool) {
        let saved = self.saved.borrow().clone();
        self.show(Step::Background);
        self.schedule_title.set_text("Background sync");
        self.schedule_status.set_text("Checking timer…");
        self.schedule_detail
            .set_text("Waiting for the systemd user manager.");
        self.run(
            "Applying your timer choice…",
            move || {
                let result = if enable {
                    check_ready(saved.as_ref()).and_then(|_| timer::set_enabled(true))
                } else {
                    timer::set_enabled(false)
                };
                Ok(result)
            },
            move |w, result| {
                match result {
                    Ok(state) => {
                        w.schedule_status.set_text(state.label);
                        w.schedule_detail.set_text(if enable {
                            "The timer will refresh your saved projects automatically. \
                             Check the last successful import in Saved issues."
                        } else {
                            "Background sync is off. Use Preview sync in Saved issues for a manual refresh."
                        });
                        w.notice("Timer setting verified.", false);
                    }
                    Err(err) => {
                        w.schedule_status.set_text("Change unconfirmed");
                        w.schedule_detail.set_text("Reopen Background sync to check the current timer state.");
                        w.notice(err, true);
                    }
                }
                w.back.grab_focus();
            },
        );
    }

    fn go_back(self: &Rc<Self>) {
        if self.previewing.get()
            && let Some(win) = self.win.upgrade()
        {
            win.close();
            return;
        }
        if self.busy() {
            return;
        }
        match self.step.get() {
            Step::Projects => {
                self.verified.take();
                self.show(Step::Connection);
            }
            Step::Review => {
                self.plan.take();
                self.show(Step::Projects);
            }
            Step::ConfirmTimer(_) => self.background(""),
            _ => {
                if let Some(win) = self.win.upgrade() {
                    win.close()
                }
            }
        }
    }

    fn advance(self: &Rc<Self>) {
        if self.busy() || !self.next.is_sensitive() || !self.next.is_visible() {
            return;
        }
        match self.step.get() {
            Step::Connection => self.connect(),
            Step::Projects => self.preview(),
            Step::Background => self.timer_review(true),
            _ => (),
        }
    }

    fn wire(self: &Rc<Self>, win: &ApplicationWindow) {
        for entry in [&self.url, &self.vault, &self.key] {
            let weak = Rc::downgrade(self);
            entry.connect_changed(move |entry| {
                let Some(w) = weak.upgrade() else { return };
                if entry == &w.url {
                    w.selected.borrow_mut().clear();
                    w.key.set_text("");
                    w.secret.set_text("");
                }
                w.notice("", false);
                w.refresh();
            });
        }
        let weak = Rc::downgrade(self);
        self.use_file.connect_toggled(move |_| {
            if let Some(w) = weak.upgrade() {
                w.secret.set_text("");
                w.refresh();
            }
        });
        let weak = Rc::downgrade(self);
        self.secret.connect_changed(move |_| {
            if let Some(w) = weak.upgrade() {
                w.refresh()
            }
        });
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(w) = weak.upgrade() {
                w.filter()
            }
        });
        for (b, action) in [
            (&self.back, Self::go_back as fn(&Rc<Self>)),
            (&self.next, Self::advance),
        ] {
            let weak = Rc::downgrade(self);
            b.connect_clicked(move |_| {
                if let Some(w) = weak.upgrade() {
                    action(&w)
                }
            });
        }
        let weak = Rc::downgrade(self);
        self.manage.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade()
                && !w.busy()
            {
                w.background("")
            }
        });
        let weak = Rc::downgrade(self);
        self.secondary.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade()
                && !w.busy()
                && w.step.get() == Step::Background
            {
                w.timer_review(false)
            }
        });
        let weak = Rc::downgrade(self);
        self.confirm.connect_clicked(move |_| {
            let Some(w) = weak.upgrade() else { return };
            if w.busy() {
                return;
            }
            match w.step.get() {
                Step::Review => w.apply(),
                Step::ConfirmTimer(enable) => w.change_timer(enable),
                _ => (),
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(w) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let ctrl = mods.contains(Mods::CONTROL_MASK)
                && !mods.intersects(Mods::SHIFT_MASK | Mods::ALT_MASK | Mods::SUPER_MASK);
            match key.to_lower() {
                Key::Escape => w.go_back(),
                Key::b if ctrl && w.manage.is_visible() && !w.busy() => w.background(""),
                Key::Return | Key::KP_Enter if ctrl => {
                    if matches!(w.step.get(), Step::Connection | Step::Projects) {
                        w.advance();
                    }
                }
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        win.add_controller(keys);
    }
}

// Only a working, saved import may be scheduled. Disabling always remains
// possible, including when the key, vault or executable is no longer present.
fn check_ready(expected: Option<&Settings>) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let saved = sync::saved_list()?.settings;
    let Some(expected) = expected else {
        return Err("Complete the first import before enabling sync.");
    };
    if saved.url != expected.url.trim_end_matches('/')
        || saved.key_file != expected.key_file
        || Path::new(&saved.vault) != Path::new(&expected.vault)
        || saved.projects != expected.projects
    {
        return Err("The saved selection changed. Reopen setup before enabling sync.");
    }
    sync::check_credential(&saved)?;
    let bin = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(".local/bin/workbench-sync"));
    if !bin
        .and_then(|p| p.metadata().ok())
        .is_some_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    {
        return Err("Install workbench-sync in ~/.local/bin before enabling background sync.");
    }
    Ok(())
}
