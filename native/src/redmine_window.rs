//! Redmine setup, local browsing and separate, confirmed issue changes.
pub(crate) mod actions;
mod age;
mod project_search;
mod saved;
mod setup;
pub(crate) use setup::open;
mod timer;
use super::{
    Application, ApplicationWindow, Button, Orientation, Pane, flexible, glib, icon, label, logo,
    row,
};
use gtk::{Entry, Label, gio};
pub use saved::browse;
use sourceview5::prelude::*;
use workbench_preview::sync;

type Result<T> = std::result::Result<T, &'static str>;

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
    launch.set_tooltip_text(Some("Set up Redmine, Obsidian and background sync"));
    let weak = app.downgrade();
    launch.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            open(&app);
        }
    });
    launch
}

fn append_changes(paths: &mut String, plan: &sync::Plan) {
    let initial = paths.len();
    for (change, names) in [("New", plan.new_files()), ("Changed", plan.changed_files())] {
        for name in names {
            paths.push_str(&format!("{change:<10}{name}\n"));
        }
    }
    if paths.len() == initial {
        paths.push_str("No Markdown changes. Apply to refresh the import time.");
    }
}

fn show_changes(files: &gtk::TextView, paths: &str) {
    let buf = files.buffer();
    buf.set_text(paths);
    let mut start = buf.start_iter();
    buf.place_cursor(&start);
    files.scroll_to_iter(&mut start, 0., true, 0., 0.);
}
