//! The agent map joins the last local import to Herdr only through explicit links.
mod link_dialog;
mod stage;
mod views;

use super::{Observer, action};
use crate::{
    Button, Label, Orientation, Pane,
    activity::Activity,
    flexible, glib,
    herdr::{PaneInfo, Selection},
    icon, label, row,
    tools::TOOLS,
};
use gtk::{gio, prelude::*};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};
use workbench_preview::sync::{
    self, GraphCatalog, GraphIssue,
    links::{self, Links, Target},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Ring,
    Tree(u64),
    List,
}

struct Lane<'a> {
    pane: &'a PaneInfo,
    state: Activity,
    issue: Option<&'a GraphIssue>,
}
impl Lane<'_> {
    fn agent(&self) -> &str {
        TOOLS
            .iter()
            .find(|t| t.agent_kind() == Some(&self.pane.agent))
            .map_or(&self.pane.agent, |t| t.label())
    }
}

fn issue_for(catalog: &GraphCatalog, target: Target) -> Option<&GraphIssue> {
    let i = catalog
        .issues
        .binary_search_by_key(&target.issue, |i| i.id)
        .ok()?;
    catalog
        .issues
        .get(i)
        .filter(|i| i.project == target.project)
}

fn restore_focus(parent: &gtk::Widget, name: &str) -> bool {
    let mut child = parent.first_child();
    while let Some(widget) = child {
        if widget.widget_name() == name && widget.grab_focus() || restore_focus(&widget, name) {
            return true;
        }
        child = widget.next_sibling();
    }
    false
}

fn priority(state: Activity) -> usize {
    match state {
        Activity::Blocked => 0,
        Activity::Working => 1,
        Activity::Idle => 2,
        Activity::Done => 3,
        Activity::Unknown => 4,
        Activity::Disconnected => 5,
    }
}

pub(super) struct Map {
    view: Weak<Observer>,
    parent: glib::WeakRef<gtk::ApplicationWindow>,
    modes: [Button; 3],
    catalog: RefCell<Option<Rc<GraphCatalog>>>,
    links: RefCell<Links>,
    available: Cell<bool>,
    loading: Cell<bool>,
    revision: Cell<u64>,
    first_result: glib::WeakRef<Button>,
    page: Cell<Page>,
    offset: Cell<usize>,
    title: Label,
    headline: Label,
    status: Label,
    breadcrumb: Label,
    content: Pane,
    activity: Pane,
    search: gtk::SearchEntry,
    ring: Button,
    list: Button,
    link: Button,
    refresh: Button,
    prev: Button,
    next: Button,
    counter: Label,
    guide: Label,
}

impl Map {
    pub fn mount(view: &Rc<Observer>, win: &gtk::ApplicationWindow, modes: &Pane) -> Rc<Self> {
        let switches = ["Desk", "Focus", "Agent map"].map(|name| {
            let b = Button::with_label(name);
            b.add_css_class("view");
            modes.append(&b);
            b
        });
        switches[0].add_css_class("active");
        let root = Pane::new(Orientation::Vertical, 14);
        root.add_css_class("map");
        let intro = row("map-intro", 10);
        let headings = Pane::new(Orientation::Vertical, 4);
        let breadcrumb = flexible(label("Herdr", "crumb"));
        let headline = flexible(label("Agent map", "headline"));
        headings.append(&breadcrumb);
        headings.append(&headline);
        intro.append(&headings);
        let refresh = action("Refresh");
        refresh.set_tooltip_text(Some("Reload the last local import and saved links"));
        intro.append(&refresh);
        let link = action("Link pane");
        link.add_css_class("launch-start");
        intro.append(&link);
        root.append(&intro);

        let body = row("map-body", 14);
        body.set_vexpand(true);
        root.append(&body);
        let board = Pane::new(Orientation::Vertical, 0);
        board.set_css_classes(&["card", "map-board"]);
        board.set_hexpand(true);
        let bar = row("bar", 10);
        bar.append(&icon("folder"));
        let title = flexible(label("Projects", "group"));
        bar.append(&title);
        let search = gtk::SearchEntry::builder()
            .placeholder_text("Find project or issue")
            .build();
        search.set_visible(false);
        search.add_css_class("session-name");
        bar.append(&search);
        let ring = action("Ring");
        let list = action("List");
        bar.append(&ring);
        bar.append(&list);
        board.append(&bar);
        let content = Pane::new(Orientation::Vertical, 0);
        content.set_vexpand(true);
        board.append(&content);
        let bottom = row("map-pager", 8);
        let guide = flexible(label("", "hint"));
        bottom.append(&guide);
        let counter = label("", "id");
        let prev = action("‹");
        prev.set_tooltip_text(Some("Previous page"));
        let next = action("›");
        next.set_tooltip_text(Some("Next page"));
        bottom.append(&prev);
        bottom.append(&counter);
        bottom.append(&next);
        board.append(&bottom);
        body.append(&board);

        let rail = Pane::new(Orientation::Vertical, 0);
        rail.set_hexpand(false);
        rail.set_css_classes(&["card", "map-activity"]);
        let head = row("bar", 10);
        head.append(&icon("preferences-system-notifications"));
        head.append(&flexible(label("Agent activity", "group")));
        head.append(&label("Ctrl Shift A", "hint"));
        rail.append(&head);
        let activity = Pane::new(Orientation::Vertical, 3);
        activity.add_css_class("map-rows");
        rail.append(
            &gtk::ScrolledWindow::builder()
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&activity)
                .build(),
        );
        body.append(&rail);
        let status = flexible(label("", "hint"));
        root.append(&status);
        view.pages.add_named(&root, Some("map"));

        let map = Rc::new(Self {
            view: Rc::downgrade(view),
            parent: win.downgrade(),
            modes: switches,
            catalog: RefCell::default(),
            links: RefCell::default(),
            available: Cell::new(false),
            loading: Cell::new(false),
            revision: Cell::new(0),
            first_result: glib::WeakRef::new(),
            page: Cell::new(Page::Ring),
            offset: Cell::new(0),
            title,
            headline,
            status,
            breadcrumb,
            content,
            activity,
            search,
            ring,
            list,
            link,
            refresh,
            prev,
            next,
            counter,
            guide,
        });
        map.wire(win);
        map
    }

    fn wire(self: &Rc<Self>, win: &gtk::ApplicationWindow) {
        let connect = |button: &Button, callback: fn(&Rc<Self>)| {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(map) = weak.upgrade() {
                    callback(&map);
                }
            });
        };
        connect(&self.modes[0], |m| m.desk());
        connect(&self.modes[1], |m| m.mode(1));
        connect(&self.modes[2], |m| m.open());
        connect(&self.ring, |m| m.navigate(Page::Ring));
        connect(&self.list, |m| m.navigate(Page::List));
        connect(&self.link, |m| m.edit_link());
        connect(&self.refresh, |m| m.reload());
        connect(&self.prev, |m| {
            m.invalidate();
            m.offset.set(m.offset.get().saturating_sub(1));
            m.render(true)
        });
        connect(&self.next, |m| {
            m.invalidate();
            m.offset.set(m.offset.get() + 1);
            m.render(true)
        });
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(map) = weak.upgrade()
                && map.page.get() == Page::List
            {
                map.invalidate();
                map.offset.set(0);
                map.render(false);
            }
        });
        let weak = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            if let Some(map) = weak.upgrade() {
                // Enter may precede the debounced search-changed signal.
                map.invalidate();
                map.offset.set(0);
                map.render(false);
                if let Some(button) = map.first_result.upgrade()
                    && button.is_sensitive()
                {
                    button.emit_clicked();
                }
            }
        });
        let weak = Rc::downgrade(self);
        let toggle = gio::SimpleAction::new("project-map", None);
        toggle.connect_activate(move |_, _| {
            if let Some(map) = weak.upgrade() {
                if map.visible() {
                    map.desk()
                } else {
                    map.open()
                }
            }
        });
        win.add_action(&toggle);
        if let Some(app) = win.application() {
            app.set_accels_for_action("win.project-map", &["<Control>m"]);
        }
        let jump = gio::SimpleAction::new("agent-activity", None);
        let weak = Rc::downgrade(self);
        jump.connect_activate(move |_, _| {
            if let Some(map) = weak.upgrade()
                && map.visible()
            {
                map.activity.child_focus(gtk::DirectionType::TabForward);
            }
        });
        win.add_action(&jump);
        if let Some(app) = win.application() {
            app.set_accels_for_action("win.agent-activity", &["<Control><Shift>a"]);
        }
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape
                && let Some(map) = weak.upgrade()
                && map.visible()
            {
                if map.page.get() != Page::Ring {
                    map.navigate(Page::Ring)
                } else {
                    map.desk()
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        win.add_controller(keys);
    }

    fn visible(&self) -> bool {
        self.view
            .upgrade()
            .is_some_and(|v| v.pages.visible_child_name().as_deref() == Some("map"))
    }
    fn invalidate(&self) -> u64 {
        let next = self.revision.get().wrapping_add(1);
        self.revision.set(next);
        next
    }

    fn mode(&self, index: usize) {
        self.invalidate();
        if let Some(view) = self.view.upgrade() {
            view.control().release("View changed   ·   Input off");
            for (i, b) in self.modes.iter().enumerate() {
                if i == index {
                    b.add_css_class("active")
                } else {
                    b.remove_css_class("active")
                }
            }
            if index != 2 {
                view.rail.set_visible(index == 0);
            }
            view.pages
                .set_visible_child_name(if index == 2 { "map" } else { "desk" });
        }
    }
    pub fn desk(&self) {
        self.mode(0);
    }
    pub fn find(self: &Rc<Self>) -> bool {
        if !self.visible() {
            return false;
        }
        self.navigate(Page::List);
        true
    }
    fn open(self: &Rc<Self>) {
        self.mode(2);
        self.reload();
    }
    fn navigate(self: &Rc<Self>, page: Page) {
        self.invalidate();
        self.page.set(page);
        self.offset.set(0);
        self.render(true);
        if page == Page::List {
            self.search.grab_focus();
            self.search.select_region(0, -1);
        }
    }

    pub fn inventory_changed(self: &Rc<Self>) {
        if self.visible() {
            self.render(false);
        }
    }

    fn reload(self: &Rc<Self>) {
        if self.loading.replace(true) {
            return;
        }
        self.invalidate();
        self.available.set(false);
        self.refresh.set_sensitive(false);
        self.status.set_label("Loading the last saved import…");
        self.catalog.take();
        self.links.take();
        self.render(false);
        let weak = Rc::downgrade(self);
        let work = gio::spawn_blocking(|| {
            sync::graph_catalog().map(|c| {
                let saved = links::load(&c.scope);
                (c, saved)
            })
        });
        glib::MainContext::default().spawn_local(async move {
            let result = work
                .await
                .unwrap_or(Err("Could not read the saved import."));
            let Some(map) = weak.upgrade() else { return };
            map.loading.set(false);
            map.refresh.set_sensitive(true);
            let message = match result {
                Ok((catalog, links)) => {
                    let checked = catalog.checked.clone();
                    if matches!(map.page.get(), Page::Tree(p) if !catalog.projects.contains_key(&p))
                    {
                        map.page.set(Page::Ring);
                        map.offset.set(0);
                    }
                    map.catalog.replace(Some(Rc::new(catalog)));
                    match links {
                        Ok(links) => {
                            map.links.replace(links);
                            map.available.set(true);
                            format!("Last import   ·   {checked}      /      Refresh after syncing")
                        }
                        Err(error) => error.to_string(),
                    }
                }
                Err(error) => {
                    if matches!(map.page.get(), Page::Tree(_)) {
                        map.page.set(Page::Ring);
                    }
                    error.to_string()
                }
            };
            map.status.set_label(&message);
            if map.visible() {
                map.render(true);
            }
        });
    }

    fn focus(self: &Rc<Self>, session: &str, pane: Option<&Selection>, target: Option<Target>) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let weak = Rc::downgrade(self);
        let session = session.to_owned();
        let pane = pane.cloned();
        view.notes.before_change(move |_| {
            if let Some(map) = weak.upgrade()
                && map.visible()
            {
                map.open_verified(&session, pane.as_ref(), target);
            }
        });
    }

    fn open_verified(
        self: &Rc<Self>,
        session: &str,
        pane: Option<&Selection>,
        target: Option<Target>,
    ) {
        if self.loading.get() {
            return;
        }
        let revision = self.invalidate();
        let Some(t) = target else {
            self.open_pair(session, pane, None);
            return;
        };
        let Some(scope) = self.catalog.borrow().as_ref().map(|c| c.scope.clone()) else {
            return;
        };
        // A timer or another window can change the saved import or the link
        // while the graph is open. Revalidate both before pairing a screen.
        let pair = pane.cloned();
        let name = session.to_owned();
        let weak = Rc::downgrade(self);
        let work = gio::spawn_blocking(move || {
            const CHANGED: &str =
                "The import or link changed. Refresh the map before opening this issue.";
            let catalog = sync::graph_catalog()?;
            if catalog.scope != scope {
                return Err(CHANGED);
            }
            if let Some(p) = &pair {
                let links = links::load(&scope)?;
                if links.get(&name, &p.id, p.terminal.as_deref().ok_or(CHANGED)?) != Some(t) {
                    return Err(CHANGED);
                }
            }
            let path = issue_for(&catalog, t).ok_or(CHANGED)?.path.clone();
            Ok((name, pair, path))
        });
        glib::MainContext::default().spawn_local(async move {
            let result = work
                .await
                .unwrap_or(Err("Could not verify the selected issue."));
            let Some(map) = weak.upgrade() else { return };
            if map.revision.get() != revision || !map.visible() {
                return;
            }
            match result {
                Ok((session, pane, path)) => map.open_pair(&session, pane.as_ref(), Some(path)),
                Err(error) => map.status.set_label(error),
            }
        });
    }

    fn open_pair(&self, session: &str, pane: Option<&Selection>, path: Option<std::path::PathBuf>) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        if view.client.borrow().session != session {
            return;
        }
        if let Some(selected) = pane
            && (selected.terminal.is_none()
                || !view.panes.borrow().iter().any(|p| &p.target == selected))
        {
            self.status
                .set_label("This pane changed. Select a current terminal.");
            return;
        }
        view.notes.open_generated(path);
        self.mode(1);
        view.select(session.to_owned(), pane.cloned());
    }

    fn edit_link(self: &Rc<Self>) {
        let (Some(view), Some(parent), Some(catalog)) = (
            self.view.upgrade(),
            self.parent.upgrade(),
            self.catalog.borrow().clone(),
        ) else {
            return;
        };
        if !self.available.get() || !view.online.get() || self.loading.get() {
            return;
        }
        let client = view.client.borrow();
        let session = client.session.clone();
        let mut selected = 0;
        let mut identities = Vec::new();
        let rows = view
            .panes
            .borrow()
            .iter()
            .filter_map(|p| {
                let term = p.target.terminal.as_ref()?;
                if Some(&p.target) == client.target.as_ref() {
                    selected = identities.len();
                }
                let name = format!(
                    "{}   ·   {} / {}   ·   {}",
                    p.target.id, p.workspace, p.tab, p.agent
                );
                identities.push(p.target.clone());
                Some((name, self.links.borrow().get(&session, &p.target.id, term)))
            })
            .collect();
        self.invalidate();
        let weak = Rc::downgrade(self);
        let scope = catalog.scope.clone();
        link_dialog::open(&parent, rows, selected, catalog, move |i, t| {
            let Some(map) = weak.upgrade() else {
                return Err("Map unavailable.");
            };
            let Some(view) = map.view.upgrade() else {
                return Err("Window unavailable.");
            };
            let pane = identities.get(i).ok_or("Choose a pane.")?;
            if !view.online.get()
                || session != view.client.borrow().session
                || !view.panes.borrow().iter().any(|p| p.target == *pane)
            {
                return Err("Terminal changed. Close and choose the pane again.");
            }
            if map.loading.get() {
                return Err("Wait for the map to finish updating.");
            }
            map.save(session.clone(), pane.clone(), scope.clone(), t);
            Ok(())
        });
    }

    fn save(
        self: &Rc<Self>,
        session: String,
        pane: Selection,
        scope: String,
        target: Option<Target>,
    ) {
        self.invalidate();
        self.loading.set(true);
        self.activity.set_sensitive(false);
        self.content.set_sensitive(false);
        self.link.set_sensitive(false);
        self.refresh.set_sensitive(false);
        self.status
            .set_label("Verifying the pane and latest local import…");
        let mut links = self.links.borrow().clone();
        let weak = Rc::downgrade(self);
        let work = gio::spawn_blocking(move || {
            let catalog = sync::graph_catalog()?;
            if catalog.scope != scope || target.is_some_and(|t| issue_for(&catalog, t).is_none()) {
                return Err("Import changed. Refresh the map and select the issue again.");
            }
            // A metadata-only poll verifies the exact terminal without reading its screen.
            let mut client = crate::herdr::Client::new(session.clone(), None);
            if !client
                .poll()
                .is_ok_and(|u| u.panes.iter().any(|p| p.target == pane))
            {
                return Err("Pane unavailable. Refresh the map and choose the pane again.");
            }
            links.set(
                &session,
                &pane.id,
                pane.terminal.as_deref().ok_or("Terminal unavailable.")?,
                target,
            )?;
            Ok((links, catalog))
        });
        glib::MainContext::default().spawn_local(async move {
            let result = work
                .await
                .unwrap_or(Err("Could not save the link. Refresh to check it."));
            let Some(map) = weak.upgrade() else { return };
            map.loading.set(false);
            map.refresh.set_sensitive(true);
            match result {
                Ok((links, catalog)) => {
                    let feedback = target.map_or_else(
                        || "Pane unlinked".into(),
                        |t| format!("Linked to #{}", t.issue),
                    );
                    map.status
                        .set_label(&format!("{feedback}   ·   Import {}", catalog.checked));
                    if matches!(map.page.get(), Page::Tree(p) if !catalog.projects.contains_key(&p))
                    {
                        map.page.set(Page::Ring);
                    }
                    map.catalog.replace(Some(Rc::new(catalog)));
                    map.links.replace(links);
                }
                Err(error) => map.status.set_label(error),
            }
            if map.visible() {
                map.render(true);
            }
        });
    }

    fn render(self: &Rc<Self>, animate: bool) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let session = view.client.borrow().session.clone();
        let online = view.online.get();
        let panes = view.panes.borrow();
        let catalog = self.catalog.borrow();
        let catalog = catalog.as_deref();
        let links = self.links.borrow();
        let mut lanes: Vec<_> = panes
            .iter()
            .map(|p| {
                let issue = p
                    .target
                    .terminal
                    .as_ref()
                    .and_then(|term| links.get(&session, &p.target.id, term))
                    .and_then(|t| issue_for(catalog?, t));
                Lane {
                    pane: p,
                    state: Activity::from_herdr(&p.status, online),
                    issue,
                }
            })
            .collect();
        lanes.sort_by_key(|l| priority(l.state));
        self.link.set_sensitive(
            online && !lanes.is_empty() && self.available.get() && !self.loading.get(),
        );
        let waiting = lanes.iter().filter(|l| l.state.needs_you()).count();
        let connected = if online { "Connected" } else { "Disconnected" };
        self.breadcrumb
            .set_label(&format!("Herdr   /   {session}   ·   {connected}"));
        self.headline.set_label(&match (online, waiting) {
            (false, _) => "Herdr offline".into(),
            (true, 0) => "Agent map".into(),
            (true, 1) => "One session needs you".into(),
            _ => format!("{waiting} sessions need you"),
        });
        self.activity.set_sensitive(!self.loading.get());
        self.content.set_sensitive(!self.loading.get());
        self.show_activity(&session, &lanes);
        // Status changes can move activity rows, but never move a graph node
        // out from under the pointer. Keep the same order when disconnected.
        lanes.sort_by(|a, b| {
            let key = |lane: &Lane| lane.issue.map_or(u64::MAX, |i| i.id);
            key(a)
                .cmp(&key(b))
                .then(a.pane.target.id.cmp(&b.pane.target.id))
        });
        let list = self.page.get() == Page::List;
        self.search.set_visible(list);
        for (b, active) in [
            (&self.ring, self.page.get() == Page::Ring),
            (&self.list, list),
        ] {
            if active {
                b.add_css_class("active")
            } else {
                b.remove_css_class("active")
            }
        }
        let focus = self
            .parent
            .upgrade()
            .and_then(|win| gtk::prelude::GtkWindowExt::focus(&win))
            .filter(|w| w.is_ancestor(&self.content))
            .map(|w| w.widget_name());
        while let Some(w) = self.content.first_child() {
            self.content.remove(&w);
        }
        if self.loading.get() && catalog.is_none() {
            self.title.set_label("Projects");
            self.page_range(0, 1);
            self.guide.set_label("Reading the saved import…");
            return;
        }
        match (self.page.get(), catalog) {
            (Page::Tree(p), Some(c)) => self.tree(&session, &lanes, c, p, animate),
            (Page::List, _) => self.show_list(&session, &lanes, catalog),
            (_, _) => self.overview(&session, &lanes, catalog, animate),
        }
        if let Some(name) = focus {
            restore_focus(self.content.upcast_ref(), name.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn moved_or_hidden_issues_cannot_reuse_old_links() {
        let catalog = GraphCatalog {
            scope: String::new(),
            checked: String::new(),
            projects: Default::default(),
            issues: vec![GraphIssue {
                id: 34,
                project: 1,
                subject: "Issue".into(),
                status: "Open".into(),
                path: "34.md".into(),
            }],
        };
        assert!(
            issue_for(
                &catalog,
                Target {
                    project: 1,
                    issue: 34
                }
            )
            .is_some()
        );
        assert!(
            issue_for(
                &catalog,
                Target {
                    project: 2,
                    issue: 34
                }
            )
            .is_none()
        );
        assert!(
            issue_for(
                &catalog,
                Target {
                    project: 1,
                    issue: 35
                }
            )
            .is_none()
        );
        assert!(priority(Activity::Blocked) < priority(Activity::Working));
        assert!(priority(Activity::Working) < priority(Activity::Unknown));
    }
}
