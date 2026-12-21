use super::*;

fn page(title: &str) -> Pane {
    let page = Pane::new(Orientation::Vertical, 10);
    page.add_css_class("setup-page");
    page.append(&label(title, "setup-title"));
    page
}

fn paragraph(text: &str) -> Label {
    let l = label(text, "sub");
    l.set_max_width_chars(56);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    l
}

pub(super) fn build(app: &Application) -> (ApplicationWindow, Rc<Wizard>) {
    let parent = app.active_window();
    let win = ApplicationWindow::builder()
        .application(app)
        .title("Workbench · Redmine")
        .default_width(736)
        .default_height(630)
        .modal(true)
        .destroy_with_parent(true)
        .build();
    win.set_transient_for(parent.as_ref());
    win.add_css_class("workbench");
    let root = Pane::new(Orientation::Vertical, 0);
    root.add_css_class("setup");
    win.set_child(Some(&root));
    let header = row("head", 12);
    header.append(&logo());
    header.append(&label("Redmine", "brand"));
    header.append(&flexible(label(" /    Obsidian setup", "sub")));
    let manage = button("Background sync");
    manage.set_tooltip_text(Some("Manage the saved import schedule  ·  Ctrl+B"));
    header.append(&manage);
    root.append(&header);

    let card = Pane::new(Orientation::Vertical, 0);
    card.set_css_classes(&["split", "card"]);
    root.append(&card);
    let progress = row("setup-progress", 6);
    progress.set_homogeneous(true);
    let mut stages = Vec::new();
    for (i, name) in ["Connection", "Projects", "Review", "Background"]
        .iter()
        .enumerate()
    {
        let stage = label(&format!("{}    {name}", i + 1), "setup-step");
        stage.set_xalign(0.5);
        progress.append(&stage);
        stages.push(stage);
    }
    card.append(&progress);
    let pages = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::SlideLeftRight)
        .transition_duration(160)
        .vexpand(true)
        .build();
    card.append(&pages);

    let connect = page("Connect your workspace");
    let url = field(&connect, "Redmine URL", "https://redmine.example.org", None);
    let vault = field(
        &connect,
        "Obsidian vault",
        "Select your existing vault folder",
        Some(true),
    );
    let typed = Pane::new(Orientation::Vertical, 9);
    let caption = label("Redmine API key", "subject");
    let secret = gtk::PasswordEntry::builder()
        .placeholder_text("Paste your API key")
        .hexpand(true)
        .build();
    secret.add_css_class("session-name");
    caption.set_mnemonic_widget(Some(&secret));
    typed.append(&caption);
    typed.append(&secret);
    connect.append(&typed);
    let existing = Pane::new(Orientation::Vertical, 9);
    let key = field(
        &existing,
        "API key file",
        "Choose a private key file",
        Some(false),
    );
    connect.append(&existing);
    let use_file = gtk::CheckButton::with_label("Use an existing key file");
    use_file
        .bind_property("active", &existing, "visible")
        .sync_create()
        .build();
    use_file
        .bind_property("active", &typed, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    connect.append(&use_file);
    let explanation = paragraph(
        "After verification, Workbench saves your key in a private plaintext file outside the vault. Only your account can read it.",
    );
    let file_hint = paragraph(
        "Choose a file you own outside the vault, with permissions 0600 or 0400. Workbench will use it in place.",
    );
    use_file
        .bind_property("active", &file_hint, "visible")
        .sync_create()
        .build();
    use_file
        .bind_property("active", &explanation, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    connect.append(&explanation);
    connect.append(&file_hint);
    pages.add_named(&connect, Some("connection"));

    let choose = page("Choose projects to import");
    let account = flexible(label("", "sub"));
    choose.append(&account);
    let filter = row("setup-filter", 16);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search by project name or #ID"));
    search.add_css_class("issue-search");
    search.set_hexpand(true);
    let count = label("0 selected", "working");
    filter.append(&search);
    filter.append(&count);
    choose.append(&filter);
    let rows = Pane::new(Orientation::Vertical, 3);
    rows.add_css_class("setup-list");
    let scroll = gtk::ScrolledWindow::builder()
        .child(&rows)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    choose.append(&scroll);
    choose.append(&paragraph("Changing this selection leaves older summaries in the vault. Your personal notes stay separate."));
    pages.add_named(&choose, Some("projects"));

    let review = page("Review your import");
    let destination = flexible(label("", "sub"));
    destination.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    review.append(&destination);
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
    let scroller = gtk::ScrolledWindow::builder()
        .child(&files)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    scroller.add_css_class("update-text");
    review.append(&scroller);
    review.append(&paragraph("Apply saves these settings and updates generated Markdown. Any running timer will use this selection on its next import."));
    pages.add_named(&review, Some("review"));

    let background = Pane::new(Orientation::Vertical, 18);
    background.add_css_class("setup-page");
    let schedule_title = label("Background sync", "setup-title");
    background.append(&schedule_title);
    let state = row("setup-state", 10);
    state.append(&icon("document-open-recent"));
    let schedule_status = label("", "group");
    state.append(&schedule_status);
    background.append(&state);
    let schedule_detail = paragraph("");
    let info = gtk::ScrolledWindow::builder()
        .child(&schedule_detail)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    schedule_detail.set_yalign(0.);
    background.append(&info);
    background.append(&paragraph(
        "Open Issues in the observer to browse saved notes or refresh manually.",
    ));
    pages.add_named(&background, Some("background"));

    let footer = row("bar-bottom", 10);
    let back = button("Close");
    let confirm = button("Apply and save");
    confirm.add_css_class("update-commit");
    let spinner = gtk::Spinner::new();
    spinner
        .bind_property("spinning", &spinner, "visible")
        .sync_create()
        .build();
    let message = paragraph("");
    message.set_hexpand(true);
    message.set_max_width_chars(34);
    let secondary = button("Disable sync…");
    let next = button("Connect");
    next.add_css_class("update-primary");
    for b in [&back, &confirm] {
        footer.append(b);
    }
    footer.append(&spinner);
    footer.append(&message);
    footer.append(&secondary);
    footer.append(&next);
    card.append(&footer);

    let w = Rc::new(Wizard {
        win: win.downgrade(),
        pages,
        stages,
        step: Cell::new(Step::Connection),
        url,
        vault,
        key,
        secret,
        use_file,
        manage,
        account,
        search,
        rows,
        count,
        projects: RefCell::default(),
        selected: RefCell::default(),
        destination,
        files,
        plan: RefCell::default(),
        verified: RefCell::default(),
        previewing: Cell::new(false),
        saved: RefCell::default(),
        schedule_title,
        schedule_detail,
        schedule_status,
        spinner,
        message,
        back,
        next,
        secondary,
        confirm,
    });
    (win, w)
}
