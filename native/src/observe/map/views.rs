use super::{
    stage::{CENTER, Stage},
    *,
};
use crate::{
    activity,
    geometry::{self, Point},
};
use std::{collections::BTreeMap, ops::Range};

const HUES: [&str; 3] = ["sky", "apricot", "mint"];

fn node(title: &str, detail: &str, style: &str) -> Button {
    let button = Button::new();
    button.set_css_classes(&["map-node", style]);
    let item = Pane::new(Orientation::Vertical, 3);
    item.set_valign(gtk::Align::Center);
    for (text, class) in [(title, "node-title"), (detail, "node-detail")] {
        if text.is_empty() {
            continue;
        }
        let text = flexible(label(text, class));
        text.set_xalign(0.5);
        item.append(&text);
    }
    button.set_tooltip_text(Some(&format!("{title}\n{detail}")));
    button.set_child(Some(&item));
    button
}

fn line(title: &str, detail: &str) -> Button {
    let button = Button::new();
    button.add_css_class("issue");
    let content = row("map-line", 8);
    let item = Pane::new(Orientation::Vertical, 4);
    item.append(&flexible(label(title, "project-name")));
    item.append(&flexible(label(detail, "sub")));
    content.append(&item);
    content.append(&icon("go-next"));
    button.set_tooltip_text(Some(&format!("{title}\n{detail}")));
    button.set_child(Some(&content));
    button
}

fn count(n: usize, item: &str) -> String {
    format!("{n} {item}{}", if n == 1 { "" } else { "s" })
}

fn sizes(project: u64, catalog: &GraphCatalog, lanes: &[Lane]) -> String {
    let n = catalog
        .issues
        .iter()
        .filter(|i| i.project == project)
        .count();
    let linked = lanes
        .iter()
        .filter(|l| l.issue.is_some_and(|i| i.project == project))
        .count();
    format!("{}   ·   {linked} linked", count(n, "issue"))
}

fn satellite(parent: Point, idx: usize, count: usize, pair: bool, second: bool) -> Point {
    match count {
        1 => Point {
            x: if second { 0.82 } else { 0.18 },
            y: 0.22,
        },
        2 => Point {
            x: parent.x,
            y: if second { 0.80 } else { 0.20 },
        },
        _ if idx == 2 => Point {
            x: if second { 0.80 } else { 0.20 },
            y: 0.84,
        },
        _ => Point {
            x: parent.x
                + if !pair {
                    0.
                } else if second {
                    0.12
                } else {
                    -0.12
                },
            y: 0.108,
        },
    }
}

// Every linked agent gets a branch. An unlinked issue still has a note path.
struct Branch<'a> {
    issue: &'a GraphIssue,
    lane: Option<&'a Lane<'a>>,
}
fn branches<'a>(
    lanes: &'a [Lane<'a>],
    issues: &'a [GraphIssue],
    project: Option<u64>,
) -> Vec<Branch<'a>> {
    let mut linked: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for lane in lanes {
        if let Some(i) = lane.issue {
            linked.entry(i.id).or_default().push(lane);
        }
    }
    let mut out = Vec::new();
    for issue in issues
        .iter()
        .filter(|i| project.is_none_or(|p| i.project == p))
    {
        if let Some(group) = linked.get(&issue.id) {
            for lane in group {
                out.push(Branch {
                    issue,
                    lane: Some(*lane),
                });
            }
        } else {
            out.push(Branch { issue, lane: None });
        }
    }
    out.sort_by_key(|b| b.lane.is_none());
    out
}

impl Map {
    pub(super) fn page_range(&self, len: usize, size: usize) -> Range<usize> {
        let pages = len.div_ceil(size).max(1);
        let page = self.offset.get().min(pages - 1);
        self.offset.set(page);
        self.counter.set_label(&format!("{} / {pages}", page + 1));
        self.prev.set_sensitive(page != 0);
        self.next.set_sensitive(page + 1 < pages);
        for w in [
            self.prev.upcast_ref::<gtk::Widget>(),
            self.next.upcast_ref(),
            self.counter.upcast_ref(),
        ] {
            w.set_visible(pages > 1);
        }
        (page * size)..len.min((page + 1) * size)
    }

    fn route(self: &Rc<Self>, button: &Button, page: Page) {
        button.set_widget_name(&match page {
            Page::Tree(p) => format!("project-{p}"),
            Page::Ring => "root".into(),
            Page::List => "hub".into(),
        });
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(map) = weak.upgrade() {
                map.navigate(page);
            }
        });
    }

    fn bind(
        self: &Rc<Self>,
        button: &Button,
        session: &str,
        lane: Option<&Lane>,
        issue: Option<&GraphIssue>,
    ) {
        let weak = Rc::downgrade(self);
        let kind = if button.has_css_class("file") {
            "file"
        } else if button.has_css_class("task") {
            "task"
        } else {
            "pane"
        };
        button.set_widget_name(&format!(
            "{kind}-{}-{}",
            issue.map_or(0, |i| i.id),
            lane.and_then(|l| l.pane.target.terminal.as_deref())
                .unwrap_or_default()
        ));
        let session = session.to_owned();
        let selection = lane.map(|l| l.pane.target.clone());
        let target = issue.map(|i| Target {
            project: i.project,
            issue: i.id,
        });
        if let Some(l) = lane {
            if l.state.needs_you() {
                button.add_css_class("blocked");
            }
            if l.state == Activity::Disconnected && target.is_none() {
                button.set_sensitive(false);
            }
        }
        button.connect_clicked(move |_| {
            if let Some(map) = weak.upgrade() {
                map.focus(&session, selection.as_ref(), target);
            }
        });
    }

    pub(super) fn show_activity(self: &Rc<Self>, session: &str, lanes: &[Lane]) {
        let focus = self.activity.focus_child().map(|b| b.widget_name());
        while let Some(child) = self.activity.first_child() {
            self.activity.remove(&child);
        }
        if lanes.is_empty() {
            let text = label("No panes in this session", "sub");
            text.set_margin_top(15);
            self.activity.append(&text);
        }
        let mut last = None;
        for lane in lanes {
            if last != Some(lane.state) {
                last = Some(lane.state);
                let n = lanes.iter().filter(|l| l.state == lane.state).count();
                let group = label(
                    &format!("{}   ·   {n}", lane.state.label().to_uppercase()),
                    "activity-heading",
                );
                group.add_css_class(lane.state.css());
                self.activity.append(&group);
            }
            let title = lane.issue.map_or(lane.pane.tab.as_str(), |i| &i.subject);
            let detail = lane.issue.map_or_else(
                || format!("{}   ·   Unlinked", lane.agent()),
                |i| format!("{}   ·   #{}", lane.agent(), i.id),
            );
            let b = line(title, &format!("{detail}   ·   {}", lane.pane.target.id));

            self.bind(&b, session, Some(lane), lane.issue);
            self.activity.append(&b);
            if focus.as_ref() == Some(&b.widget_name()) {
                b.grab_focus();
            }
        }
    }

    pub(super) fn overview(
        self: &Rc<Self>,
        session: &str,
        lanes: &[Lane],
        catalog: Option<&GraphCatalog>,
        animate: bool,
    ) {
        let mut stage = Stage::default();
        if let Some(catalog) = catalog {
            let projects: Vec<_> = catalog.projects.iter().collect();
            let range = self.page_range(projects.len(), 3);
            let n = range.len();
            self.title
                .set_label(&format!("Projects   /   {}", projects.len()));
            self.guide
                .set_label("Select a project to explore its issues or an agent to open Focus.");
            for (idx, (&pid, name)) in projects[range].iter().copied().enumerate() {
                let p = geometry::ring(idx, n);
                let root = node(name, &sizes(pid, catalog, lanes), HUES[idx]);
                self.route(&root, Page::Tree(pid));
                stage.place(root, p, 186, 72);
                stage.connect(CENTER, p, idx);
                let linked: Vec<_> = lanes
                    .iter()
                    .filter_map(|l| Some((l, l.issue.filter(|i| i.project == pid)?)))
                    .take(2)
                    .collect();
                for (j, (l, issue)) in linked.iter().enumerate() {
                    let end = satellite(p, idx, n, linked.len() > 1, j == 1);
                    let b = node(
                        l.agent(),
                        &format!("#{}  ·  {}", issue.id, l.state.label()),
                        "satellite",
                    );
                    self.bind(&b, session, Some(l), Some(issue));
                    stage.place(b, end, 165, 60);
                    stage.connect(p, end, idx);
                }
            }
        } else {
            self.title.set_label("Herdr sessions");
            self.guide
                .set_label("Import projects with Redmine, then refresh to link these panes.");
            let range = self.page_range(lanes.len(), 6);
            let count = range.len();
            for (i, lane) in lanes[range].iter().enumerate() {
                let p = geometry::ring(i, count);
                let node = node(
                    &lane.pane.tab,
                    &format!("{}  ·  {}", lane.agent(), lane.state.label()),
                    HUES[i % 3],
                );
                self.bind(&node, session, Some(lane), None);
                stage.connect(CENTER, p, i % 3);
                stage.place(node, p, 180, 72);
            }
        }
        let center = node(
            &lanes.len().to_string(),
            if lanes.len() == 1 {
                "session"
            } else {
                "sessions"
            },
            "hub",
        );
        self.route(&center, Page::List);
        center.set_tooltip_text(Some("Browse the searchable list"));
        stage.place(center, CENTER, 108, 108);
        self.content.append(&stage.build(true, animate));
    }

    pub(super) fn tree(
        self: &Rc<Self>,
        session: &str,
        lanes: &[Lane],
        catalog: &GraphCatalog,
        project: u64,
        animate: bool,
    ) {
        let Some(name) = catalog.projects.get(&project) else {
            return;
        };
        let branches = branches(lanes, &catalog.issues, Some(project));
        let range = self.page_range(branches.len(), 3);
        let n = range.len();
        let hue = catalog
            .projects
            .keys()
            .position(|k| *k == project)
            .unwrap_or(0)
            % 3;
        self.title.set_label(&format!("Projects   /   {name}"));
        self.guide
            .set_label("Select an issue, pane or note to open Focus. Esc returns to the ring.");
        let mut stage = Stage::default();
        let origin = Point { x: 0.5, y: 0.878 };
        let root = node(name, &sizes(project, catalog, lanes), HUES[hue]);
        self.route(&root, Page::Ring);
        stage.place(root, origin, 214, 66);
        if n == 0 {
            let empty = node("No imported issues", "Back to projects", "satellite");
            self.route(&empty, Page::Ring);
            stage.place(empty, CENTER, 225, 70);
            stage.connect(origin, CENTER, hue);
        }
        for (idx, b) in branches[range].iter().enumerate() {
            let x = geometry::branch(idx, n);
            let issue = Point { x, y: 0.60 };
            let agent = Point { x, y: 0.345 };
            let note = Point { x, y: 0.114 };
            let i = b.issue;
            let task = node(&i.subject, &format!("#{}   ·   {}", i.id, i.status), "task");
            self.bind(&task, session, b.lane, Some(i));
            stage.place(task, issue, 230, 74);
            stage.connect(origin, issue, hue);
            if let Some(lane) = b.lane {
                let tool = node(
                    lane.agent(),
                    &format!("{}  ·  {}", lane.pane.target.id, lane.state.label()),
                    "satellite",
                );
                self.bind(&tool, session, Some(lane), Some(i));
                stage.place(tool, agent, 184, 64);
                stage.connect(issue, agent, hue);
                stage.connect(agent, note, 3);
            } else {
                stage.connect(issue, note, 3);
            }
            let file = node(&format!("{}.md", i.id), "Obsidian", "file");
            self.bind(&file, session, b.lane, Some(i));
            stage.place(file, note, 139, 55);
        }
        self.content.append(&stage.build(false, animate));
    }

    pub(super) fn show_list(
        self: &Rc<Self>,
        session: &str,
        lanes: &[Lane],
        catalog: Option<&GraphCatalog>,
    ) {
        self.first_result.set(None);
        let query = self.search.text();
        let q = query.trim();
        let exact = q.strip_prefix('#').and_then(|id| id.parse::<u64>().ok());
        self.title.set_label("List");
        self.guide
            .set_label("Enter opens the first match. Esc returns to the ring.");
        let list = Pane::new(Orientation::Vertical, 2);
        list.add_css_class("map-rows");
        enum ResultRow<'a> {
            Project(u64, &'a str),
            Issue(Branch<'a>),
            Pane(&'a Lane<'a>),
        }
        let mut rows = Vec::new();
        if let Some(c) = catalog {
            for (&id, name) in &c.projects {
                if exact.is_none() && activity::matches(q, name, "", "") {
                    rows.push(ResultRow::Project(id, name));
                }
            }
            for b in branches(lanes, &c.issues, None) {
                let i = b.issue;
                let matched = match exact {
                    Some(id) => i.id == id,
                    None => {
                        activity::matches(q, &i.subject, &i.id.to_string(), &c.projects[&i.project])
                            || b.lane.is_some_and(|l| {
                                activity::matches(q, l.agent(), &l.pane.tab, &l.pane.target.id)
                            })
                    }
                };
                if matched {
                    rows.push(ResultRow::Issue(b));
                }
            }
        }
        for l in lanes
            .iter()
            .filter(|l| exact.is_none() && l.issue.is_none())
        {
            if activity::matches(q, l.agent(), &l.pane.tab, &l.pane.target.id) {
                rows.push(ResultRow::Pane(l));
            }
        }
        if rows.is_empty() {
            list.append(&label("No matching results", "sub"));
        }
        let range = self.page_range(rows.len(), 30);
        for item in &rows[range] {
            let button = match item {
                ResultRow::Project(id, name) => {
                    let b = line(name, "Project   ·   Show branches");
                    self.route(&b, Page::Tree(*id));
                    b
                }
                ResultRow::Issue(b) => {
                    let i = b.issue;
                    let pane = b.lane.map_or_else(
                        || "Note only".into(),
                        |l| {
                            format!(
                                "{}   ·   {}   ·   {}",
                                l.agent(),
                                l.pane.target.id,
                                l.state.label()
                            )
                        },
                    );
                    let row = line(
                        &format!("#{}   {}", i.id, i.subject),
                        &format!("{}   ·   {pane}", i.status),
                    );
                    self.bind(&row, session, b.lane, Some(i));
                    row
                }
                ResultRow::Pane(l) => {
                    let b = line(
                        &l.pane.tab,
                        &format!("{}   ·   {}   ·   Unlinked", l.pane.target.id, l.agent()),
                    );
                    self.bind(&b, session, Some(l), None);
                    b
                }
            };
            if self.first_result.upgrade().is_none() {
                self.first_result.set(Some(&button));
            }
            list.append(&button);
        }
        self.content.append(
            &gtk::ScrolledWindow::builder()
                .vexpand(true)
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&list)
                .build(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_each_pair_of_pane_buttons_in_bounds_and_separate() {
        let (w, h) = (660., 390.);
        for n in 1..=3 {
            let mut boxes = vec![(CENTER, 108., 108.)];
            for i in 0..n {
                let p = geometry::ring(i, n);
                boxes.push((p, w * 0.22, 72.));
                for second in [false, true] {
                    boxes.push((satellite(p, i, n, true, second), w * 0.22, 60.));
                }
            }
            for (i, &(a, aw, ah)) in boxes.iter().enumerate() {
                assert!(a.x * w >= aw / 2. && a.x * w + aw / 2. <= w);
                assert!(a.y * h >= ah / 2. && a.y * h + ah / 2. <= h);
                for &(b, bw, bh) in &boxes[i + 1..] {
                    assert!(
                        (b.x - a.x).abs() * w >= (aw + bw) / 2.
                            || (b.y - a.y).abs() * h >= (ah + bh) / 2.,
                        "{a:?} overlaps {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_unlinked_issue_keeps_its_note_and_never_gets_an_arbitrary_pane() {
        let issue = |id, project| GraphIssue {
            id,
            project,
            subject: "Same".into(),
            status: "Open".into(),
            path: format!("{id}.md").into(),
        };
        let issues = [issue(7, 1), issue(8, 2), issue(9, 1)];
        let tree = branches(&[], &issues, Some(1));
        assert_eq!(tree.iter().map(|b| b.issue.id).collect::<Vec<_>>(), [7, 9]);
        assert!(tree.iter().all(|b| b.lane.is_none()));
        assert!(branches(&[], &issues, Some(3)).is_empty());
    }
}
