<p align="center">
  <img src="assets/icon/glassfinder-256.png" alt="Glass Finder icon" width="96">
</p>

# Glass Finder

Instant file search for Windows: type a few letters and every matching file on your drives shows up while you type. Glass Finder speaks the search syntax of [voidtools Everything](https://www.voidtools.com/) and will answer its command-line, IPC and HTTP interfaces, so existing tools keep working, with a modern glass-style interface on top.

> **Status: early development.** The search engine core is working and measured (see [What works today](#what-works-today)); the desktop app (search window) and the index service arrive with later milestones. Glass Finder is an independent project and is not affiliated with voidtools.

<!--
  Screenshots: replace the placeholder images in docs/images/ with real
  screenshots (PNG, about 1280x720) and update the file names below.
-->
<p align="center">
  <img src="docs/images/screenshot-main-window.svg" alt="Glass Finder main window (placeholder)" width="800">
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

1. installs what is missing to build Glass Finder, using winget: Git, Rust and the Microsoft C++ build tools (these ask for administrator rights once);
2. downloads the source to `%LOCALAPPDATA%\GlassFinder\src`, or uses the clone it runs from;
3. builds a release build;
4. copies the programs to `%LOCALAPPDATA%\Programs\GlassFinder` and adds that folder to your user `PATH`.

Open a new terminal afterwards so the `PATH` change applies.

- **Update:** run the same command again.
- **Uninstall:**

  ```powershell
  $env:GF_UNINSTALL = 1; irm https://raw.githubusercontent.com/greenjustice15-ai/Everything_2.0/main/scripts/install.ps1 | iex; Remove-Item Env:GF_UNINSTALL
  ```

  From a clone: `powershell -ExecutionPolicy Bypass -File .\scripts\install.ps1 -Uninstall`. Git, Rust and the build tools stay installed.

### Setup wizard

There is also a classic Windows setup, `GlassFinderSetup-<version>.exe`: welcome page, install for you only or for all users, folder choice, an optional `PATH` entry, and an uninstaller under Settings > Apps. It speaks English and German and follows Windows' light or dark mode. Build it from a clone (it installs [Inno Setup](https://jrsoftware.org/isinfo.php) for you if it is missing):

```powershell
powershell -ExecutionPolicy Bypass -File .\installer\build-installer.ps1
```

The setup is written to `target\installer\`. Silent install: `GlassFinderSetup-0.1.0.exe /VERYSILENT /CURRENTUSER /TASKS=addtopath`.

Double-clicking `gf.exe` shows a short explanation instead of a console window, because it is a command-line program.

Both ways install only the command-line client `gf` today, which does not search yet. They will install the desktop app and the service once these exist. A signed installer (MSI, NSIS) and a portable zip are planned for Phase 6.

## What works today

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
| 1 Core engine | Index, search, sorting, NTFS reading, service, saved index | In progress: workspace, entry store and query core done |
| 2 Desktop app | Tauri window with a plain results list | Planned |
| 3 Everything parity | Full syntax, functions, filters, options, `es.exe`-compatible CLI, IPC, HTTP and ETP servers | Planned |
| 4 Glass UI | Design system, dark and light themes | Planned |
| 5 Extras | Content search, preview pane, duplicates, disk usage, tags, command palette, remote access | Planned |
| 6 Release | Installers, portable zip, signed updates | Planned |

Details: [docs/PLAN.md](docs/PLAN.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Build from source (developers)

Requirements: Rust via [rustup](https://rustup.rs/) (the version is pinned in `rust-toolchain.toml` and installed automatically) and, on Windows, the Microsoft C++ build tools. Every crate also builds on Linux.

```powershell
cargo build --workspace
cargo test --workspace
```

Checks that CI runs:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
```

`cargo deny` needs a one-time `cargo install --locked cargo-deny`. More commands (long tests, measurements) are in [docs/PROGRESS.md](docs/PROGRESS.md).
