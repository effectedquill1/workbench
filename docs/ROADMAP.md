# Workbench roadmap

Workbench is an experimental Linux workspace. The goal is to put a Redmine issue, its live terminal session and a Markdown note side by side. The native app uses Rust, GTK4, VTE and GtkSourceView. Terminal sessions belong to the Herdr TUI, notes live in an Obsidian vault and Redmine stays the source of truth for issue fields.

## Principles

- **Herdr owns processes.** Closing Workbench detaches. It never stops a session.
- **Observe by default.** A terminal accepts keys only after an explicit Take control, for one verified target. Release, Shift+Esc, focus loss, a view or target change, a disconnect or 60 seconds without user input all revoke it. Keys typed outside control are dropped, never queued.
- **Nothing is answered for you.** "Needs you" is a navigation aid. Workbench never approves a prompt or sends input on its own.
- **Confirm each Redmine change.** The importer and timer use GET requests only. The desktop can send a single reviewed change after you confirm it.
- **Your notes stay yours.** The importer owns generated summaries. Personal notes stay in a separate folder. Note contents reach an agent only when you choose to send them.
- **Offline is a normal state.** Every view shows the age of its data and keeps the last good copy.

## Status

**Phase 11 is ready to try.** [Connect your Redmine account and Obsidian vault](../README.md#bring-redmine-issues-into-obsidian) from the desktop. [Check the last import and refresh saved issues](../README.md#refresh-saved-issues) without reopening the connection settings. [Review and send a Redmine update](../README.md#update-a-redmine-issue) from an imported summary or its linked note. The [desktop observer](../README.md#observe-a-local-session) can [start tools and reconnect to live agents](../README.md#start-and-reconnect-tools) in Herdr. Open a terminal read-only and [take control](../README.md#type-in-a-live-terminal) to type in it. [Edit personal notes](../README.md#edit-personal-notes) in Workbench or Obsidian. The [shell lab](../README.md#try-the-shell-lab) supports controlled typing in its own disposable Bash. The [Redmine importer](../README.md#bring-redmine-issues-into-obsidian) writes selected issue summaries into Obsidian and provides an optional systemd user timer. The [Agent map](../README.md#explore-the-live-agent-map) connects live Herdr panes to saved issues and generated notes. The default sample and the browser still use fictional data.

| Simulated in V3 | Becomes real in |
| --- | --- |
| Sample terminal screens and local echo after Take control | Phase 2 (observe), Phase 3 (disposable Bash), Phase 7 (live Herdr) |
| Editable notes held in memory | Phase 2 (read), Phase 4 (generated summaries), Phase 8 (personal editing) |
| Issue list, Redmine summary and sync preview | Phase 4 |
| Agent states including Working, Needs you and Idle | Phase 2 (Herdr status), Phase 5 (lifecycle) |
| Ring and tree agent map, project lanes | Phase 6 |
| Usage and cost views | Optional, once a reliable usage source exists |

## Phases

### 1 · V3 offline prototypes

Native glass desk with Desk and Focus views, plus browser prototypes of the map, usage and sync views.

- The native terminal is opaque, with tinted side panels. In the browser, a dark glass terminal has a solid background option under Appearance.
- Switching views revokes control. V3 sends no resize event to Herdr. From Phase 2, observers scroll or fit the existing grid.
- Unit tests verify that the input filter drops escape sequences and that Enter never executes commands.
- No network requests and no child processes. The only writes are downloads you request from the browser prototype.

### 2 · Live read-only observation

Follow one Herdr pane in VTE and watch one chosen Markdown file. Run with `--observe` or use **Observe live** from the sample. The native app polls plain visible text from Herdr 0.9.1 and checks the selected terminal identity before and after reading the screen.

- Viewing sends no keys and no resize. Closing the window leaves the process running.
- Inventory and agent state are read separately from terminal bytes. The client is built against the API schema of the installed Herdr release, kept in the repository.
- Editing the file in Obsidian refreshes the view.
- **Offline and errors** — if Herdr stops, the pane shows Disconnected, keeps its last frame, marks it stale and retries without stealing focus. A missing note shows an error and keeps the last good copy if available.

### 3 · Controlled typing in a test shell

The shell lab routes input to its own private PTY. This phase avoided pane-based input because Herdr can reuse pane IDs. Phase 7 uses a separate control stream bound to a terminal ID.

- The Linux smoke test covers Turkish text, single-line paste, GTK Unicode composition, resize, focus changes, disconnect, release and reconnect. Xvfb covers 1× and 2× scaling. Physical displays and external input method engines still need hands-on testing.
- A disconnect revokes control. Reconnecting returns to observe and never resends earlier keys.
- Terminal contents, keys and prompts are never logged.

### 4 · Redmine import and vault files

The desktop and a separate Rust command read selected Redmine projects and write Markdown. The observer can open saved issues offline. An optional systemd user timer runs it on a configurable interval, five minutes by default, with Workbench and Obsidian closed.

- **Scope** — only the project IDs you select, preferably using a dedicated read-only account. The credential sits in a protected store outside the repository and the vault.
- **Fields** — a minimal, documented set. No attachments in the first version.
- **Files** — generated summaries go under `Generated/`, owned by the sync. Personal notes go under `Notes/`, owned by you. Paths use numeric IDs so renames never break links. Front matter carries title, project, status, assignee, due date and last update, so Obsidian Bases can list open, closed, assigned and overdue issues. Readable names live in a generated index.
- **Writes** — preview before writing, replace files atomically, publish the index last. A second identical import writes zero vault files. Private sync state records the check time. Local edits to generated files are flagged, never overwritten silently.
- **Incremental sync** — fetch issues changed since the last success, plus a periodic full check that catches moved, closed or newly hidden issues.
- **Offline and errors** — if Redmine is unreachable, TLS fails or the credential is rejected, stop without falling back to an insecure connection. Keep the last good snapshot and show its age. The importer fetches all pages before publication and publishes the index last. Older summaries remain on disk when a project is deselected or access is lost. The timer and the app report the same last-success time.

### 5 · Agent lifecycle and activity

Start Claude Code, Codex, Fish, Gemini, Antigravity or OpenCode in a new background tab of an existing Herdr workspace. The observer follows the verified terminal. Closing Workbench leaves it running.

- **Needs you** filters to blocked agents. Working, Idle, Done and Unknown follow Herdr's reports. A disconnected session clears the attention count and marks its panes Disconnected.
- **Reconnect** retains the terminal identity. A replacement requires an explicit selection.
- A launch sends no prompt or approval. It uses a fixed executable and a separate working directory. Workbench never retries a launch after a missing or ambiguous reply.

### 6 · Live project, issue, agent and note graph

The animated ring and tree use the selected projects and issues in the last successful Redmine import. Link a pane explicitly. Links persist locally and are scoped to the server, vault, session, pane and terminal.

- A project opens its branches. Choosing an issue, agent or note opens the matching pair in read-only Focus. Unlinked items open independently.
- Opening a saved pair rechecks the issue and link. A disconnected terminal keeps its identity. A reused pane ID cannot inherit the old link.
- **Ctrl+M** opens the map, **Ctrl+K** searches the list and **Ctrl+Shift+A** reaches Agent activity. Changes in agent activity reorder the attention list while branch positions stay stable.
- A private [graph fixture](../native/tests/map-fixture.sh) exercises the workflow with fictional projects and a temporary Herdr session.

### 7 · Live terminal control

**Take control** in Desk or Focus attaches to the selected Herdr terminal. Input stays off until Workbench verifies its identity, measures its existing grid and receives a full screen. The active pane has an amber border and a **Release** button.

- Type, compose text, copy a selection or paste a single line. Press Enter separately. Pending clipboard reads and composition end with the current grant.
- Workbench filters terminal redraws, checks the stream sequence and keeps the cursor in view. It declines a busy terminal and sends no resize requests.
- The [private control test](../native/tests/herdr-control.sh) checks delivery, busy refusal, release, focus and map changes, clipboard handling, Unicode input, disconnects, reconnection and process survival. An optional timed run checks idle release.

### 8 · Personal notes and conflict recovery

Edit a chosen local Markdown file, or open **My note** from a generated issue. The personal draft points back to the summary with a wikilink. A save creates or updates its file under `Notes/Redmine/`. Generated summaries remain read-only even when opened from the file chooser.

- Workbench watches for external changes. An unsaved draft stays in the editor until you save it, save a separate copy or confirm that you want to discard it.
- Switching from a terminal to a note releases terminal input. Choosing a different note from the map, switching between paired notes and closing the observer all check for unsaved changes.
- The [private editor test](../native/tests/note-edit.sh) exercises manual saves, reloads, conflicts, copies and generated-file protection on a temporary vault.

### 9 · Confirmed Redmine updates

Open **Update issue** in the observer to post a comment, change status, assign an issue or log time. Each review shows the live issue, server, account and exact change. The form never reads your draft or terminal output.

- The saved import identifies the issue. Workbench checks the account, issue version and choices again before submitting a single request. It verifies status and assignment changes with a fresh read.
- A failed or uncertain update leaves the reviewed text available to copy. Nothing is queued for later delivery.
- The [offline GTK test](../native/tests/redmine-actions.sh) checks all four requests, cancellation, a concurrent edit and delivery uncertainty against a fictional server.

### 10 · Saved issue refresh

The **Issues** picker shows the age of the local import and the optional user timer state. Reload the list offline with **F5**. **Preview sync** checks the saved projects and lists the generated Markdown files that would change. **Apply sync** publishes that preview and keeps the search filter.

- Local edits and newer imports invalidate the preview. A background refresh with unchanged Markdown still protects the newer snapshot.
- The [isolated refresh test](../native/tests/saved-refresh.sh) checks offline browsing, the timer indicator, preview cancellation, confirmed apply and conflict handling.

### 11 · Guided setup and optional scheduling

**Redmine** walks through connection, project selection, review and background sync. New keys are saved only after the server verifies the account and returns accessible projects. Project search accepts words or exact IDs. Preview and apply check that the verified credential is still in use.

- Choosing **Finish** leaves the existing schedule unchanged. The user can enable or disable an installed timer from a separate confirmation screen. Workbench reads back the result.
- The [isolated setup test](../native/tests/setup.sh) runs against a temporary vault, fictional HTTPS responses and a simulated systemd user manager. It covers rejected credentials, changes during review, import and both timer actions.

## Not planned

- Answering agent prompts or approvals on your behalf.
- Writing to Redmine without an explicit confirmation for each change.
- Storing credentials, terminal contents or private notes in this repository.
