# Workbench

A Linux desktop for working in a Herdr terminal beside an Obsidian note and its Redmine issue.

**[Live observer](#observe-a-local-session)** follows one Herdr pane and one file you choose. You can [start a new tool](#start-and-reconnect-tools) or find agents that need you. Click **Observe live** in the sample window to connect. [Take control](#type-in-a-live-terminal) lets you reply to the selected agent. [Edit a personal note](#edit-personal-notes) without changing the imported issue.

**[Agent map](#explore-the-live-agent-map)** connects imported Redmine projects, their generated Obsidian notes and the Herdr panes you link. Press **Ctrl+M** in the live observer.

**[Redmine setup](#bring-redmine-issues-into-obsidian)** connects your account and vault, previews Markdown changes and lets you opt into automatic imports. Open **Issues** in the observer to search the last import offline or [preview a refresh](#refresh-saved-issues). With a connection, [update one issue](#update-a-redmine-issue) after reviewing the change.

**[Shell lab](#try-the-shell-lab)** provides a disposable Bash for testing keyboard input, paste and resizing. It has its own terminal and never routes keys to a Herdr session.

**Offline preview** remains the default. Six fictional issues connect three sample projects with Claude Code, Codex and Fish sessions. Typing echoes locally in the sample. The browser preview is entirely offline. The Redmine importer and disposable shell are separate desktop tools. See the [roadmap](docs/ROADMAP.md) for future work.

![Native agent map with three example projects and four Herdr panes](docs/images/live-ring.png)

[Live Focus](docs/images/live-focused.png) · [New tab dialog](docs/images/launch.png) · [Offline native Desk](docs/images/native.png) · [Roadmap](docs/ROADMAP.md)

## Try the browser preview

Open [index.html](index.html) locally from a checkout. To make a portable HTML file that also works offline, run the following from the repository root.

```sh
python3 build-preview.py
```

Open the generated `Workbench.html` in Firefox or Chromium. The build uses only the Python standard library. No server is required.

1. In **Desk**, press `/`, type `1842` and press Enter. Compare **My note** with the read-only **Redmine summary**. Edit the note and tick a task.
2. Open **Agent map**. Click **Campus Portal** to expand its branches. Choose a file to open the matching note in Focus. Escape returns from a branch to the ring. The List view offers the same sessions as rows.
3. Return to **Desk**. Drag the divider or use its arrow keys. On a desktop, the overlapping windows icon detaches the terminal. Move it by dragging the title bar or using arrow keys on the dock button.
4. Choose **Take control** to try local echo. Press **Shift+Escape** to release. Changing views, leaving the terminal or 60 seconds of inactivity also revokes control.
5. Try **Sync preview** with different project and issue filters. Compare the simulated file list with the offline state. **Usage** displays fictional costs and token counts. **Appearance** adjusts the wallpaper, opacity and terminal background.

Use **Export Markdown** to keep a browser draft before reloading. Drafts and settings live in memory. The native preview discards edits on close.

| [Project ring](docs/images/map.png) | [Issue branches](docs/images/tree.png) |
| --- | --- |
| ![Ring with projects and sample agent sessions](docs/images/map.png) | ![Campus Portal expanded to three issues with linked terminals and notes](docs/images/tree.png) |

[Browser Desk](docs/images/desk.png) · [Sample usage](docs/images/usage.png) · [Roadmap and acceptance criteria](docs/ROADMAP.md)

## Run the Rust desktop preview

The native application implements Desk, Focus and the animated Agent map with GTK4, VTE and GtkSourceView 5. The floating terminal, usage chart, appearance controls, export and sync simulation are browser features.

Use a recent stable Rust toolchain with Rust 2024 edition support and the development packages for GTK 4.12 or newer, VTE for GTK4 and GtkSourceView 5. On Ubuntu 24.04 the native libraries can be installed with the following command.

```sh
sudo apt-get install build-essential pkg-config libgtk-4-dev libvte-2.91-gtk4-dev libgtksourceview-5-dev
```

From a Linux graphical session, run the native preview from the repository root.

```sh
cargo run --locked --manifest-path native/Cargo.toml
```

Keep the `assets` directory in place during compilation. The native app embeds the wallpaper at build time.

### Observe a local session

Install Herdr 0.9.1 on your PATH and start a session in Herdr. From the repository root, run

```sh
cargo run --locked --manifest-path native/Cargo.toml -- --observe
```

1. The left rail lists panes from the local `default` session. For a named session, enter its name and click **Connect**. No screen is requested until you select a pane.
2. Choose a pane to follow its visible text. Drag the divider or scroll to see a larger terminal. **Stop viewing** clears the displayed frame. **Ctrl+Q** closes the observer and leaves Herdr running.
3. Click **Choose note** to follow one local `.md` or `.markdown` file. Choose **Edit** to write in Workbench, or keep editing in Obsidian. You can read and save notes while Herdr is offline.

To start with a specific pane and note, substitute your session name, pane ID and file path in this example.

```sh
cargo run --locked --manifest-path native/Cargo.toml -- \
  --observe --session demo --pane w2:pA --note "./Example.md"
```

The observer uses Herdr's local status command to locate its Unix socket. It requests inventory and agent state separately from the screen, then checks the terminal identity around each read. In read-only mode, the visible screen refreshes about twice a second as plain text. Scrollback stays in Herdr. A disconnect keeps the last frame marked stale while Workbench retries. If Herdr reuses the pane ID for another terminal, select that pane again to follow it.

Notes must be UTF-8 text without NUL bytes and at most 1 MiB. A missing or unreadable file shows an error and keeps any last good copy visible. Workbench watches only the chosen file. It does not scan the vault, send the note to an agent, save terminal output or require a Redmine key.

The [protocol 22 schema excerpt](native/schema/herdr-0.9.1-observe.json) comes from `herdr api schema --json`. It contains the request and success response variants for `session.snapshot`, `pane.read` and `pane.get`, with their referenced definitions. The observer rejects other protocol versions.

### Edit personal notes

Open an imported issue from **Issues** or the Agent map. Its Redmine summary stays read-only. Click **My note** or press **Ctrl+Shift+N** to open the matching personal note. If it does not exist, Workbench starts a draft with an Obsidian link back to the issue. Nothing is created until you save.

![A personal Obsidian note beside a linked terminal in Workbench](docs/images/live-edit.png)

| Action | Shortcut |
| --- | --- |
| Edit a chosen Markdown file or finish editing | Ctrl+E |
| Save changes | Ctrl+S |
| Save the draft as a separate copy | Ctrl+Shift+S |
| Switch between a linked issue and your note | Ctrl+Shift+N |

Click the note pane to release terminal control before using editor shortcuts. A violet border marks the editor. **Unsaved** means your draft is still in memory. Closing or replacing a draft prompts you to save, discard or keep editing. Workbench has no autosave or crash recovery.

For example, issue 1842 in project 7 has a summary at `Generated/Redmine/7/1842.md` and a personal note at `Notes/Redmine/1842.md`. The importer manages the summary. Your note edits stay local. Only the separate **Update issue** form can send a change to Redmine.

If another editor changes a clean note, Workbench reloads it. If you have unsaved changes, **Save a copy** keeps both versions and opens the new file, such as `Plan (copy).md`. **Reload from disk** lets you discard the draft after confirmation. Workbench checks the current file against the version you opened before replacing it. Avoid saving the same file in two editors at the exact same time. Another application can still write through an old file handle or change the file during the final replacement.

New personal notes and copies are private to your account (mode `0600`). Workbench preserves the original permission bits and group when replacing a file. Atomic replacement changes the file’s inode and does not preserve extended attributes or custom access control lists.

### Type in a live terminal

In **Desk** or **Focus**, check the selected session, tab and pane. Click **Take control** or press **Ctrl+Shift+T**. Wait for the amber border and **In control** before typing. **Your keys go to the running process and can execute real commands or approve an agent request.** For practice, use the [disposable shell lab](#try-the-shell-lab).

![Workbench controlling a fictional export review in Herdr beside its linked Obsidian note](docs/images/live-control.png)

- **Shift+Esc** or **Release** returns to read-only mode. Changing panes or views, leaving the terminal, losing the connection or going 60 seconds without input also ends control. Reconnecting always starts read-only.
- **Ctrl+Shift+C** copies a selection. **Ctrl+Shift+V**, **Shift+Insert** or **Paste** accepts one line of plain text up to 1,024 UTF-8 bytes. Input pauses while the clipboard loads. Check the result before pressing Enter.
- **Ctrl+M** opens the map, **Ctrl+K** opens search and **Ctrl+Q** closes the observer. Workbench keeps these shortcuts even during control.
- Workbench displays live colors and follows the cursor within the existing terminal grid. Resize or scroll the local view as needed. Use Herdr for mouse-driven terminal apps and scrollback.

Control requires local Herdr 0.9.1 on Linux. Workbench verifies the terminal ID and reads the current grid size using the shell’s local PTY via `/proc`. It opens a Herdr `terminal session control` stream for that exact terminal and waits for a complete matching screen before accepting keys. A busy terminal, unverifiable size or invalid stream leaves input off. Workbench never requests a takeover or replays keys after release.

When Herdr’s own interface is open, Herdr 0.9.1 temporarily clears the PTY’s pixel dimensions during control and restores them on release. The row and column counts stay the same. Programs that handle resize signals may redraw or lose pixel-based sizing temporarily.

### Start and reconnect tools

Open at least one workspace in the local Herdr session first. Workbench lists the panes without reading their screens until you choose one.

- **Find a pane** with **Ctrl+K**. Search by workspace, tab, tool or pane ID. Press **Enter** to view the first match. **Needs you** shows only agents Herdr reports as blocked. Unknown status stays **Unknown**, even if the terminal text looks like a question.
- **Start** opens the [new tab dialog](docs/images/launch.png). Choose a tool, check the session and workspace, then choose a trusted project folder. **Start & view** runs the tool with your normal local permissions in a new background tab. The tool may read or change files according to its own settings. Workbench verifies the new terminal before displaying it. The original Herdr tab keeps focus.
- **Reconnect** refreshes the current session and keeps the selected terminal identity. It never starts a process or replays input. To follow another terminal after a restart, select it in the list. To reopen a running agent after closing Workbench, connect to its session and select its pane.

Install the tools you want and make their executables available on the desktop app’s `PATH`. The presets are Claude Code (`claude`), Codex (`codex`), Fish (`fish`), Gemini (`gemini`), Antigravity (`agy`) and OpenCode (`opencode`). Workbench resolves the executable from absolute search directories and passes the project folder separately. Tool dependencies must be available to the Herdr server.

The [launch request](native/schema/herdr-0.9.1-launch.json) uses `layout.apply` with a single executable and no existing tab or pane ID. No prompt, note, startup flags or approval answers are sent. Reply in Herdr or choose **Take control** in Workbench. If Workbench cannot verify a launch, check Herdr before starting again. It never retries the request automatically.

### Explore the live agent map

Press **Ctrl+M** in the live observer. Before your first import, the ring shows Herdr panes. After you [import Redmine projects](#bring-redmine-issues-into-obsidian), the ring shows projects, issue counts and up to two linked panes per project. The activity list includes every pane. Herdr activity updates live. Opening the map or clicking **Refresh** reads the latest saved import, including changes made by the background timer.

1. Click **Link pane**, choose a running pane, then search by project, title or exact issue number such as `#1842`. Select an issue and confirm **Link**. Each pane can follow one issue. Several panes can follow the same issue. Reopen the dialog to **Replace** or **Unlink**.
2. Open a project to see its tree. Page through up to three branches at a time. Choose an issue, agent or Markdown node to open that pair in **Focus**. An unlinked issue opens just its generated note. An unlinked pane opens just its screen.
3. Press **Ctrl+K** for the searchable list. Enter opens the first result. Use **Ctrl+Shift+A** to reach Agent activity from either the ring or the tree. Blocked agents come first. Tab and Enter work on individual nodes. Escape goes back to the ring, then Desk.

| [Issue tree](docs/images/live-tree.png) | [Linked terminal and note](docs/images/live-focused.png) |
| --- | --- |
| ![Example project with two linked agents and one unlinked issue](docs/images/live-tree.png) | ![A read-only agent screen beside the generated note for issue 1842](docs/images/live-focused.png) |

The [link dialog](docs/images/live-link.png) saves only hashed session, pane and terminal identities with numeric project and issue IDs. The file is private to your user under `$XDG_STATE_HOME/workbench` (normally `~/.local/state/workbench`), scoped to the Redmine server and vault. A reused pane ID requires a new link. Opening a linked pair checks the latest saved import and link again. Workbench never infers a link from a tab name or sends note contents to a tool.

### Try the shell lab

Click **Shell lab** in either desktop window or start it directly. You need a Linux desktop with Bash, Bubblewrap at `/usr/bin/bwrap`, a merged `/usr` layout and permission to create the required namespaces.

```sh
cargo run --locked --manifest-path native/Cargo.toml -- --shell-lab
```

The lab starts in **Observing**. Choose **Take control** and try `pwd`, `echo ışık` or `stty size`. Resize the window and run `stty size` again. The amber border indicates that typing is enabled.

| Action | Shortcut |
| --- | --- |
| Take control | Ctrl+Shift+T |
| Release | Shift+Esc |
| Copy a selection | Ctrl+Shift+C |
| Paste one line | Ctrl+Shift+V or Shift+Insert |
| Start a fresh shell after exit | Ctrl+Shift+R |
| Close the lab | Ctrl+Q |

Paste accepts up to 1,024 bytes of plain text without control characters or line breaks. Press Enter separately to submit a command. Focus loss, 60 seconds without input, release and disconnection invalidate pending clipboard reads and text composition. Reconnecting always starts a new shell with input off.

**Files in the lab are temporary.** Closing the window or exiting Bash discards them. Bubblewrap gives Bash a private `/tmp`, a separate network namespace and read-only system binaries and libraries. Workbench does not mount your home or vault, load shell startup files or save shell history. If isolation fails, the lab cannot run. Use the lab for trusted test commands. It is not designed to contain hostile code.

## Bring Redmine issues into Obsidian

The desktop and the headless `workbench-sync` command use the same importer. They need Linux 5.6 or newer and curl at `/usr/bin/curl`. For import alone, use a dedicated account with read access to the projects you need. Enable REST API access on the server.

Open **Redmine** from the sample or observer window. In the observer, release terminal control and press **Ctrl+,** to open setup from the keyboard.

1. **Connection** — Enter the HTTPS base URL, including any installation subpath, and choose your existing Obsidian vault. Paste a key into the masked field and click **Connect and save key**, or select **Use an existing key file** and click **Connect**. Workbench checks the signed-in [Redmine account](https://www.redmine.org/projects/redmine/wiki/Rest_Users) and loads accessible projects before storing a new key.
2. **Projects** — Check the account name, search by project name or exact ID such as `#42`, and select up to 500 projects. Selections survive filtering. **Preview import** fetches open and closed issues for those project IDs, excluding unselected subprojects.
3. **Review** — Check the server, vault, selected projects and generated file list. **Back** or **Esc** returns to the selection. **Apply and save** publishes the preview and remembers your settings. If the key changed during setup, reconnect and preview again.
4. **Background** — Choose **Finish** to leave the current schedule unchanged. With the [user units installed](#optional-background-imports), choose **Enable sync…**, review the target, then **Enable now** to opt in. The timer can run immediately. An existing active timer will use the saved selection on its next run.

| Connection | Review |
| --- | --- |
| ![The Redmine connection form with an empty API key field and a fictional vault](docs/images/setup-connection.png) | ![Reviewing an example project, issue summary and index before import](docs/images/setup-review.png) |

**Key storage** — A new key is stored in a plaintext file with mode `0600` in the Workbench configuration folder. A verified key remains there even if you cancel the import. Workbench never replaces a different credential. To switch accounts on the same server, select another private key file owned by your user with mode `0600` or `0400`. Keep credentials outside your vault and Git checkout. Workbench rejects symlinks in these paths.

Open `Generated/Redmine/Index.md` in Obsidian, or click **Issues** in the observer to search the saved import.

| Vault path | Ownership |
| --- | --- |
| `Generated/Redmine/Index.md` | Workbench updates this project index after the issue pages. |
| `Generated/Redmine/7/42.md` | Workbench manages the summary for issue 42 in project 7. |
| `Notes/Redmine/42.md` | Choose **My note** in Workbench or follow **My notes** in Obsidian. The importer never writes here. |

Only project IDs and names, issue IDs, subjects, status, assignee names, due dates and update timestamps are retained. Descriptions and attachments are excluded. The importer uses GET requests to the [projects API](https://www.redmine.org/projects/redmine/wiki/Rest_Projects) and [issues API](https://www.redmine.org/projects/redmine/wiki/Rest_Issues). The desktop import and background timer never post changes to Redmine. The key passes to curl over standard input. TLS errors, redirects, inconsistent pagination and access failures stop the import.

The first import reads the full selection. Later runs overlap the previous check by five minutes. A full reconciliation runs at least once per day when syncing regularly. Files for moved, inaccessible or deselected issues remain on disk but leave the index at reconciliation. Review those older files manually if access permissions change. Each file is staged and replaced atomically. The vault must support hard links and file locking. An identical run makes no vault writes. A local edit to a generated page blocks publication. Preserve the edit in your personal note and move the conflicting file aside before retrying.

Settings and any keys saved through the UI are in `$XDG_CONFIG_HOME/workbench` (default `~/.config/workbench`). A private cache under `$XDG_STATE_HOME/workbench` (default `~/.local/state/workbench`) stores the last successful selection, issue summaries, file hashes and timestamps. Keep that cache alongside the vault when migrating machines. Without it, existing summaries are treated as unrecognized files and protected against overwrites.

### Update a Redmine issue

In **Observe live**, open an imported issue from **Issues** or the Agent map. The saved API account needs permission for the action you choose. Import and manual updates use the same account.

1. Click **Update issue** on the summary or its linked personal note, or press **Ctrl+Shift+R**. Workbench checks the saved import and loads the live issue and account. A comment starts blank.
2. Pick one change. **Ctrl+1** through **Ctrl+4** switch between the four tabs.
3. Click **Review** or press **Ctrl+Enter**. Check the server, account, issue number and exact change. **Back** or **Esc** returns to the form with your input intact.
4. Choose **Post comment**, **Change status**, **Assign issue** or **Log time** to send once. Closing the review cancels it.

![Review of a comment for a fictional Redmine issue, with the account, server and Post comment button visible](docs/images/redmine-review.png)

| Action | What you can send |
| --- | --- |
| Comment | A regular issue comment visible to readers of the issue, up to 8,000 characters. Workbench never copies your personal note into this field. |
| Status | One of the transitions listed by the [Redmine issue API](https://www.redmine.org/projects/redmine/wiki/Rest_Issues). The server needs to support `allowed_statuses` (Redmine 5 or later). |
| Assign | A user or group from the [project membership list](https://www.redmine.org/projects/redmine/wiki/Rest_Memberships). Redmine decides who can be assigned. |
| Log time | A [time entry](https://www.redmine.org/projects/redmine/wiki/Rest_TimeEntries) with an activity, work date, duration and optional description of up to 255 characters. Enter up to 24 hours as `1:30`, `1.5` or `1,5`. |

Before sending, Workbench checks the saved target, signed-in account, live issue and selected option again. If they changed, reopen the issue to review fresh data. This check cannot lock the issue against concurrent edits. Workbench reads back a changed status or assignee. If the outcome is uncertain, **check Redmine before trying again**. Workbench never retries a write automatically. Copy any text you want to keep from the result before closing.

The next successful import refreshes the status and assignee in Obsidian. Comments and time entries stay in Redmine. Editing a Markdown file, running the timer or using a terminal never submits this form.

### Refresh saved issues

From Desk or Focus, click **Issues** or press **Ctrl+Shift+I** with terminal control released. The list opens from the local import. You can search it offline. Hover over the import age for the exact UTC time. The timer label shows the state of the optional systemd user timer. An active timer can still have a failed import, so check the last successful import time as well.

| Action | What happens |
| --- | --- |
| **Reload** or **F5** | Reread the local import and timer status. Use this after a background run. No request goes to Redmine. |
| **Preview sync** or **Ctrl+R** | Fetch updates for the saved project selection. Check the server, vault and list of new or changed Markdown files. The preview leaves the vault untouched. |
| **Cancel** or **Esc** during review | Return to your filtered list and discard the preview. |
| **Apply sync** | Save that preview and reload the list. If the files, settings or snapshot changed in the meantime, Workbench stops and asks for a fresh preview. |

![Reviewing one new issue, a changed summary and the index in a fictional vault](docs/images/saved-refresh.png)

Use **Redmine** in the main window for the first import or to change projects. The quick refresh uses the saved account and keeps personal notes separate. It never posts to Redmine or changes the timer.

### Optional background imports

After the first import, open **Redmine → Background sync** or press **Ctrl+B** from the Connection step. This reads the local timer state without contacting Redmine. Choose **Enable sync…** or **Disable sync…**, then confirm. Workbench checks the user timer again after the change. Disabling stops future imports. An import already in progress can finish.

If the command and units are missing, build and install them once from your checkout. The desktop can still import on demand without them.

```sh
cargo build --locked --release --manifest-path native/Cargo.toml --bin workbench-sync
install -Dm755 native/target/release/workbench-sync ~/.local/bin/workbench-sync
install -Dm644 -t ~/.config/systemd/user systemd/workbench-sync.service systemd/workbench-sync.timer
systemctl --user daemon-reload
~/.local/bin/workbench-sync projects
~/.local/bin/workbench-sync preview
~/.local/bin/workbench-sync status
```

Run `~/.local/bin/workbench-sync apply` to sync once. The [systemctl](https://man7.org/linux/man-pages/man1/systemctl.1.html) equivalent of **Enable now** is `systemctl --user enable --now workbench-sync.timer`. The timer runs in your user session while both desktop apps are closed, about five minutes after each completed run. Stop it with `systemctl --user disable --now workbench-sync.timer`.

## Check a change

```sh
cargo fmt --manifest-path native/Cargo.toml --check
cargo clippy --locked --manifest-path native/Cargo.toml -- -D warnings
cargo test --locked --manifest-path native/Cargo.toml

python3 -m venv .venv
.venv/bin/pip install playwright==1.58.0
.venv/bin/playwright install chromium firefox
python3 build-preview.py
.venv/bin/python check-preview.py chromium
.venv/bin/python check-preview.py firefox
```

For a manual test with Herdr 0.9.1, Bash, jq and a graphical session, build the desktop and start the isolated fixture.

```sh
cargo build --locked --manifest-path native/Cargo.toml
native/tests/herdr-fixture.sh native/target/debug/workbench-preview
```

Watch the counter advance and the note change to revision 2. Resize the window, leave control off, try typing in the terminal and close it. The fixture checks for unexpected input and size changes, verifies that the same process survived, then stops its temporary server. It uses a private temporary home directory.

The note editor test uses a temporary vault, Python 3, Xvfb, xauth and xdotool. It checks manual saves, external changes, recovery copies, discard, encoding and generated notes.

```sh
native/tests/note-edit.sh native/target/debug/workbench-preview
```

To check live control, use the private keyboard fixture. It runs a byte counter in place of a shell on a separate Xvfb display. It requires Herdr 0.9.1, Xvfb, xauth, xdotool and system Python 3.11+ with PyGObject and GTK 4. Set `WB_TEST_IDLE=1` to include the full 60-second timeout. Set `WB_TEST_TUI=1` to run alongside a private Herdr interface and verify both the text grid and restoration of pixel dimensions.

```sh
native/tests/herdr-control.sh native/target/debug/workbench-preview
```

Try the graph with three fictional projects, a local vault and one simulated blocked agent. This uses the same isolated Herdr fixture plus Python 3. Follow the printed steps to open Focus and change a link. Screenshots here use fictional data.

```sh
native/tests/map-fixture.sh native/target/debug/workbench-preview
```

To test launching a new tab, run the following from a Bash shell. This test uses a stand-in executable in a private Herdr session. It checks the folder, single launch, lack of input, original focus and survival of both processes.

```bash
test_bin=$(cargo test --locked --manifest-path native/Cargo.toml --bin workbench-preview \
    --no-run --message-format=json | jq -er 'select(.profile.test and .target.name=="workbench-preview") | .executable')
native/tests/herdr-launch.sh "$test_bin"
```

Run the shell integration checks with Bubblewrap, Xvfb, xauth, xdotool and system Python 3 with PyGObject and GTK 4. The tests use a separate virtual display and clipboard.

```sh
native/tests/shell-lab.sh native/target/debug/workbench-preview
WB_TEST_SCALE=2 native/tests/shell-lab.sh native/target/debug/workbench-preview
```

Check imports and all four manual actions with a fictional server and private vault. The tests replace curl only inside a network-isolated Bubblewrap namespace. The GUI tests use Python 3, Xvfb, xauth and xdotool. They cover review, cancellation, stale data, a timeout after sending and local refresh conflicts. The refresh and first-run fixtures also replace systemctl inside the namespace. The setup test checks failed sign-in, project filtering, credential changes, preview cancellation and timer opt-in and opt-out.

```sh
native/tests/redmine-sync.sh native/target/debug/workbench-sync
native/tests/redmine-actions.sh native/target/debug/workbench-preview
native/tests/saved-refresh.sh native/target/debug/workbench-preview native/target/debug/workbench-sync
native/tests/setup.sh native/target/debug/workbench-preview
```

The browser tests check keyboard control, the ring and tree, filtering, export, layout, reduced motion and unexpected HTTP requests. Keep test fixtures fictional. Please exclude API keys, terminal logs, machine identifiers and real notes from examples, screenshots and bug reports.

## Assets

The browser includes [IBM Plex Sans](https://github.com/IBM/plex) under the [SIL Open Font License](assets/OFL.txt). The Bosphorus wallpaper is an original SVG illustration. The desktop and browser previews are independent experiments. The product names describe the intended integrations.
