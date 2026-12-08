<p align="center">
  <img src="assets/icon/glassfinder-256.png" alt="Glass Finder icon" width="96">
</p>

# Glass Finder

Instant file search for Windows: type a few letters and every matching file on your drives shows up while you type. Glass Finder speaks the search syntax of [voidtools Everything](https://www.voidtools.com/) and will answer its command-line, IPC and HTTP interfaces, so existing tools keep working, with a modern glass-style interface on top.

> **Status: early development.** The search window works: it indexes your local drives and finds files while you type (see [What works today](#what-works-today)). It saves its index and starts from it in under a second. The index service, live updates and the glass design arrive with later milestones. Glass Finder is an independent project and is not affiliated with voidtools.

<!--
  Screenshots: replace the remaining placeholder images in docs/images/ with
  real screenshots (PNG, about 1280x720) and update the file names below.
-->
<p align="center">
  <img src="docs/images/screenshot-main-window.png" alt="Glass Finder main window: the search windows\system32\ *.exe lists 881 programs with name, path, size and date modified" width="800"><br>
  <sub>The search window (real screenshot, 1.3 million files on C:)</sub>
</p>

<p align="center">
  <img src="docs/images/screenshot-search-syntax.svg" alt="Search syntax and results (placeholder)" width="395">
  <img src="docs/images/screenshot-glass-ui.svg" alt="Glass UI in dark and light (placeholder)" width="395">
</p>

<p align="center">
  <img src="docs/images/screenshot-setup.png" alt="Glass Finder setup wizard, welcome page" width="600"><br>
  <sub>The setup wizard (real screenshot, dark mode)</sub>
</p>

## Install

One command in PowerShell (Windows 10 or 11, x64):

```powershell
irm https://raw.githubusercontent.com/greenjustice15-ai/Everything_2.0/main/scripts/install.ps1 | iex
```

While the repository is private, that address needs a sign-in, so clone first instead (Git signs you in to GitHub):

```powershell
git clone https://github.com/greenjustice15-ai/Everything_2.0.git; powershell -ExecutionPolicy Bypass -File .\Everything_2.0\scripts\install.ps1
```

The [install script](scripts/install.ps1):

1. installs what is missing to build Glass Finder, using winget: Git, Rust, Node.js and the Microsoft C++ build tools (these ask for administrator rights once);
2. downloads the source to `%LOCALAPPDATA%\GlassFinder\src`, or uses the clone it runs from;
3. builds the user interface and a release build of the desktop app `GlassFinder.exe` and the command-line client `gf.exe`;
4. copies them to `%LOCALAPPDATA%\Programs\GlassFinder`, adds **Glass Finder** to your Start menu and adds that folder to your user `PATH`.

Then start **Glass Finder** from the Start menu. Open a new terminal for the `PATH` change to apply.

- **Update:** run the same command again.
- **Uninstall:**

  ```powershell
  $env:GF_UNINSTALL = 1; irm https://raw.githubusercontent.com/greenjustice15-ai/Everything_2.0/main/scripts/install.ps1 | iex; Remove-Item Env:GF_UNINSTALL
  ```

  From a clone: `powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 -Uninstall`. Git, Rust and the build tools stay installed.

### Setup wizard

There is also a classic Windows setup, `GlassFinderSetup-<version>.exe`: welcome page, install for you only or for all users, folder choice, a Start menu shortcut (and optionally one on the desktop), an option to start Glass Finder with Windows (in the notification area), an optional `PATH` entry for `gf`, and an uninstaller under Settings > Apps. It speaks English and German and follows Windows' light or dark mode. It needs the Microsoft Edge WebView2 Runtime, which Windows 10 and 11 normally include. Build it from a clone (it installs [Inno Setup](https://jrsoftware.org/isinfo.php) and Node.js for you if they are missing):

```powershell
powershell -ExecutionPolicy Bypass -File .\installer\build-installer.ps1
```

The setup is written to `target\installer\`. Silent install: `GlassFinderSetup-0.1.0.exe /VERYSILENT /CURRENTUSER /TASKS=startup,addtopath`.

Both ways install the desktop app and the command-line client `gf`, which does not search yet. Double-clicking `gf.exe` shows a short explanation instead of a console window, because it is a command-line program. A signed installer (MSI, NSIS) and a portable zip are planned for Phase 6.

## Using Glass Finder

Start it from the Start menu. It indexes your local fixed drives (about 10 s for 1.3 million files when Windows has the folders cached, longer right after a restart; you can search while it runs) and then lists every file. Type to filter; the list updates with every key.

| Key or action | Does |
|---|---|
| Typing | Search ([syntax](#search-syntax-at-a-glance)) |
| ↑ ↓, Page Up/Down, Ctrl+Home/End | Move the selection |
| Enter, double-click | Open the file or folder |
| Ctrl+Enter | Open the folder that holds it, with the item selected |
| Ctrl+Shift+C | Copy the full path |
| Right-click | Open, Open Path, Copy Full Path, Copy Name |
| Click a column header | Sort by it; click again to reverse |
| Ctrl+I, Ctrl+B, Ctrl+U, Ctrl+M | Match Case, Whole Word, Path, Diacritics (also the buttons next to the search box) |
| Esc | Clear the search; with an empty search, hide the window |
| Ctrl+Alt+Space (anywhere) | Show or hide the window |

Closing the window keeps Glass Finder running in the notification area, ready for the hotkey. Its menu there has **Show**, **Rebuild index** and **Exit**. Starting it a second time brings the running window to the front.

Glass Finder saves its index (in `%LOCALAPPDATA%\GlassFinder\Default`) after every indexing run. The next start shows the saved index at once and reads the drives again in the background; the status bar says so until the fresh index replaces it. Between runs the index does not follow changes yet: use **Rebuild index** to pick them up. The index service (fast NTFS reading, live updates) comes with Phase 1's remaining milestones.

## What works today

The desktop app (`src-tauri`, `ui`):

- `GlassFinder.exe`, a Tauri 2 window with a React interface: search box, results list with Name, Path, Size and Date Modified, sorting, status bar, tray icon, global hotkey, single instance;
- a parallel folder crawler over the local fixed drives, searchable while it runs;
- measured on this developer's PC (1.3 million files on C:, 60 Hz display): **23 ms** median from a keystroke to the results on screen (p95 34 ms), scrolling at full frame rate, about 125 MB of memory for the app process (WebView2 adds its own processes). Details in [docs/PROGRESS.md](docs/PROGRESS.md).

The search engine (`crates/engine`):

- an in-memory index that holds about 45 bytes per file;
- Everything's search syntax, v1: AND by space, `|` for OR, `!` for NOT, `< >` groups, quotes, wildcards `*`, `?` and `**`, path terms with `\`, drive terms such as `d:`, and the modifiers `case:`, `diacritics:`, `ww:`, `path:`, `whole:`, `startwith:`, `endwith:`, `regex:`, `wildcards:`, `file:` and `folder:`;
- a parallel search over all cores that narrows the previous results as you keep typing and can be cancelled at any moment.

Measured on a synthetic tree of 2 million files (release build, 12 threads):

| Search | Example | Typical time (p95) |
|---|---|---|
| Substring | `controller` | 4 ms |
| Several terms | `report final pdf` | 5 ms |
| OR / NOT | `invoice\|budget`, `photo !jpg` | 4–7 ms |
| Wildcard | `*.mp3` | 4 ms |
| Path | `\src\main` | 9 ms |
| Regular expression | `regex:^report.*\.pdf$` | 23 ms |
| Next keystroke (refining) | `repo` → `repor` | 1 ms |

Run the measurement yourself from a clone:

```powershell
cargo run --release -p gf-engine --example query_measure -- 2000000
```

More numbers and how they were taken: [docs/PROGRESS.md](docs/PROGRESS.md).

## Search syntax at a glance

| Type | Finds |
|---|---|
| `report pdf` | names containing both `report` and `pdf` |
| `jpg \| png` | either |
| `!tmp` | names without `tmp` |
| `*.mp3` | names ending in `.mp3` |
| `\downloads\` | everything inside a folder named `downloads` |
| `d: invoice` | `invoice` on drive D: |
| `"new folder"` | names containing `new folder`, space included |
| `case:README` | exact case |
| `file:config` / `folder:src` | only files / only folders |
| `regex:^IMG_\d+` | a regular expression |

The full list, with what is done and what is planned: [docs/PARITY.md](docs/PARITY.md).

## Roadmap

| Phase | What it brings | State |
|---|---|---|
| 1 Core engine | Index, search, sorting, NTFS reading, service, saved index | In progress: workspace, entry store, query core, folder crawler, basic sorting and the saved index done |
| 2 Desktop app | Tauri window with a plain results list | Mostly done (brought forward): search window, results list, tray, hotkey, installer; shell icons and a few measurements open |
| 3 Everything parity | Full syntax, functions, filters, options, `es.exe`-compatible CLI, IPC, HTTP and ETP servers | Planned |
| 4 Glass UI | Design system, dark and light themes | Planned |
| 5 Extras | Content search, preview pane, duplicates, disk usage, tags, command palette, remote access | Planned |
| 6 Release | Installers, portable zip, signed updates | Planned |

Details: [docs/PLAN.md](docs/PLAN.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Build from source (developers)

Requirements: Rust via [rustup](https://rustup.rs/) (the version is pinned in `rust-toolchain.toml` and installed automatically), Node.js for the UI and, on Windows, the Microsoft C++ build tools and the WebView2 Runtime. Every crate also builds on Linux (the desktop app itself runs on Windows only).

```powershell
cargo build --workspace
cargo test --workspace
```

The desktop app during development: run the UI's dev server, then the debug build, which loads the UI from it and reloads on every change:

```powershell
npm --prefix ui install; npm --prefix ui run dev
```

```powershell
cargo run -p glass-finder
```

A release build with the UI embedded: `npm --prefix ui run build`, then `cargo build --release -p glass-finder --features custom-protocol` (gives `target\release\GlassFinder.exe`). UI checks: `npm --prefix ui run typecheck` and `npm --prefix ui test`.

Checks that CI runs:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
```

`cargo deny` needs a one-time `cargo install --locked cargo-deny`. More commands (long tests, measurements) are in [docs/PROGRESS.md](docs/PROGRESS.md).
