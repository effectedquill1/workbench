//! One live Markdown editor per observer. Keep the last disk bytes separate
//! from the GTK buffer so a monitor event cannot replace unsaved work.
mod editor;
mod paths;
mod store;

use gtk::{gio, glib, prelude::*};
use sourceview5::prelude::*;
use std::{
    cell::{Cell, RefCell},
    fs,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

/// Larger notes are refused rather than loaded into the editor.
const LIMIT: u64 = 1024 * 1024;
/// Editors save in bursts (write, rename, attribute change). Reload once they settle.
const SETTLE: Duration = Duration::from_millis(200);

// A FIFO or symlink swapped in between the check and open cannot stall the
// worker or redirect it. Let libc supply the platform-specific constants.
const OPEN_FLAGS: i32 = libc::O_NONBLOCK | libc::O_NOFOLLOW;

#[derive(Debug, PartialEq)]
enum NoteError {
    NotMarkdown,
    NotLocal,
    Missing,
    Link,
    NotFile,
    TooLarge(u64),
    NotUtf8,
    /// Valid UTF-8 can still hold NUL, which GTK refuses to show.
    Nul,
    Swapped,
    Unreadable(io::ErrorKind),
    /// The note loaded, but GIO could not watch it for changes.
    Unwatched,
}

impl NoteError {
    fn title(&self) -> &'static str {
        match self {
            Self::NotMarkdown => "Not a Markdown file",
            Self::NotLocal => "Not a local file",
            Self::Missing => "Note missing",
            Self::Link => "Link not followed",
            Self::NotFile => "Not a regular file",
            Self::TooLarge(_) => "Note too large",
            Self::NotUtf8 => "Not UTF-8 text",
            Self::Nul => "Not plain text",
            Self::Swapped => "File changed while opening",
            Self::Unreadable(_) => "Note unreadable",
            Self::Unwatched => "Not watching",
        }
    }

    /// `watching` says whether a monitor follows the file, so no message promises an
    /// automatic reload that will not happen.
    fn detail(&self, watching: bool) -> String {
        match self {
            Self::NotMarkdown => "Choose a file ending in .md or .markdown.".into(),
            Self::NotLocal => "Only files on this computer can be watched.".into(),
            Self::Missing if watching => {
                "It was moved or deleted. Workbench shows it again when it returns.".into()
            }
            Self::Missing => {
                "It was moved or deleted. Workbench is not watching for it to return.".into()
            }
            Self::Link => {
                "The note, or a folder above it, was replaced by a link. Choose the note again to follow it."
                    .into()
            }
            Self::NotFile => "The chosen path is now a folder or a special file.".into(),
            Self::TooLarge(size) => format!(
                "It is {} KiB. Notes up to {} KiB are shown.",
                size.div_ceil(1024),
                LIMIT / 1024
            ),
            Self::NotUtf8 => "The file contains bytes that are not valid UTF-8.".into(),
            Self::Nul => "The file contains NUL bytes, which text notes do not use.".into(),
            Self::Swapped => {
                "The file was replaced during the read. Retry to load the new version.".into()
            }
            Self::Unreadable(kind) => format!("The file could not be read ({kind})."),
            Self::Unwatched => {
                "Changes saved elsewhere will not appear here. Retry to start watching.".into()
            }
        }
    }
}

/// The state shown beside a loaded note: "Watching" only while a monitor follows it.
fn loaded_state(watching: bool) -> (&'static str, &'static str) {
    if watching {
        ("Watching", "working")
    } else {
        (NoteError::Unwatched.title(), "attention")
    }
}

fn from_io(error: io::Error) -> NoteError {
    match error.kind() {
        io::ErrorKind::NotFound => NoteError::Missing,
        kind => NoteError::Unreadable(kind),
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
}

/// Resolve the user's choice once. Links in the chosen path are followed here and never again.
/// A missing file is pinned through its folder so the pane can wait for it to appear.
fn pin(path: &Path) -> Result<PathBuf, NoteError> {
    if !is_markdown(path) {
        return Err(NoteError::NotMarkdown);
    }
    let real = match fs::canonicalize(path) {
        Ok(real) => real,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let name = path.file_name().ok_or(NoteError::Missing)?;
            let folder = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            fs::canonicalize(folder).map_err(from_io)?.join(name)
        }
        Err(e) => return Err(from_io(e)),
    };
    if is_markdown(&real) {
        Ok(real)
    } else {
        Err(NoteError::NotMarkdown)
    }
}

fn pin_generated(path: &Path) -> Result<PathBuf, NoteError> {
    let real = pin(path)?;
    if real != std::path::absolute(path).map_err(from_io)? {
        return Err(NoteError::Link);
    }
    Ok(real)
}

/// Read the pinned file without following links, in the file name or in any folder above
/// it. The handle that is read must be the same regular file that was checked, so a swap
/// between the check and the open fails.
#[cfg(test)]
fn load(path: &Path) -> Result<String, NoteError> {
    load_raw(path).map(|s| editor::display_text(&s).to_owned())
}

fn load_raw(path: &Path) -> Result<String, NoteError> {
    let checked = check(path)?;
    read_checked(path, &checked)
}

fn check(path: &Path) -> Result<fs::Metadata, NoteError> {
    let checked = fs::symlink_metadata(path).map_err(from_io)?;
    if checked.file_type().is_symlink() {
        return Err(NoteError::Link);
    }
    if !checked.is_file() {
        return Err(NoteError::NotFile);
    }
    // The pinned path is canonical. Any difference now means a folder became a link.
    if fs::canonicalize(path).map_err(from_io)? != path {
        return Err(NoteError::Link);
    }
    if checked.len() > LIMIT {
        return Err(NoteError::TooLarge(checked.len()));
    }
    Ok(checked)
}

/// Read the file that `check` accepted. Anything swapped in since (a link, a FIFO or
/// another file) is refused before a byte is read, and opening it does not wait.
fn read_checked(path: &Path, checked: &fs::Metadata) -> Result<String, NoteError> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_FLAGS)
        .open(path)
        .map_err(|e| match fs::symlink_metadata(path) {
            // O_NOFOLLOW refused a link that appeared after the check.
            Ok(now) if now.file_type().is_symlink() => NoteError::Link,
            _ => from_io(e),
        })?;
    let opened = file.metadata().map_err(from_io)?;
    if !opened.is_file() || opened.dev() != checked.dev() || opened.ino() != checked.ino() {
        return Err(NoteError::Swapped);
    }
    let mut bytes = Vec::with_capacity(checked.len() as usize);
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(from_io)?;
    if bytes.len() as u64 > LIMIT {
        return Err(NoteError::TooLarge(bytes.len() as u64));
    }
    let text = String::from_utf8(bytes).map_err(|_| NoteError::NotUtf8)?;
    // GTK validates text with g_utf8_validate, which rejects NUL; refuse it here instead.
    if text.contains('\0') {
        return Err(NoteError::Nul);
    }
    Ok(text)
}

fn label(text: &str, class: &str) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    l.add_css_class(class);
    l
}

fn row(class: &str, gap: i32) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, gap);
    b.add_css_class(class);
    b
}

fn button(text: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.add_css_class(class);
    b.set_valign(gtk::Align::Center);
    b.set_focus_on_click(false);
    b
}

fn load_style() {
    thread_local!(static LOADED: Cell<bool> = const { Cell::new(false) });
    if LOADED.replace(true) {
        return;
    }
    if let Some(display) = gtk::gdk::Display::default() {
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("note.css"));
        gtk::style_context_add_provider_for_display(
            &display,
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// A placeholder page: title, explanation and actions.
struct Placeholder {
    page: gtk::Box,
    title: gtk::Label,
    detail: gtk::Label,
    retry: gtk::Button,
    choose: gtk::Button,
}

fn placeholder(icon: &str, title: &str, detail: &str) -> Placeholder {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
    page.add_css_class("placeholder");
    page.set_valign(gtk::Align::Center);
    let image = gtk::Image::from_icon_name(icon);
    image.set_pixel_size(36);
    image.set_halign(gtk::Align::Start);
    let title = label(title, "placeholder-title");
    let detail = label(detail, "sub");
    detail.set_wrap(true);
    let actions = row("placeholder-actions", 8);
    let retry = button("Retry", "choose");
    let choose = button("Choose note", "choose");
    actions.append(&retry);
    actions.append(&choose);
    page.append(&image);
    page.append(&title);
    page.append(&detail);
    page.append(&actions);
    Placeholder {
        page,
        title,
        detail,
        retry,
        choose,
    }
}

pub(crate) struct Watch {
    pub card: gtk::Box,
    view: sourceview5::View,
    kind: gtk::Label,
    edit: gtk::Button,
    save: gtk::Button,
    linked: gtk::Button,
    update: gtk::Button,
    issues: gtk::Button,
    retry_button: gtk::Button,
    choose_button: gtk::Button,
    reload_button: gtk::Button,
    // None is the expected disk state of a new, unsaved issue note.
    original: RefCell<Option<String>>,
    summary: RefCell<Option<PathBuf>>,
    generated: Cell<bool>,
    editing: Cell<bool>,
    conflict: Cell<bool>,
    writing: Cell<bool>,
    prompting: Cell<bool>,
    path: RefCell<Option<PathBuf>>,
    /// Bumped by every read; a read result is used only if it is still the latest.
    generation: Cell<u64>,
    /// Bumped by every choice, separately, so a reload cannot cancel a pending choice.
    choice: Cell<u64>,
    monitor: RefCell<Option<gio::FileMonitor>>,
    settle: Cell<Option<glib::SourceId>>,
    has_text: Cell<bool>,
    stack: gtk::Stack,
    scroll: gtk::ScrolledWindow,
    filename: gtk::Label,
    state: gtk::Label,
    footer: gtk::Label,
    banner: gtk::Box,
    banner_title: gtk::Label,
    banner_detail: gtk::Label,
    problem: Placeholder,
}

impl Watch {
    fn next_generation(&self) -> u64 {
        let g = self.generation.get() + 1;
        self.generation.set(g);
        g
    }

    fn set_state(&self, text: &str, class: &str) {
        self.state.set_label(text);
        self.state.set_css_classes(&["watch-state", class]);
    }

    fn watching(&self) -> bool {
        self.monitor
            .borrow()
            .as_ref()
            .is_some_and(|monitor| !monitor.is_cancelled())
    }

    fn choose(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Markdown notes"));
        filter.add_suffix("md");
        filter.add_suffix("markdown");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder()
            .title("Choose a Markdown note")
            .accept_label("Open")
            .modal(true)
            .build();
        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&filter));
        let parent = self.stack.root().and_downcast::<gtk::Window>();
        let weak = Rc::downgrade(self);
        dialog.open(parent.as_ref(), gio::Cancellable::NONE, move |result| {
            let (Some(watch), Ok(file)) = (weak.upgrade(), result) else {
                return;
            };
            match file.path() {
                Some(path) => watch.select(path),
                None => watch.choice_failed(NoteError::NotLocal),
            }
        });
    }

    /// Pin a newly chosen path off the GTK thread, then watch it. A failed choice keeps
    /// the current note.
    fn select(self: &Rc<Self>, chosen: PathBuf) {
        self.open_path(chosen, false);
    }

    fn open_path(self: &Rc<Self>, chosen: PathBuf, generated: bool) {
        if self.writing.get() || self.prompting.get() {
            return;
        }
        let g = self.choice.get() + 1;
        self.choice.set(g);
        self.set_state("Opening", "idle");
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || {
            if generated || paths::protected(&chosen) {
                pin_generated(&chosen)
            } else {
                pin(&chosen)
            }
        });
        glib::MainContext::default().spawn_local(async move {
            let result = task.await;
            let Some(watch) = weak.upgrade() else { return };
            if watch.choice.get() != g {
                return;
            }
            match result {
                Ok(Ok(real)) => watch.before_change(move |w| {
                    w.watch(real, generated, None);
                }),
                Ok(Err(e)) => watch.choice_failed(e),
                Err(_) => watch.choice_failed(NoteError::Unreadable(io::ErrorKind::Other)),
            }
        });
    }

    fn choice_failed(self: &Rc<Self>, error: NoteError) {
        if self.has_text.get() {
            self.update_actions();
            let parent = self.stack.root().and_downcast::<gtk::Window>();
            gtk::AlertDialog::builder()
                .message(error.title())
                .detail(error.detail(false))
                .build()
                .show(parent.as_ref());
        } else {
            self.show_problem(error);
        }
    }

    fn watch(self: &Rc<Self>, path: PathBuf, generated: bool, linked: Option<PathBuf>) {
        self.clear();
        self.set_filename(&path);
        let protected = generated || paths::protected(&path);
        self.generated.set(protected);
        if protected && paths::personal(&path).is_some() {
            self.summary.replace(Some(path.clone()));
        } else {
            self.summary.replace(linked);
        }
        self.path.replace(Some(path));
        self.set_state("Opening", "idle");
        self.start_monitor();
        self.reload();
    }

    /// Follow saves to the pinned file. If GIO refuses, no monitor is kept, and the pane
    /// says "Not watching" with Retry instead of claiming to follow changes.
    fn start_monitor(self: &Rc<Self>) {
        if let Some(old) = self.monitor.take() {
            old.cancel();
        }
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        let Ok(monitor) = gio::File::for_path(&path)
            .monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
        else {
            return;
        };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, _, _, _| {
            if let Some(watch) = weak.upgrade() {
                watch.schedule();
            }
        });
        *self.monitor.borrow_mut() = Some(monitor);
    }

    /// Retry the watch as well as the read, so a watch that failed to start can recover.
    fn retry(self: &Rc<Self>) {
        if !self.watching() {
            self.start_monitor();
        }
        self.reload();
    }

    /// Coalesce a burst of change events into one read.
    fn schedule(self: &Rc<Self>) {
        if let Some(pending) = self.settle.take() {
            pending.remove();
        }
        let weak = Rc::downgrade(self);
        self.settle
            .set(Some(glib::timeout_add_local_once(SETTLE, move || {
                if let Some(watch) = weak.upgrade() {
                    // This source has fired; drop the handle without removing it.
                    watch.settle.take();
                    watch.reload();
                }
            })));
    }

    fn reload(self: &Rc<Self>) {
        if self.writing.get() {
            return;
        }
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        let g = self.next_generation();
        let weak = Rc::downgrade(self);
        let task = gio::spawn_blocking(move || load_raw(&path));
        glib::MainContext::default().spawn_local(async move {
            let result = task.await;
            let Some(watch) = weak.upgrade() else { return };
            if watch.generation.get() != g {
                return;
            }
            match result {
                Ok(Ok(text)) => watch.read_result(text),
                Ok(Err(NoteError::Missing)) if watch.new_issue_note() => {}
                Ok(Err(e)) => watch.show_problem(e),
                Err(_) => watch.show_problem(NoteError::Unreadable(io::ErrorKind::Other)),
            }
        });
    }

    fn show_banner(&self, error: &NoteError, watching: bool) {
        self.banner_actions(false);
        self.banner_title.set_label(error.title());
        self.banner_detail.set_label(&error.detail(watching));
        self.banner.set_visible(true);
    }

    fn show_problem(self: &Rc<Self>, error: NoteError) {
        if self.dirty() {
            self.warn_draft(
                error.title(),
                "Your changes are still here. Restore the original file or save a separate copy.",
            );
            return;
        }
        self.set_editing(false);
        self.edit.set_visible(false);
        let watching = self.watching();
        self.set_state(error.title(), "attention");
        if self.has_text.get() {
            self.show_banner(&error, watching);
            self.stack.set_visible_child_name("note");
            self.footer.set_label(if watching {
                "Read only    ·    Showing the last copy that loaded"
            } else {
                "Read only    ·    Showing the last copy, not watching"
            });
        } else {
            let pinned = self.path.borrow().is_some();
            self.problem.title.set_label(error.title());
            self.problem.detail.set_label(&error.detail(watching));
            self.problem.retry.set_visible(pinned);
            self.stack.set_visible_child_name("problem");
            self.footer.set_label(if pinned && !watching {
                "Read only    ·    Nothing loaded, not watching"
            } else {
                "Read only    ·    Nothing loaded"
            });
        }
    }

    fn stop(&self) {
        if let Some(monitor) = self.monitor.take() {
            monitor.cancel();
        }
        if let Some(pending) = self.settle.take() {
            pending.remove();
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop();
    }
}

fn markdown_buffer() -> sourceview5::Buffer {
    let buffer = sourceview5::Buffer::new(None);
    buffer.set_language(
        sourceview5::LanguageManager::default()
            .language("markdown")
            .as_ref(),
    );
    buffer.set_highlight_syntax(true);
    buffer.set_style_scheme(
        sourceview5::StyleSchemeManager::default()
            .scheme("Adwaita-dark")
            .as_ref(),
    );
    // GtkSourceView treats Obsidian links as incomplete Markdown links.
    // Highlight complete same-line wikilinks without changing the text.
    let link = gtk::TextTag::builder().foreground("#cdb6f8").build();
    buffer.tag_table().add(&link);
    buffer.connect_highlight_updated(move |buf, start, end| {
        let mut cursor = *start;
        cursor.set_line_offset(0);
        let mut limit = *end;
        if !limit.ends_line() {
            limit.forward_to_line_end();
        }
        buf.remove_tag(&link, &cursor, &limit);
        link.set_priority(buf.tag_table().size() - 1);
        let flags = gtk::TextSearchFlags::TEXT_ONLY;
        while let Some((open, after)) = cursor.forward_search("[[", flags, Some(&limit)) {
            let mut line_end = after;
            if !line_end.ends_line() {
                line_end.forward_to_line_end();
            }
            if let Some((_, close)) = after.forward_search("]]", flags, Some(&line_end)) {
                buf.apply_tag(&link, &open, &close);
                cursor = close;
            } else {
                cursor = line_end;
            }
        }
    });
    buffer
}

pub fn pane(initial: Option<PathBuf>) -> Rc<Watch> {
    load_style();
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("card");
    card.add_css_class("notes");
    card.add_css_class("note-watch");
    card.set_overflow(gtk::Overflow::Hidden);
    card.set_size_request(285, -1);

    let head = row("bar", 10);
    head.add_css_class("notehead");
    head.append(&gtk::Image::from_icon_name("document-edit-symbolic"));
    head.append(&label("Obsidian", "group"));
    let filename = label("", "filename");
    filename.set_hexpand(true);
    filename.set_xalign(1.0);
    filename.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    head.append(&filename);
    let choose = button("Choose note", "choose");
    choose.set_tooltip_text(Some("Open one local Markdown file"));
    head.append(&choose);
    card.append(&head);

    let meta = row("tabs", 8);
    let kind = label("Markdown", "selected-note");
    kind.set_hexpand(true);
    kind.set_ellipsize(gtk::pango::EllipsizeMode::End);
    meta.append(&kind);
    let update = button("Update issue", "notes-toggle");
    update.set_tooltip_text(Some("Review a change in Redmine   ·   Ctrl Shift R"));
    update.set_visible(false);
    meta.append(&update);
    let issues = button("Issues", "notes-toggle");
    issues.set_tooltip_text(Some("Browse saved issues  ·  Ctrl Shift I"));
    meta.append(&issues);
    let state = label("No note", "watch-state");
    state.set_ellipsize(gtk::pango::EllipsizeMode::End);
    state.add_css_class("idle");
    meta.append(&state);
    card.append(&meta);

    let buffer = markdown_buffer();
    let view = sourceview5::View::with_buffer(&buffer);
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(22);
    view.set_right_margin(22);
    view.set_top_margin(18);
    view.set_bottom_margin(15);
    view.set_pixels_below_lines(5);
    let scroll = gtk::ScrolledWindow::builder()
        .vexpand(true)
        .child(&view)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();

    let banner = gtk::Box::new(gtk::Orientation::Vertical, 4);
    banner.add_css_class("banner");
    banner.set_visible(false);
    let banner_title = label("", "banner-title");
    let banner_detail = label("", "sub");
    banner_detail.set_wrap(true);
    let banner_actions = row("placeholder-actions", 8);
    let banner_retry = button("Retry", "choose");
    let banner_choose = button("Choose note", "choose");
    let reload_button = button("Reload from disk", "choose");
    banner_actions.append(&reload_button);
    banner_actions.append(&banner_retry);
    banner_actions.append(&banner_choose);
    banner.append(&banner_title);
    banner.append(&banner_detail);
    banner.append(&banner_actions);
    let note = gtk::Box::new(gtk::Orientation::Vertical, 0);
    note.append(&banner);
    note.append(&scroll);

    let empty = placeholder(
        "document-open-symbolic",
        "No note selected",
        "Choose a Markdown file to edit or open a saved issue to start a personal note.",
    );
    empty.retry.set_visible(false);
    let problem = placeholder("dialog-warning-symbolic", "", "");
    let stack = gtk::Stack::new();
    stack.set_vexpand(true);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(150);
    stack.add_named(&empty.page, Some("empty"));
    stack.add_named(&problem.page, Some("problem"));
    stack.add_named(&note, Some("note"));
    stack.set_visible_child_name("empty");
    card.append(&stack);

    let foot = row("bar-bottom", 8);
    let footer = label("Read only    ·    No note selected", "sub");
    footer.set_hexpand(true);
    footer.set_ellipsize(gtk::pango::EllipsizeMode::End);
    foot.append(&footer);
    let linked = button("My note", "choose");
    let edit = button("Edit", "choose");
    let save = button("Save", "save-note");
    for b in [&linked, &edit, &save] {
        b.set_visible(false);
        foot.append(b);
    }
    card.append(&foot);

    let watch = Rc::new(Watch {
        card,
        view,
        kind,
        linked,
        update,
        issues,
        edit,
        save,
        retry_button: banner_retry.clone(),
        choose_button: banner_choose.clone(),
        reload_button,
        summary: RefCell::default(),
        original: RefCell::default(),
        generated: Cell::new(false),
        editing: Cell::new(false),
        writing: Cell::new(false),
        prompting: Cell::new(false),
        conflict: Cell::new(false),
        path: RefCell::new(None),
        generation: Cell::new(0),
        choice: Cell::new(0),
        monitor: RefCell::new(None),
        settle: Cell::new(None),
        has_text: Cell::new(false),
        stack,
        scroll,
        filename,
        state,
        footer,
        banner,
        banner_title,
        banner_detail,
        problem,
    });

    for b in [
        &choose,
        &empty.choose,
        &watch.problem.choose,
        &banner_choose,
    ] {
        let weak = Rc::downgrade(&watch);
        b.connect_clicked(move |_| {
            if let Some(watch) = weak.upgrade() {
                watch.choose();
            }
        });
    }
    for b in [&watch.problem.retry, &banner_retry] {
        let weak = Rc::downgrade(&watch);
        b.connect_clicked(move |_| {
            if let Some(watch) = weak.upgrade() {
                watch.retry();
            }
        });
    }
    let weak = Rc::downgrade(&watch);
    watch.issues.connect_clicked(move |button| {
        let weak = weak.clone();
        if let Some(parent) = button.root().and_downcast::<gtk::Window>() {
            crate::redmine_window::browse(&parent, move |path| {
                if let Some(watch) = weak.upgrade() {
                    watch.open_path(path, true);
                }
            });
        }
    });
    watch.wire_editor();
    if let Some(path) = initial {
        watch.select(path);
    }
    watch
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        process::Command,
        sync::mpsc,
    };

    struct Temp(PathBuf);

    impl Temp {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("workbench-note-{}-{tag}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            // Pinned paths are canonical, even where the temporary folder is behind a link.
            Self(fs::canonicalize(&dir).unwrap())
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_text_and_strips_a_byte_order_mark() {
        let t = Temp::new("read");
        let plain = t.file("plain.md", "# Başlık\n\nğ ş ı İ\n".as_bytes());
        assert_eq!(load(&plain).unwrap(), "# Başlık\n\nğ ş ı İ\n");
        let marked = t.file("marked.md", "\u{feff}# Title\n".as_bytes());
        assert_eq!(load(&marked).unwrap(), "# Title\n");
    }

    #[test]
    fn reports_missing_and_follows_atomic_replacement() {
        let t = Temp::new("replace");
        let note = t.0.join("note.md");
        assert_eq!(load(&note), Err(NoteError::Missing));
        fs::write(&note, "first").unwrap();
        assert_eq!(load(&note).unwrap(), "first");
        let staged = t.file(".note.md.tmp", b"second");
        fs::rename(&staged, &note).unwrap();
        assert_eq!(load(&note).unwrap(), "second");
        fs::remove_file(&note).unwrap();
        assert_eq!(load(&note), Err(NoteError::Missing));
    }

    #[test]
    fn refuses_large_and_non_utf8_files() {
        let t = Temp::new("limits");
        let large = t.file("large.md", &vec![b'a'; LIMIT as usize + 1]);
        assert_eq!(load(&large), Err(NoteError::TooLarge(LIMIT + 1)));
        let exact = t.file("exact.md", &vec![b'a'; LIMIT as usize]);
        assert_eq!(load(&exact).unwrap().len(), LIMIT as usize);
        let binary = t.file("binary.md", &[b'#', b' ', 0xff, 0xfe, b'\n']);
        assert_eq!(load(&binary), Err(NoteError::NotUtf8));
    }

    #[test]
    fn refuses_valid_utf8_with_nul_before_gtk() {
        let t = Temp::new("nul");
        let bytes = "# Başlık\0hidden\n".as_bytes();
        assert!(std::str::from_utf8(bytes).is_ok());
        let note = t.file("nul.md", bytes);
        assert_eq!(load(&note), Err(NoteError::Nul));
        let trailing = t.file("trailing.md", b"\xef\xbb\xbf# Title\n\0");
        assert_eq!(load(&trailing), Err(NoteError::Nul));
    }

    #[test]
    fn refuses_a_fifo_swapped_in_after_the_check_without_waiting() {
        let t = Temp::new("fifo");
        let note = t.file("note.md", b"checked");
        let checked = check(&note).unwrap();
        fs::remove_file(&note).unwrap();
        if !Command::new("mkfifo")
            .arg(&note)
            .status()
            .is_ok_and(|status| status.success())
        {
            return;
        }
        // Nothing ever writes to the FIFO, so a blocking open would never return.
        let (send, receive) = mpsc::channel();
        let path = note.clone();
        std::thread::spawn(move || send.send(read_checked(&path, &checked)));
        assert_eq!(
            receive.recv_timeout(Duration::from_secs(5)),
            Ok(Err(NoteError::Swapped))
        );
        assert_eq!(load(&note), Err(NoteError::NotFile));
    }

    #[test]
    fn refuses_a_link_or_file_swapped_in_after_the_check() {
        let t = Temp::new("late-swap");
        let note = t.file("note.md", b"checked");
        let other = t.file("other.md", b"elsewhere");
        let checked = check(&note).unwrap();
        fs::remove_file(&note).unwrap();
        symlink(&other, &note).unwrap();
        assert_eq!(read_checked(&note, &checked), Err(NoteError::Link));
        fs::remove_file(&note).unwrap();
        fs::rename(&other, &note).unwrap();
        assert_eq!(read_checked(&note, &checked), Err(NoteError::Swapped));
    }

    #[test]
    fn says_watching_only_while_a_monitor_follows_the_note() {
        assert_eq!(loaded_state(true), ("Watching", "working"));
        let (state, class) = loaded_state(false);
        assert_eq!(class, "attention");
        assert!(!state.eq_ignore_ascii_case("watching"));
        assert!(NoteError::Unwatched.detail(false).contains("Retry"));
        // Without a monitor, a missing note is not promised to come back by itself.
        assert!(NoteError::Missing.detail(true).contains("shows it again"));
        assert!(!NoteError::Missing.detail(false).contains("shows it again"));
    }

    #[test]
    fn never_follows_a_swapped_link_or_reads_a_folder() {
        let t = Temp::new("links");
        let other = t.file("other.md", b"elsewhere");
        let note = t.0.join("note.md");
        symlink(&other, &note).unwrap();
        assert_eq!(load(&note), Err(NoteError::Link));
        let folder = t.0.join("folder.md");
        fs::create_dir(&folder).unwrap();
        assert_eq!(load(&folder), Err(NoteError::NotFile));
    }

    #[test]
    fn never_follows_a_folder_swapped_for_a_link() {
        let t = Temp::new("folder-swap");
        fs::create_dir(t.0.join("real")).unwrap();
        fs::write(t.0.join("real/n.md"), "pinned").unwrap();
        let pinned = pin(&t.0.join("real/n.md")).unwrap();
        assert_eq!(load(&pinned).unwrap(), "pinned");
        fs::rename(t.0.join("real"), t.0.join("moved")).unwrap();
        symlink(t.0.join("moved"), t.0.join("real")).unwrap();
        assert_eq!(load(&pinned), Err(NoteError::Link));
    }

    #[test]
    fn reports_unreadable_files() {
        let t = Temp::new("denied");
        let note = t.file("locked.md", b"secret");
        fs::set_permissions(&note, fs::Permissions::from_mode(0o000)).unwrap();
        // Privileged accounts can read anyway; the check only applies to normal users.
        if fs::File::open(&note).is_err() {
            assert!(matches!(load(&note), Err(NoteError::Unreadable(_))));
        }
        fs::set_permissions(&note, fs::Permissions::from_mode(0o600)).unwrap();
    }

    #[test]
    fn imported_paths_must_not_follow_a_link_on_first_open() {
        let t = Temp::new("generated");
        let real = t.file("real.md", b"private");
        let link = t.0.join("1842.md");
        symlink(&real, &link).unwrap();
        assert_eq!(pin_generated(&link), Err(NoteError::Link));
        assert_eq!(pin_generated(&real), Ok(real));
        let folder = t.0.join("Generated");
        symlink(&t.0, &folder).unwrap();
        assert_eq!(pin_generated(&folder.join("real.md")), Err(NoteError::Link));
    }

    #[test]
    fn pins_the_choice_once() {
        let t = Temp::new("pin");
        let real = t.file("real.md", b"text");
        let link = t.0.join("link.md");
        symlink(&real, &link).unwrap();
        let canonical = fs::canonicalize(&real).unwrap();
        assert_eq!(pin(&link).unwrap(), canonical);
        let waiting = pin(&t.0.join("later.md")).unwrap();
        assert_eq!(waiting, canonical.with_file_name("later.md"));
        let text = t.file("secret.txt", b"not a note");
        let disguised = t.0.join("disguised.md");
        symlink(&text, &disguised).unwrap();
        assert_eq!(pin(&disguised), Err(NoteError::NotMarkdown));
        assert_eq!(pin(&text), Err(NoteError::NotMarkdown));
    }

    #[test]
    fn accepts_markdown_extensions_only() {
        assert!(is_markdown(Path::new("a/Plan.MD")));
        assert!(is_markdown(Path::new("notes.markdown")));
        assert!(!is_markdown(Path::new("notes.md.txt")));
        assert!(!is_markdown(Path::new("README")));
        assert!(!is_markdown(Path::new(".md")));
    }

    #[test]
    fn every_error_has_a_message() {
        for error in [
            NoteError::NotMarkdown,
            NoteError::NotLocal,
            NoteError::Missing,
            NoteError::Link,
            NoteError::NotFile,
            NoteError::TooLarge(3 * 1024 * 1024),
            NoteError::NotUtf8,
            NoteError::Nul,
            NoteError::Swapped,
            NoteError::Unreadable(io::ErrorKind::PermissionDenied),
            NoteError::Unwatched,
        ] {
            assert!(!error.title().is_empty());
            for watching in [true, false] {
                let detail = error.detail(watching);
                assert!(detail.ends_with('.') || detail.ends_with(')'));
            }
        }
        assert!(
            NoteError::TooLarge(3 * 1024 * 1024)
                .detail(true)
                .contains("3072 KiB")
        );
    }

    #[test]
    fn saves_only_the_version_opened_and_preserves_permissions() {
        let t = Temp::new("compare");
        let file = t.file("Plan.md", b"base");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        store::save(&file, Some("base"), "\u{feff}# Günlük\r\n").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "\u{feff}# Günlük\r\n");
        assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o640);
        assert_eq!(
            store::save(&file, Some("base"), "stale"),
            Err(store::Error::Conflict)
        );
        assert!(store::save(&file, None, "stale").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "\u{feff}# Günlük\r\n");
        assert_eq!(fs::read_dir(&t.0).unwrap().count(), 1);
        fs::remove_file(&file).unwrap();
        assert!(store::save(&file, Some("base"), "stale").is_err());
        assert!(!file.exists());
    }

    #[test]
    fn save_refuses_links_unwritable_and_generated_files() {
        let t = Temp::new("refuse-write");
        let original = t.file("Source.md", b"base");
        let alias = t.0.join("Alias.md");
        symlink(&original, &alias).unwrap();
        assert!(store::save(&alias, Some("base"), "lost").is_err());
        let folder = t.0.join("Folder");
        symlink(&t.0, &folder).unwrap();
        assert!(store::save(&folder.join("Source.md"), Some("base"), "lost").is_err());
        fs::hard_link(&original, t.0.join("Shared.md")).unwrap();
        assert!(store::save(&original, Some("base"), "lost").is_err());
        assert_eq!(load(&original).unwrap(), "base");
        fs::create_dir_all(t.0.join("Generated/Redmine/7")).unwrap();
        let generated = t.file("Generated/Redmine/7/42.md", b"summary");
        assert!(store::save(&generated, Some("summary"), "lost").is_err());
        assert_eq!(load(&generated).unwrap(), "summary");
        let locked = t.file("Locked.md", b"base");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o400)).unwrap();
        if fs::OpenOptions::new().write(true).open(&locked).is_err() {
            assert!(store::save(&locked, Some("base"), "lost").is_err());
            assert_eq!(load(&locked).unwrap(), "base");
        }
    }

    #[test]
    fn issue_draft_creation_and_recovery_never_overwrite_a_file() {
        let t = Temp::new("create");
        let summary = t.0.join("Generated/Redmine/2/42.md");
        let draft = paths::personal(&summary).unwrap();
        let template = paths::template(&summary).unwrap();
        assert!(!draft.exists());
        store::save(&draft, None, &template).unwrap();
        assert_eq!(load(&draft).unwrap(), template);
        assert_eq!(draft.metadata().unwrap().mode() & 0o777, 0o600);
        assert!(store::save(&draft, None, "lost").is_err());
        assert_eq!(load(&draft).unwrap(), template);
        assert!(store::save(&t.0.join("Missing/42.md"), None, "new").is_err());
        assert!(!t.0.join("Missing").exists());
        assert!(store::save(&t.0.join("bad.md"), None, "a\0b").is_err());
        let large = "x".repeat(LIMIT as usize + 1);
        assert_eq!(
            store::save(&t.0.join("big.md"), None, &large),
            Err(store::Error::TooLarge)
        );
    }

    #[test]
    fn private_issue_drafts_cannot_escape_through_a_linked_folder() {
        let t = Temp::new("save-folder-link");
        let elsewhere = t.0.join("Elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        symlink(&elsewhere, t.0.join("Notes")).unwrap();
        assert!(store::save(&t.0.join("Notes/Redmine/42.md"), None, "wrong").is_err());
        assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    }
    #[test]
    fn first_save_can_be_a_copy_and_never_overwrites_existing_copies() {
        let t = Temp::new("copy-paths");
        let draft = t.0.join("Notes/Redmine/42.md");
        let first = paths::copy_path(&draft, 1).unwrap();
        store::save(&first, None, "one").unwrap();
        assert!(store::save(&first, None, "two").is_err());
        let second = paths::copy_path(&draft, 2).unwrap();
        store::save(&second, None, "two").unwrap();
        assert!(!draft.exists());
        assert_eq!(load(&first).unwrap(), "one");
        assert_eq!(load(&second).unwrap(), "two");
    }
}
