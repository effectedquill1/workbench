# Workbench

A Linux workspace for following a coding session, reading an issue and editing its Markdown note side by side.

**V3 is an offline prototype.** Six fictional issues connect three sample projects with Claude Code, Codex and Fish sessions. Input echoes locally. Workbench runs no commands, reads no credentials and has no connection to Herdr, Redmine or an Obsidian vault.

![Workbench native Desk showing a Redmine issue, a VTE terminal and an editable Markdown note](docs/images/native.png)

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

The native application implements Desk and Focus with GTK4, VTE and GtkSourceView 5. The animated map, floating terminal, usage chart, appearance controls, export and sync simulation are browser features.

Use a recent stable Rust toolchain with Rust 2024 edition support and the development packages for GTK 4.12 or newer, VTE for GTK4 and GtkSourceView 5. On Ubuntu 24.04 the native libraries can be installed with the following command.

```sh
sudo apt-get install build-essential pkg-config libgtk-4-dev libvte-2.91-gtk4-dev libgtksourceview-5-dev
```

From a Linux graphical session, run the native preview from the repository root.

```sh
cargo run --locked --manifest-path native/Cargo.toml
```

Keep the `assets` directory in place during compilation. The native app embeds the wallpaper at build time.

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

The browser tests check keyboard control, the ring and tree, filtering, export, layout, reduced motion and unexpected HTTP requests. Keep test fixtures fictional. Please exclude API keys, terminal logs, machine identifiers and real notes from examples, screenshots and bug reports.

## Assets

The browser includes [IBM Plex Sans](https://github.com/IBM/plex) under the [SIL Open Font License](assets/OFL.txt). The Bosphorus wallpaper is an original SVG illustration. The desktop and browser previews are independent experiments. The product names describe the intended integrations.
