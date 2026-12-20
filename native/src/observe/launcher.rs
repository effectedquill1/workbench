//! The only path from a user action to a new Herdr process.
use super::{Observer, action};
use crate::{Orientation, Pane, flexible, glib, herdr::launch, icon, label, row, tools::TOOLS};
use gtk::{gio, prelude::*};
use std::{collections::BTreeMap, path::PathBuf, rc::Rc};

pub(super) fn open(view: &Rc<Observer>, parent: &gtk::ApplicationWindow) {
    let client = view.client.borrow();
    let session = client.session.clone();
    let generation = view.generation.get();
    let mut anchors = BTreeMap::new();
    for pane in view.panes.borrow().iter() {
        if client.target.as_ref() == Some(&pane.target) {
            anchors.insert(pane.workspace_id.clone(), pane.clone());
        } else {
            anchors
                .entry(pane.workspace_id.clone())
                .or_insert_with(|| pane.clone());
        }
    }
    if !view.online.get() || anchors.is_empty() {
        return;
    }
    let anchors: Vec<_> = anchors.into_values().collect();
    let win = gtk::Window::builder()
        .title("Start in Herdr")
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .resizable(false)
        .default_width(488)
        .build();
    win.set_css_classes(&["workbench", "launch-window"]);
    let body = Pane::new(Orientation::Vertical, 14);
    body.add_css_class("launch-body");
    win.set_child(Some(&body));
    let title = row("launch-title", 10);
    title.append(&icon("utilities-terminal"));
    title.append(&flexible(label("New Herdr tab", "brand")));
    let session_label = label(&session, "id");
    session_label.set_max_width_chars(21);
    session_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    session_label.set_tooltip_text(Some(&session));
    title.append(&session_label);
    body.append(&title);

    let grid = gtk::Grid::builder()
        .column_homogeneous(true)
        .column_spacing(8)
        .row_spacing(8)
        .build();
    let mut choices: Vec<gtk::ToggleButton> = Vec::new();
    for (i, tool) in TOOLS.iter().enumerate() {
        let option = gtk::ToggleButton::with_label(tool.label());
        option.set_tooltip_text(Some(tool.executable()));
        option.add_css_class("agent-option");
        option.set_group(choices.first());
        option.set_active(i == 0);
        option.set_hexpand(true);
        grid.attach(&option, (i % 2) as i32, (i / 2) as i32, 1, 1);
        choices.push(option);
    }
    body.append(&grid);
    let workspace_line = row("launch-field", 12);
    workspace_line.append(&label("Workspace", "sub"));
    let names: Vec<_> = anchors
        .iter()
        .map(|p| {
            if p.workspace == p.workspace_id {
                p.workspace.clone()
            } else {
                format!("{}   ·   {}", p.workspace, p.workspace_id)
            }
        })
        .collect();
    let workspace =
        gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
    workspace.set_hexpand(true);
    if let Some(index) = anchors
        .iter()
        .position(|p| client.target.as_ref() == Some(&p.target))
    {
        workspace.set_selected(index as u32);
    }
    workspace_line.append(&workspace);
    body.append(&workspace_line);

    let folder_line = row("launch-field", 8);
    let folder = gtk::Entry::builder()
        .placeholder_text("Full path to a trusted project folder")
        .hexpand(true)
        .build();
    folder.add_css_class("session-name");
    folder_line.append(&folder);
    let browse = action("Choose folder");
    folder_line.append(&browse);
    body.append(&folder_line);
    let message = label(
        "The tool runs in your folder. Choose Take control to reply. Closing Workbench leaves the tab running.",
        "sub",
    );
    message.set_wrap(true);
    message.set_height_request(42);
    message.set_max_width_chars(49);
    let warning = message.clone();
    let target = folder.downgrade();
    browse.connect_clicked(move |b| {
        let parent = b.root().and_downcast::<gtk::Window>();
        let target = target.clone();
        let warning = warning.clone();
        gtk::FileDialog::builder()
            .title("Project folder")
            .accept_label("Choose")
            .build()
            .select_folder(parent.as_ref(), gio::Cancellable::NONE, move |result| {
                if let (Some(entry), Ok(file)) = (target.upgrade(), result) {
                    if let Some(path) = file.path()
                        && let Some(text) = path.to_str()
                        && !text.contains(char::is_control)
                        && text.len() <= 4096
                    {
                        entry.set_text(text);
                    } else {
                        entry.set_text("");
                        warning.add_css_class("attention");
                        warning.set_label(launch::Failure::Folder.message());
                    }
                }
            });
    });
    body.append(&message);

    let controls = row("launch-controls", 10);
    let spinner = gtk::Spinner::new();
    spinner.set_hexpand(true);
    spinner.set_halign(gtk::Align::Start);
    controls.append(&spinner);
    let cancel = action("Cancel");
    let start = action("Start & view");
    start.add_css_class("launch-start");
    start.set_sensitive(false);
    controls.append(&cancel);
    controls.append(&start);
    body.append(&controls);

    let window = win.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(window) = window.upgrade() {
            window.close();
        }
    });
    let submit = start.downgrade();
    folder.connect_changed(move |field| {
        if let Some(button) = submit.upgrade() {
            button.set_sensitive(field.text().starts_with('/'));
        }
    });
    let weak = Rc::downgrade(view);
    let window = win.downgrade();
    gtk::prelude::GtkWindowExt::set_focus(&win, Some(&folder));
    start.connect_clicked(move |button| {
        let (Some(view), Some(win)) = (weak.upgrade(), window.upgrade()) else {
            return;
        };
        if !button.is_visible() || !button.is_sensitive() || view.generation.get() != generation {
            return;
        }
        let Some(anchor) = anchors.get(workspace.selected() as usize).cloned() else {
            return;
        };
        let Some(index) = choices.iter().position(|option| option.is_active()) else {
            return;
        };
        let tool = TOOLS[index];
        let path = PathBuf::from(folder.text().as_str());
        let session = session.clone();
        let name = session.clone();
        let weak = weak.clone();
        let window = window.clone();
        let message = message.clone();
        let spinner = spinner.clone();
        let submit = button.clone();
        let cancel = cancel.clone();
        let Some(body) = win.child() else { return };
        win.set_deletable(false);
        body.set_sensitive(false);
        spinner.start();
        message.remove_css_class("attention");
        message.set_label(&format!("Starting {} in a new tab…", tool.label()));
        let work = gio::spawn_blocking(move || launch::start(&name, &anchor, tool, &path));
        glib::MainContext::default().spawn_local(async move {
            let result = work.await.unwrap_or(Err(launch::Failure::Unverified));
            let Some(win) = window.upgrade() else { return };
            spinner.stop();
            win.set_deletable(true);
            match result {
                Ok(target) => {
                    win.close();
                    if let Some(view) = weak.upgrade()
                        && view.generation.get() == generation
                    {
                        view.all.set_active(true);
                        view.search.set_text("");
                        view.select(session, Some(target));
                    }
                }
                Err(error) => {
                    if matches!(
                        error,
                        launch::Failure::Unverified | launch::Failure::Changed
                    ) {
                        // A second click or a held key must not retry an ambiguous launch.
                        submit.set_visible(false);
                        cancel.set_label("Close");
                    }
                    body.set_sensitive(true);
                    message.add_css_class("attention");
                    message.set_label(error.message());
                }
            }
        });
    });
    let keys = gtk::EventControllerKey::new();
    let window = win.downgrade();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape
            && let Some(win) = window.upgrade()
            && win.is_deletable()
        {
            win.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(keys);
    win.present();
}
