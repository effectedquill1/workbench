//! Editing, draft recovery and explicit saves for the live note pane.
use super::{NoteError, Watch, paths, store};
use gtk::{gio, glib, prelude::*};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

pub(super) fn display_text(raw: &str) -> &str {
    raw.strip_prefix('\u{feff}').unwrap_or(raw)
}

// GtkSourceView inserts LF on Return. Preserve the existing file's BOM and
// line ending convention without touching mixed endings or adding a final LF.
fn encode(original: Option<&str>, mut text: String) -> String {
    if let Some(raw) = original {
        if raw.starts_with('\u{feff}') {
            text.insert(0, '\u{feff}');
        }
        if raw.contains("\r\n") && !raw.replace("\r\n", "").contains('\n') {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
    }
    text
}

fn write(
    path: PathBuf,
    original: Option<&str>,
    text: &str,
    copy: bool,
) -> Result<PathBuf, store::Error> {
    if !copy {
        store::save(&path, original, text)?;
        return Ok(path);
    }
    // Each candidate is created exclusively. Never replace an earlier copy.
    for number in 1..=100 {
        let candidate = paths::copy_path(&path, number).ok_or(store::Error::Unsafe)?;
        match store::save(&candidate, None, text) {
            Ok(()) => return Ok(candidate),
            Err(store::Error::Conflict) => continue,
            Err(other) => return Err(other),
        }
    }
    Err(store::Error::Io)
}

impl Watch {
    pub(super) fn set_filename(&self, path: &Path) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.filename.set_label(&name);
        self.filename.set_tooltip_text(path.to_str());
    }

    // Async GTK pastes belong to their original buffer. Use a new buffer
    // when changing documents or returning to read-only mode. This isolates
    // undo history and prevents a late clipboard reply entering another note.
    fn replace_buffer(self: &Rc<Self>, text: &str, offset: i32) {
        let buffer = super::markdown_buffer();
        buffer.set_text(text);
        buffer.place_cursor(&buffer.iter_at_offset(offset.clamp(0, buffer.char_count())));
        buffer.set_modified(false);
        let weak = Rc::downgrade(self);
        buffer.connect_modified_changed(move |buffer| {
            if let Some(w) = weak.upgrade()
                && w.editing.get()
                && w.view.buffer() == *buffer
            {
                w.update_actions();
                if !w.dirty() && w.conflict.get() {
                    w.reload();
                }
            }
        });
        self.view.set_buffer(Some(&buffer));
    }

    pub(super) fn clear(self: &Rc<Self>) {
        self.stop();
        self.next_generation();
        self.choice.set(self.choice.get() + 1);
        self.path.take();
        self.summary.take();
        self.original.take();
        self.generated.set(false);
        self.conflict.set(false);
        self.has_text.set(false);
        self.set_editing(false);
        self.filename.set_label("");
        self.filename.set_tooltip_text(None);
        self.replace_buffer("", 0);
        self.banner.set_visible(false);
        self.stack.set_visible_child_name("empty");
        self.footer.set_label("No note selected");
        self.set_state("No note", "idle");
    }

    pub(super) fn dirty(&self) -> bool {
        self.editing.get() && (self.view.buffer().is_modified() || self.original.borrow().is_none())
    }

    pub(super) fn set_editing(self: &Rc<Self>, editing: bool) {
        if self.editing.replace(editing)
            && !editing
            && let Some(raw) = self.original.borrow().as_ref()
        {
            self.replace_buffer(display_text(raw), self.view.buffer().cursor_position());
        }
        self.view.set_cursor_visible(editing);
        if editing {
            self.card.add_css_class("editing");
            self.view.grab_focus();
        } else {
            self.card.remove_css_class("editing");
        }
        self.update_actions();
    }

    pub(super) fn update_actions(&self) {
        let editing = self.editing.get();
        let generated = self.generated.get();
        let busy = self.writing.get();
        let dirty = self.dirty();
        let linked = self.summary.borrow().is_some();
        let conflict = self.conflict.get() && dirty;
        self.view.set_editable(editing && !busy);
        self.kind.set_label(if generated {
            "Redmine"
        } else if linked {
            "Personal"
        } else {
            "Markdown"
        });
        for button in [&self.linked, &self.update] {
            button.set_visible(linked && self.has_text.get());
            button.set_sensitive(!busy);
        }
        self.linked
            .set_label(if generated { "My note" } else { "Summary" });
        self.edit.set_visible(self.has_text.get() && !generated);
        self.edit.set_sensitive(!busy);
        self.edit.set_label(if dirty {
            "Discard"
        } else if editing {
            "Done"
        } else {
            "Edit"
        });
        self.save.set_visible(editing);
        self.save.set_sensitive(dirty && !busy);
        self.save.set_label(if busy {
            "Saving…"
        } else if conflict {
            "Save a copy"
        } else {
            "Save"
        });
        self.save.set_tooltip_text(Some(if conflict {
            "Save a separate file   ·   Ctrl Shift S"
        } else {
            "Save this note   ·   Ctrl S"
        }));
        if busy {
            self.set_state("Saving", "idle");
        } else if conflict {
            self.set_state("Conflict", "attention");
            self.footer.set_label("");
        } else if dirty {
            self.set_state("Unsaved", "draft");
            self.footer.set_label(if self.original.borrow().is_none() {
                "New note"
            } else {
                "Ctrl S"
            });
        } else if self.has_text.get() {
            let (state, class) = super::loaded_state(self.watching());
            self.set_state(
                if editing && self.watching() {
                    "Editing"
                } else {
                    state
                },
                class,
            );
            self.footer.set_label(if generated {
                "Read only   ·   Redmine import"
            } else if editing {
                "Saved"
            } else {
                "Read only"
            });
        }
    }

    pub(super) fn banner_actions(&self, draft: bool) {
        self.choose_button.set_visible(!draft);
        self.retry_button.set_visible(!draft);
        self.reload_button.set_visible(draft);
    }

    pub(super) fn warn_draft(&self, title: &str, detail: &str) {
        self.conflict.set(true);
        self.banner_actions(true);
        self.banner_title.set_label(title);
        self.banner_detail.set_label(detail);
        self.banner.set_visible(true);
        self.update_actions();
    }

    fn changed_elsewhere(&self) {
        self.warn_draft("Changed outside Workbench",
            "Your draft is still here. Save a copy to keep both versions, or reload the file to discard this draft.");
    }

    pub(super) fn read_result(self: &Rc<Self>, raw: String) {
        if self.dirty() {
            if self.original.borrow().as_ref() != Some(&raw) {
                self.changed_elsewhere();
            } else {
                self.conflict.set(false);
                self.banner.set_visible(false);
                self.update_actions();
            }
            return;
        }
        let opening = !self.has_text.get();
        let linked = !self.generated.get() && self.summary.borrow().is_some();
        if self.original.borrow().as_ref() != Some(&raw) {
            let scroll = self.scroll.vadjustment();
            let position = if opening { 0.0 } else { scroll.value() };
            let offset = if opening {
                0
            } else {
                self.view.buffer().cursor_position()
            };
            self.replace_buffer(display_text(&raw), offset);
            self.original.replace(Some(raw));
            glib::idle_add_local_once(move || scroll.set_value(position));
        }
        self.conflict.set(false);
        self.has_text.set(true);
        self.stack.set_visible_child_name("note");
        self.banner.set_visible(false);
        if opening && linked {
            self.set_editing(true);
        } else {
            self.update_actions();
        }
        if !self.watching() {
            self.show_banner(&NoteError::Unwatched, false);
        }
    }

    pub(super) fn new_issue_note(self: &Rc<Self>) -> bool {
        if self.generated.get() || self.original.borrow().is_some() {
            return false;
        }
        let Some(template) = self.summary.borrow().as_deref().and_then(paths::template) else {
            return false;
        };
        if !self.has_text.replace(true) {
            self.stack.set_visible_child_name("note");
            self.banner.set_visible(false);
            self.replace_buffer(&template, i32::MAX);
            self.view.buffer().set_modified(true);
            self.set_editing(true);
        }
        true
    }

    fn switch_link(self: &Rc<Self>) {
        let Some(summary) = self.summary.borrow().clone() else {
            return;
        };
        self.before_change(move |w| {
            if w.generated.get() {
                if let Some(path) = paths::personal(&summary) {
                    w.watch(path, false, Some(summary));
                }
            } else {
                w.open_path(summary, true);
            }
        });
    }

    fn discard(self: &Rc<Self>, reload: bool) {
        let current = self.path.borrow().clone();
        let summary = self.summary.borrow().clone();
        self.before_change(move |w| {
            if w.editing.get() {
                w.set_editing(false);
            } else if w.path.borrow().is_none()
                && let Some(path) = summary
            {
                if reload && let Some(current) = current {
                    w.watch(current, false, Some(path));
                } else {
                    w.open_path(path, true);
                }
            }
        });
    }

    fn edit_toggle(self: &Rc<Self>) {
        if !self.edit.is_visible() || !self.edit.is_sensitive() || self.generated.get() {
            return;
        }
        if self.dirty() {
            self.discard(false);
        } else {
            self.set_editing(!self.editing.get());
        }
    }

    fn save_then(self: &Rc<Self>, copy: bool, next: impl FnOnce(&Rc<Self>) + 'static) {
        if !self.dirty() || self.writing.get() || self.generated.get() || self.prompting.get() {
            return;
        }
        if self.conflict.get() && !copy {
            return;
        }
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        let original = self.original.borrow().clone();
        let buffer = self.view.buffer();
        let (a, b) = buffer.bounds();
        let draft = buffer.text(&a, &b, true);
        let text = encode(original.as_deref(), draft.to_string());
        self.writing.set(true);
        self.next_generation();
        self.choice.set(self.choice.get() + 1);
        self.update_actions();
        let task = gio::spawn_blocking(move || {
            write(path, original.as_deref(), &text, copy).map(|path| (path, text))
        });
        let weak = Rc::downgrade(self);
        glib::MainContext::default().spawn_local(async move {
            let result = task.await.unwrap_or(Err(store::Error::Io));
            let Some(w) = weak.upgrade() else { return };
            w.writing.set(false);
            match result {
                Ok((path,text)) => {
                    w.stop();
                    w.set_filename(&path);
                    w.path.replace(Some(path));
                    if copy { w.summary.take(); }
                    w.original.replace(Some(text));
                    w.conflict.set(false);
                    // A paste requested before Save can finish after the
                    // editor was frozen. Keep those bytes dirty and stay open.
                    let (a,b) = buffer.bounds();
                    let changed = buffer.text(&a, &b, true) != draft;
                    buffer.set_modified(changed);
                    w.banner.set_visible(false);
                    w.start_monitor();
                    w.update_actions();
                    // Recheck writes by other editors while the monitor was changing.
                    w.reload();
                    if !changed { next(&w); }
                }
                Err(store::Error::Conflict) => w.changed_elsewhere(),
                Err(store::Error::Unsafe) => w.warn_draft("Cannot safely replace this file",
                    "Check the folder, file permissions and links. Keep this draft by saving a copy."),
                Err(reason) => {
                    w.update_actions();
                    w.banner_title.set_label("Could not save");
                    w.banner_detail.set_label(if reason == store::Error::TooLarge {
                        "Keep the note within 1 MiB and try again. Your draft is still here."
                    } else {
                        "Check the folder, permissions and free space. Your draft is still here."
                    });
                    w.banner_actions(true);
                    w.banner.set_visible(true);
                }
            }
        });
    }

    // All routes that can discard the current buffer pass through this guard.
    // A pending write owns the document until the result is known.
    pub(crate) fn before_change(self: &Rc<Self>, next: impl FnOnce(&Rc<Self>) + 'static) {
        if self.writing.get() || self.prompting.get() {
            return;
        }
        if !self.dirty() {
            next(self);
            return;
        }
        let Some(parent) = self.stack.root().and_downcast::<gtk::Window>() else {
            return;
        };
        let copy = self.conflict.get();
        let save = if copy { "Save a copy" } else { "Save" };
        let dialog = gtk::AlertDialog::builder()
            .message(format!("Save changes to {}?", self.filename.label()))
            .detail("Discarding removes the unsaved changes from Workbench.")
            .buttons(["Keep editing", "Discard", save])
            .default_button(0)
            .cancel_button(0)
            .modal(true)
            .build();
        self.prompting.set(true);
        let weak = Rc::downgrade(self);
        dialog.choose(Some(&parent), gio::Cancellable::NONE, move |result| {
            let Some(w) = weak.upgrade() else { return };
            w.prompting.set(false);
            match result {
                Ok(1) => {
                    if w.original.borrow().is_none() {
                        w.clear();
                    } else {
                        w.conflict.set(false);
                        w.set_editing(false);
                        w.banner.set_visible(false);
                        w.reload();
                    }
                    next(&w);
                }
                Ok(2) => w.save_then(copy, next),
                _ => {
                    w.update_actions();
                    w.view.grab_focus();
                }
            }
        });
    }

    pub(crate) fn open_generated(self: &Rc<Self>, path: Option<PathBuf>) {
        self.clear();
        if let Some(path) = path {
            self.open_path(path, true);
        }
    }

    pub(crate) fn close_request(
        self: &Rc<Self>,
        win: &gtk::ApplicationWindow,
    ) -> glib::Propagation {
        if !self.dirty() && !self.writing.get() {
            return glib::Propagation::Proceed;
        }
        let weak = win.downgrade();
        self.before_change(move |_| {
            if let Some(win) = weak.upgrade() {
                win.close();
            }
        });
        glib::Propagation::Stop
    }

    pub(crate) fn shortcut(
        self: &Rc<Self>,
        key: gtk::gdk::Key,
        mods: gtk::gdk::ModifierType,
    ) -> bool {
        use gtk::gdk::{Key, ModifierType as Mods};
        if !mods.contains(Mods::CONTROL_MASK) || mods.intersects(Mods::ALT_MASK | Mods::SUPER_MASK)
        {
            return false;
        }
        let shift = mods.contains(Mods::SHIFT_MASK);
        match key.to_lower() {
            Key::i if shift => self.issues.emit_clicked(),
            Key::e if !shift => self.edit_toggle(),
            Key::s if self.editing.get() => self.save_then(shift, |_| {}),
            Key::n if shift => self.switch_link(),
            Key::r if shift && self.update.is_visible() && self.update.is_sensitive() => {
                self.update.emit_clicked();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn wire_editor(self: &Rc<Self>) {
        self.edit
            .set_tooltip_text(Some("Edit or finish editing   ·   Ctrl E"));
        self.linked.set_tooltip_text(Some(
            "Switch between summary and personal note   ·   Ctrl Shift N",
        ));
        let weak = Rc::downgrade(self);
        self.edit.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.edit_toggle();
            }
        });
        let weak = Rc::downgrade(self);
        self.linked.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.switch_link();
            }
        });
        let weak = Rc::downgrade(self);
        self.update.connect_clicked(move |_| {
            let Some(w) = weak.upgrade() else { return };
            let summary = w.summary.borrow().clone();
            if let (Some(path), Some(parent)) =
                (summary, w.card.root().and_downcast::<gtk::Window>())
            {
                crate::redmine_window::actions::open(&parent, path);
            }
        });
        let weak = Rc::downgrade(self);
        self.save.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.save_then(w.conflict.get(), |_| {});
            }
        });
        let weak = Rc::downgrade(self);
        self.reload_button.connect_clicked(move |_| {
            if let Some(w) = weak.upgrade() {
                w.discard(true);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_bom_line_endings_and_missing_final_newline() {
        assert_eq!(
            encode(Some("\u{feff}a\r\nb"), "a\r\nb\nc".into()),
            "\u{feff}a\r\nb\r\nc"
        );
        assert_eq!(encode(Some("a\r\nb\nc"), "a\r\nb\nc".into()), "a\r\nb\nc");
        assert_eq!(encode(None, "[[Link]]".into()), "[[Link]]");
    }
}
