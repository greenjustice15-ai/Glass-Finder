# Glass Finder: Milestone Plan

Draft, 2026-12-06. Order follows the brief's six phases. Each phase ends with tests, clippy, benchmarks, a results table in `docs/PROGRESS.md`, and a commit pushed to `main`.

## How to read the estimates

Estimates are **focused engineer-days**: the effort one experienced engineer would need. They are not calendar days, and they include tests and docs. The ranges are honest: the low end assumes few surprises, the high end covers the usual Windows edge cases. Confidence is highest for Phase 1 and lowest for Phase 5.

| Phase | Scope | Estimate | Confidence |
|---|---|---|---|
| 1 | Core engine | 15 to 22 days | medium-high |
| 2 | Tauri shell and plain results list | 6 to 9 days | medium-high |
| 3 | Full Everything parity | 40 to 60 days | medium |
| 4 | Glass UI and design system | 10 to 15 days | medium |
| 5 | Extra features | 30 to 45 days | low-medium |
| 6 | Hardening, installer, docs | 12 to 18 days | medium |
| **Total** | | **113 to 169 days** | |

Phase 3 is the largest because parity covers about 560 checklist items across search, UI, options, CLI, IPC and servers.

## Phase 1: Core engine (no UI)

| Milestone | Deliverable | Est. |
|---|---|---|
| M1.1 Workspace and CI | Cargo workspace with all crates as stubs; rustfmt, clippy `-D warnings`, `cargo-deny`; GitHub Actions: Linux job (platform-independent engine tests) and Windows job (full build and tests) | 1 |
| M1.2 Entry store | Columns, string pool, tombstones, tree (parents, lazy children, folder sizes); `testkit` synthetic tree generator (deterministic, 1M and 5M entries); EFU loader for test trees | 3 |
| M1.3 Query core v1 | Lexer, parser and evaluator for operators, quotes, groups, wildcards, path rules and the main modifiers (`case:`, `path:`, `file:`, `folder:`, `ww:`, `regex:`); parallel SIMD name scan; naive reference evaluator with proptest; refinement and cancellation | 4 |
| M1.4 Sorting and results | Rank columns, radix sort, delta merge; `ResultSet` and `get_rows(start, count)`; highlighting for visible rows | 2 |
| M1.5 NTFS and crawler sources | MFT FILE record and USN record parsers with fixtures; `DirectNtfs` source (when elevated); parallel `FindFirstFileExW` crawler | 4 |
| M1.6 Service | `GlassFinderService.exe`: pipe, mutual authentication, MFT streaming, USN following, install and uninstall switches | 4 |
| M1.7 Persistence | Snapshot save and load, per-volume USN checkpoints, replay on start, rescan fallback | 2 |
| M1.8 Benchmarks | criterion suite: build rate, bytes per entry, 10 query latencies (p50, p95, p99) on 1M and 5M, sort switch, cold start; `docs/BENCHMARKS.md` | 1 |

**Exit criteria**: indexes this PC's NTFS volumes through the service; the 10 benchmark queries run under 20 ms p95 on 2M synthetic entries; cold start under 1 s; index at most 100 bytes per entry on disk; all tests green.

**Needs you**: one UAC approval to install the development service for the live tests.

## Phase 2: Tauri shell and plain results list

| Milestone | Deliverable | Est. |
|---|---|---|
| M2.1 Shell | Tauri 2 app hosting the engine; React, Vite, TypeScript strict, Zustand, Tailwind; `search` and `get_rows` commands; `results_changed` and `index_status` events | 2 |
| M2.2 Results list | Fixed-height virtualizer with row-window cache; Name, Path, Size, Date Modified columns; click-to-sort; status bar counts | 2 |
| M2.3 Basics | Open, open path, copy full path; shell icons through `gficon://`; tray icon; one global hotkey; single instance | 2 |
| M2.4 Measurements | Keystroke-to-paint latency, scroll frame times, process memory with and without the WebView window | 1 |

**Exit criteria**: you can type and get live results from your real drives in a plain window, at 120 fps scrolling.

## Phase 3: Full Everything parity

| Milestone | Deliverable | Est. |
|---|---|---|
| M3.1 Full grammar | Every modifier, function and value syntax in PARITY section 1; property catalog generated from the ES headers | 7 |
| M3.2 Oracle | Test tool that drives the reference Everything over IPC; 500+ query corpus; committed golden files; name sort order decided (D-018) | 4 |
| M3.3 Search features | Filters and macros, bookmarks, search and run history, highlighting, Advanced Search dialog | 4 |
| M3.4 Results view | All columns, sorts (secondary, tertiary, folders first), details and thumbnail views, selection, status bar, editable keyboard shortcuts | 5 |
| M3.5 File actions | Open variants, clipboard as real files, drag out, rename, multi-rename, Advanced Rename/Copy/Move, Recycle Bin and permanent delete, Explorer context menu, properties, undo | 5 |
| M3.6 Options | Every Options page from PARITY section 6, working and plainly styled; INI storage; import/export | 5 |
| M3.7 Indexing options | FAT, network and folder indexes with change monitoring and schedules; exclusions; file lists and File List Editor; recent changes; index journal; property indexing | 6 |
| M3.8 CLI | `gf.exe` with every es.exe switch, exit codes and export formats; Glass Finder pipe | 4 |
| M3.9 IPC | Everything IPC v1/v2 window, IPC v3 pipe, coexistence detection; tested with the voidtools SDK DLL as a real client | 4 |
| M3.10 Servers | HTTP and ETP/FTP servers byte-compatible with PARITY sections 10 and 11 | 4 |
| M3.11 Windows integration | Startup, service management, folder context menu, `gf:` protocol, EFU association, instances, every command-line switch | 4 |

**Exit criteria**: every PARITY item is `[x]` or recorded as N/A with a reason; the oracle corpus passes; Flow Launcher (or another SDK client) works against Glass Finder.

## Phase 4: Glass UI and design system

| Milestone | Deliverable | Est. |
|---|---|---|
| M4.1 Tokens and primitives | CSS variables (layers, glass, borders, glints, shadows, radii, accent, text), buttons, pills, toggles, sliders, menus, dialogs, tabs, toasts, empty states | 3 |
| M4.2 Window chrome | Frameless window, title bar, Mica/Acrylic with fallback, snap layouts, rounded corners | 2 |
| M4.3 Main layout | Floating search pill with match badge and option chips, filter segmented control, glass results list and header, status strip with index ring, bottom pill toolbar | 4 |
| M4.4 Modes | Comfortable, compact and classic table densities; light theme; accent picker; reduce transparency; high contrast; reduced motion | 2 |
| M4.5 Design route and tests | Hidden design-system page in dark and light; screenshot tests per component; accessibility pass (labels, focus, keyboard) | 2 |

**Exit criteria**: the app matches the reference image's look, and scrolling and typing stay within the Phase 2 numbers.

## Phase 5: Extra features

| Milestone | Deliverable | Est. |
|---|---|---|
| M5.1 Content index | Extractors, tantivy index, throttled background worker, `content:` integration with snippets and line numbers, optional OCR | 8 |
| M5.2 Preview pane | Images, video, audio, PDF, text and code with highlighting, Markdown, archives, fonts, SVG; Space quick look; arrow keys follow | 6 |
| M5.3 Duplicates | Staged pipeline, group view, keep rules, Recycle Bin, hard-link option, undo log | 4 |
| M5.4 Disk usage | Treemap and sunburst from the index, drill-down, colour modes, largest, oldest-large and recently-grown lists | 4 |
| M5.5 Tags | SQLite tag store, colours, `gftag:`, drag onto tag, smart collections, optional ADS mirroring | 3 |
| M5.6 Palette and actions | Ctrl+K palette over everything, action system, batch rename with preview, user actions | 5 |
| M5.7 Remote access | HTTPS REST and WebSocket API, tokens, allow-lists, rate limits, mDNS, remote web client | 5 |
| M5.8 Natural language | Optional local-model adapter with query confirmation | 1 |

## Phase 6: Hardening and release

| Milestone | Deliverable | Est. |
|---|---|---|
| M6.1 Security | Fuzzing campaign (parser, IPC, HTTP, ETP, MFT parser), ACL tests, path traversal tests, review of the service surface | 4 |
| M6.2 Packaging | NSIS and MSI (per-user and per-machine), portable zip, service install and uninstall, signed auto-update channel, clean uninstall, code-signing hooks | 5 |
| M6.3 Performance | Profiling pass, regression gate in CI, final `docs/BENCHMARKS.md` | 2 |
| M6.4 Docs | README with demo GIFs, `SYNTAX.md`, `DESIGN.md`, `API.md`, finished `PARITY.md` | 3 |

## Checkpoints where I need you

| When | What |
|---|---|
| Phase 1, M1.6 | Approve a UAC prompt to install the development service |
| Phase 3, M3.2 | Approve running the reference Everything copy (portable, separate instance, its own settings folder) to generate golden results |
| Phase 3, M3.9 | Confirm which SDK clients you use (Flow Launcher, PowerToys Run, Listary...) so they get tested |
| Phase 6, M6.2 | A code-signing certificate if you want signed releases (optional) |
