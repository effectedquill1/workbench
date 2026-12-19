//! Choose a verified pane and an imported issue. Only the footer actions write.
use crate::{Orientation, Pane, activity, flexible, icon, label, observe::action, row};
use gtk::{Button, Label, glib, prelude::*};
use std::{cell::Cell, rc::Rc};
use workbench_preview::sync::{GraphCatalog, links::Target};

struct Picker {
    rows: Vec<(String, Option<Target>)>,
    catalog: Rc<GraphCatalog>,
    panes: gtk::DropDown,
    current: Label,
    results: Pane,
    count: Label,
    choice: Cell<Option<Target>>,
    submit: Button,
    unlink: Button,
}

impl Picker {
    fn linked(&self) -> Option<Target> {
        self.rows.get(self.panes.selected() as usize)?.1
    }

    fn refresh(self: &Rc<Self>, search: &gtk::SearchEntry) {
        let linked = self.linked();
        let description = match linked {
            Some(t) => self
                .catalog
                .issues
                .iter()
                .find(|i| i.id == t.issue && i.project == t.project)
                .map_or_else(
                    || format!("Linked to #{}   ·   Outside this import", t.issue),
                    |i| format!("Linked to #{}   ·   {}", i.id, i.subject),
                ),
            None => "This pane has no linked issue.".into(),
        };
        self.current.set_label(&description);
        self.current.set_tooltip_text(Some(&description));
        self.unlink.set_visible(linked.is_some());
        self.submit
            .set_label(if linked.is_some() { "Replace" } else { "Link" });
        self.submit.set_sensitive(false);
        self.choice.set(None);
        while let Some(child) = self.results.first_child() {
            self.results.remove(&child);
        }
        let text = search.text();
        let query = text.trim();
        let number = query.strip_prefix('#').and_then(|q| q.parse::<u64>().ok());
        let mut group = None;
        let mut shown = 0;
        for issue in self.catalog.issues.iter().rev() {
            let project = &self.catalog.projects[&issue.project];
            if !number.map_or_else(
                || activity::matches(query, project, &issue.subject, &issue.id.to_string()),
                |id| id == issue.id,
            ) {
                continue;
            }
            shown += 1;
            if shown > 30 {
                break;
            }
            let target = Target {
                project: issue.project,
                issue: issue.id,
            };
            let button = gtk::ToggleButton::new();
            button.add_css_class("issue");
            button.set_group(group.as_ref());
            group.get_or_insert_with(|| button.clone());
            let item = Pane::new(Orientation::Vertical, 3);
            let title = format!("#{}   {}", issue.id, issue.subject);
            let detail = format!("{}   ·   {}", project, issue.status);
            item.append(&flexible(label(&title, "project-name")));
            item.append(&flexible(label(&detail, "sub")));
            button.set_tooltip_text(Some(&format!("{title}\n{detail}")));
            button.set_child(Some(&item));
            let weak = Rc::downgrade(self);
            button.connect_toggled(move |b| {
                if b.is_active() {
                    b.add_css_class("active");
                    if let Some(picker) = weak.upgrade() {
                        picker.choice.set(Some(target));
                        picker.submit.set_sensitive(picker.linked() != Some(target));
                    }
                } else {
                    b.remove_css_class("active");
                    if let Some(picker) = weak.upgrade()
                        && picker.choice.get() == Some(target)
                    {
                        picker.choice.set(None);
                        picker.submit.set_sensitive(false);
                    }
                }
            });
            self.results.append(&button);
        }
        self.count.set_label(match shown {
            0 => "No matches. Try another issue number, title or project.",
            31 => "Showing 30 issues. Refine your search for more.",
            _ => "Choose an issue. This link stays on your computer.",
        });
    }
}

pub(super) fn open(
    parent: &gtk::ApplicationWindow,
    rows: Vec<(String, Option<Target>)>,
    selected: usize,
    catalog: Rc<GraphCatalog>,
    apply: impl Fn(usize, Option<Target>) -> Result<(), &'static str> + 'static,
) {
    if rows.is_empty() {
        return;
    }
    let win = gtk::Window::builder()
        .title("Link a pane")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(570)
        .default_height(614)
        .build();
    win.set_css_classes(&["workbench", "launch-window"]);
    let body = Pane::new(Orientation::Vertical, 10);
    body.add_css_class("launch-body");
    win.set_child(Some(&body));
    let title = row("launch-title", 10);
    title.append(&icon("insert-link"));
    title.append(&flexible(label("Link a pane", "brand")));
    title.append(&label("Redmine", "sub"));
    body.append(&title);

    let pane_row = row("launch-field", 12);
    pane_row.append(&label("Herdr pane", "sub"));
    let names: Vec<_> = rows
        .iter()
        .map(|(name, _)| {
            let len = name.chars().count();
            if len <= 48 {
                name.clone()
            } else {
                format!(
                    "{}…{}",
                    name.chars().take(26).collect::<String>(),
                    name.chars().skip(len - 20).collect::<String>()
                )
            }
        })
        .collect();
    let panes = gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
    panes.set_hexpand(true);
    panes.set_selected(selected.min(rows.len() - 1) as u32);
    pane_row.append(&panes);
    body.append(&pane_row);
    let current = flexible(label("", "sub"));
    body.append(&current);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Find by #number, title or project")
        .build();
    search.add_css_class("issue-search");
    body.append(&search);
    let results = Pane::new(Orientation::Vertical, 4);
    body.append(
        &gtk::ScrolledWindow::builder()
            .vexpand(true)
            .min_content_height(130)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&results)
            .build(),
    );
    let count = flexible(label("", "sub"));
    body.append(&count);
    let error = label("", "attention");
    error.set_wrap(true);
    error.set_visible(false);
    body.append(&error);
    let controls = row("launch-controls", 10);
    let unlink = action("Unlink");
    let cancel = action("Cancel");
    let submit = action("Link");
    submit.add_css_class("launch-start");
    controls.append(&unlink);
    controls.append(&flexible(label("", "sub")));
    controls.append(&cancel);
    controls.append(&submit);
    body.append(&controls);

    let picker = Rc::new(Picker {
        rows,
        catalog,
        panes,
        current,
        results,
        count,
        choice: Cell::new(None),
        submit,
        unlink,
    });
    let weak = Rc::downgrade(&picker);
    let field = search.downgrade();
    picker.panes.connect_selected_notify(move |_| {
        if let (Some(p), Some(field)) = (weak.upgrade(), field.upgrade()) {
            p.refresh(&field);
        }
    });
    let weak = Rc::downgrade(&picker);
    search.connect_activate(move |_| {
        if let Some(p) = weak.upgrade()
            && let Some(first) = p.results.first_child().and_downcast::<gtk::ToggleButton>()
        {
            first.set_active(true);
            p.submit.grab_focus();
        }
    });

    let apply = Rc::new(apply);
    for (button, removing) in [(&picker.submit, false), (&picker.unlink, true)] {
        let weak = Rc::downgrade(&picker);
        let window = win.downgrade();
        let apply = apply.clone();
        let error = error.clone();
        button.connect_clicked(move |_| {
            let (Some(p), Some(window)) = (weak.upgrade(), window.upgrade()) else {
                return;
            };
            let target = if removing {
                None
            } else {
                let Some(target) = p.choice.get() else { return };
                Some(target)
            };
            let index = p.panes.selected() as usize;
            if index >= p.rows.len() || p.linked() == target {
                return;
            }
            match apply(index, target) {
                Ok(()) => window.close(),
                Err(reason) => {
                    error.set_label(reason);
                    error.set_visible(true);
                }
            }
        });
    }
    let window = win.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(window) = window.upgrade() {
            window.close();
        }
    });
    let keys = gtk::EventControllerKey::new();
    let window = win.downgrade();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape
            && let Some(win) = window.upgrade()
        {
            win.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(keys);
    picker.refresh(&search);
    search.connect_changed(move |field| picker.refresh(field));
    gtk::prelude::GtkWindowExt::set_focus(&win, Some(&search));
    win.present();
}
