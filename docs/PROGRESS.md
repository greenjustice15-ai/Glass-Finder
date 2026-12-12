# Glass Finder: Progress

Status of the milestones in [PLAN.md](PLAN.md). Each milestone updates its row in the phase table and adds a section with what was built, the commands that were run and their results.

## Workspace

How the Rust workspace is set up (M1.1). Later milestones keep this section current.

### Layout

| Path | Package | Targets | Responsibility |
|---|---|---|---|
| `crates/engine` | `gf-engine` | lib | Index store, sources, watchers, query pipeline, sorting, results, EFU, history |
| `crates/protocol` | `gf-protocol` | lib | Wire types shared by the app, the service and `gf.exe` |
| `crates/service` | `gf-service` | lib, bin `GlassFinderService` | Privileged service: MFT and USN reading, metadata streaming |
| `crates/ipc-server` | `gf-ipc-server` | lib | Everything IPC v1/v2 window, IPC v3 pipe, Glass Finder pipe |
| `crates/servers` | `gf-servers` | lib | HTTP, ETP/FTP, remote API, natural-language adapter |
| `crates/content` | `gf-content` | lib | Text extractors and the tantivy content index |
| `crates/analyzers` | `gf-analyzers` | lib | Duplicates, disk usage, tags |
| `crates/testkit` | `gf-testkit` | lib | Synthetic trees, golden files, Everything oracle client (tests only) |
| `crates/build` | `gf-build` | lib | Build-script helper: icon, version information and manifest for the Windows executables |
| `crates/winapp` | `gf-winapp` | lib | Windows desktop helpers shared by the executables (message box when started from Explorer) |
| `cli` | `gf-cli` | lib, bin `gf` | es.exe-compatible command-line client |
| `src-tauri` | `glass-finder` | lib, bin `GlassFinder` | The desktop app: Tauri 2 shell hosting the engine (Phase 2) |
| `ui` | npm `glass-finder-ui` | Vite app | The React UI shown by the desktop app (not a Cargo member) |

- Packages are named `gf-<crate>`, so library paths are `gf_engine`, `gf_protocol` and so on.
- The two binaries are thin `main.rs` files over their library. Logic stays testable in the library, and `pub` library items never trip dead-code warnings on Linux (see the platform policy below).
- `src-tauri` joined the workspace in Phase 2. Tauri and its plugins are `cfg(windows)` dependencies, so on Linux the crate builds only its platform-independent `core` (and a `main` that exits with an error); `tauri-build` runs only for Windows targets.
- Each crate's responsibility is written out in its crate-level doc comment.

### Commands

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

- `rust-toolchain.toml` pins Rust 1.100 (minimal profile plus rustfmt and clippy). rustup installs it on first use, or run `rustup toolchain install` inside the repository. Bump it together with `rust-version` in `Cargo.toml`.
- `cargo deny` needs a one-time `cargo install --locked cargo-deny`.
- `scripts/install.ps1` builds and installs Glass Finder with one command (README, "Install"): prerequisites through winget, source in `%LOCALAPPDATA%\GlassFinder\src` or the clone it runs from, programs in `%LOCALAPPDATA%\Programs\GlassFinder` on the user PATH; `-Uninstall` restores the PATH exactly. Tested 2026-12-08 under Windows PowerShell 5.1 and PowerShell 7 (clone and `irm | iex` forms, install, update, uninstall); the winget installs of missing prerequisites were not exercised (all were present).
- `installer/build-installer.ps1` builds the setup wizard `target\installer\GlassFinderSetup-<version>.exe` with Inno Setup 6.7 (installed per user through winget when missing): welcome page, per-user or all-users install, folder choice, optional PATH entry, uninstaller under Settings > Apps, English and German, light and dark mode. Interim until the signed MSI/NSIS packages of M6.2. Tested 2026-12-08: the wizard pages, and a silent install and uninstall (`/VERYSILENT /CURRENTUSER /TASKS=addtopath`) that left the user PATH byte-identical.
- Phase 2 (2026-12-08): both now build the UI and `GlassFinder.exe` and install it with a Start menu shortcut; the setup adds an optional desktop shortcut, the "start with Windows" task (`startup`: Run key of the install mode, `GlassFinder.exe --startup`), a WebView2 check and a launch box; `install.ps1` closes a running app before replacing it. Node.js is installed through winget when npm is missing. See "Phase 2" below for what was and was not tested.
- The executables carry the Glass Finder icon, version information and a manifest (`gf-build` in each `build.rs`; needs the Windows SDK's `rc.exe`, part of the C++ build tools). Started by a double-click in Explorer, `gf.exe` and `GlassFinderService.exe` show a message box that explains what they are (`gf-winapp`) instead of a console window that closes at once. The icon's source is `assets/icon/glassfinder.svg`; `assets/icon/build-icon.ps1` renders the `.ico` and `.png` with headless Edge.
- In a new shell without `cargo` on `PATH`, prepend `%USERPROFILE%\.cargo\bin`.
- The default test run stays well under a minute (M1.2: about 3 s of test time after the build; M1.3: about 25 s, mostly the query tests' cross-checks against the naive evaluator in debug builds). Slow checks are `#[ignore]`d or examples, run in release:

```powershell
cargo test -p gf-engine --release --test synth_roundtrip -- --ignored
cargo test -p gf-testkit --release -- --ignored --nocapture synth_report
cargo run --release -p gf-engine --example store_measure
cargo run --release -p gf-engine --example query_measure
cargo run --release -p gf-engine --example crawl_measure -- C:\
cargo run --release -p gf-engine --example ntfs_measure -- C: --compare   # elevated terminal only
cargo run --release -p gf-service --example service_probe -- C: --follow=30   # needs the installed service
```

- The UI (Phase 2): `npm --prefix ui ci`, then `npm --prefix ui run typecheck`, `npm --prefix ui test` (vitest) and `npm --prefix ui run build` (writes `ui/dist`). A release `GlassFinder.exe` embeds `ui/dist`: `cargo build --release -p glass-finder --features custom-protocol`. Without the feature (debug, clippy, tests) the window loads the Vite dev server at `http://localhost:1420` (`npm --prefix ui run dev`), so the Rust checks never need a UI build.
- The app's benchmark: `GlassFinder.exe --benchmark=<file.json> [--linger=<s>]` (Phase 2 below). No other instance may be running (single instance).

- Tests that need `gf-testkit` live in `crates/engine/tests/` (integration tests), never in `gf-engine`'s unit tests. `gf-testkit` does not depend on `gf-engine`, so there is no dependency cycle and no second copy of the engine types.
- proptest writes failing cases to `*.proptest-regressions` files next to the test; they are committed, so a found failure is replayed on every run.

### Platform policy

**Decision: every crate builds on Linux**, including the Windows-only `service`, `ipc-server` and `cli`. Win32 code lives in modules behind `#[cfg(windows)]`, Windows-only dependencies go under `[target.'cfg(windows)'.dependencies]`, and a binary's `main` gets a `#[cfg(not(windows))]` variant that exits with an error.

- Why: the Linux job runs the same `--workspace` commands as the Windows job, with no exclusion list to keep in sync, and portable logic inside the Windows-only crates (IPC reply layouts, es.exe switch parsing, export formats, pipe framing) is linted and tested on the cheaper runner.
- What it asks of later milestones: code used only by `cfg(windows)` code must itself be `cfg(windows)` (or `pub` in a library), or clippy on Linux fails on dead code.
- Check it locally without Linux: `rustup target add x86_64-unknown-linux-gnu` once, then `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings`. This works as long as no dependency compiles C code for the target.
- Rejected alternative: excluding the Windows-only crates from the Linux job. It needs no gating, but their portable code would then only be tested on Windows minutes.

### Lints

- `[workspace.lints]` sets `unsafe_code = "deny"` and `clippy::undocumented_unsafe_blocks = "deny"`. Every member has `[lints] workspace = true`, and CI runs clippy with `-D warnings`.
- Cargo cannot merge a member's own `[lints]` table with the workspace one. A crate that needs `unsafe` for Win32 FFI therefore keeps `workspace = true` and relaxes the lint in source, on the smallest scope that works: `#[allow(unsafe_code, reason = "Win32 FFI")]` on its FFI module. A source-level `allow` overrides the workspace `deny` (checked with a scratch workspace on Rust 1.100: with the `allow`, clippy then fails only on an `unsafe` block without a `// SAFETY:` comment).
- Because `undocumented_unsafe_blocks` is on for the whole workspace, every `unsafe` block in such a module needs a `// SAFETY:` comment.

### Dependencies

- Each dependency is declared once in `[workspace.dependencies]` and inherited with `name.workspace = true`. cargo-deny (`[bans.workspace-dependencies]`) fails when two members declare the same crate separately or when an entry is unused.
- Internal crates are declared there too, for example `gf-engine = { path = "crates/engine" }`, in the same change as their first user: Cargo 1.100 warns about unused entries, which is why the stubs declare none.
- Allowed licences (`deny.toml`): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, MPL-2.0. A crate offering a choice (`MIT OR Apache-2.0`) passes when one option is listed. Adding a licence is a deliberate change with a reason. Workspace crates are private and exempt.
- Duplicate versions are warnings. crates.io is the only allowed source.
- Current entries (M1.3): runtime dependencies of `gf-engine`: `memchr` 2.8 (SIMD byte and substring search), `rayon` 1.12 (parallel evaluation), `regex` 1.13 (`regex:` terms), `unicode-normalization` 0.1.26 (canonical decompositions for diacritic folding). Dev-dependencies (M1.2): `gf-testkit` (path) and `proptest` 1.12 with `default-features = false, features = ["std"]` (no fork or timeout support, so no `tempfile`/`rusty-fork`). Both are dev-dependencies of `gf-engine`.
- Phase 2 entries: `gf-engine` (path; used by `glass-finder`), `serde` 1.0.229 with `derive` (command and event types), `serde_json` 1.0.157 (the benchmark report; a dev-dependency for tests), and, Windows-only in `glass-finder`, `tauri` 2.13 with `tray-icon`, `tauri-plugin-global-shortcut` 2.4 and `tauri-plugin-single-instance` 2.5; `tauri-build` 2.8 as its build dependency. Tauri 3 exists only as alphas. `gf-winapp` gained `windows-sys` features for drives, COM, the shell and process memory.
- M1.7 entry: `twox-hash` 2.1.5 (MIT) with `default-features = false, features = ["std", "xxhash3_64"]` for the snapshot checksums (XXH3-64, as ARCHITECTURE 3.5 names). `xxhash-rust` was not taken because its licence (BSL-1.0) is not on the allow list.
- M3.1a entry: `jiff` 1.1 (MIT or Unlicense) for time zones and the system clock in date values; Tauri already pulled it in, so the lock file gained no new crate.
- `deny.toml` has one licence exception: `target-lexicon` (`Apache-2.0 WITH LLVM-exception`), a build dependency of Tauri's Linux GTK stack through `cfg-expr` and `system-deps`. cargo-deny checks every platform's dependencies, so it appears although Windows builds never compile it. With Tauri, `cargo deny` also reports duplicate versions (`windows-sys`, `syn`, `thiserror`, `hashbrown` and others) as warnings.
- UI packages (`ui/package.json`, exact versions in `package-lock.json`): `react` and `react-dom` 19.3, `zustand` 5.1, `@tauri-apps/api` 2.13; dev: `typescript` 7.0, `vite` 8.4, `@vitejs/plugin-react` 6.3, `tailwindcss` and `@tailwindcss/vite` 4.3, `vitest` 5.1, `@tauri-apps/cli` 2.13 (used for `tauri icon`).
- `[profile.dev.package.gf-testkit]` sets `opt-level = 3`: the generator runs in the default test run (1M entries for the pinned hash, under a second this way).

### Line endings

- `.gitattributes` stores and checks out LF for every text file, overriding `core.autocrlf` (this machine's Git sets it to `true` system-wide). Only `.bat` and `.cmd` get CRLF.
- `rustfmt.toml` sets `newline_style = "Unix"`, so `cargo fmt --check` also flags CRLF files.
- Test fixtures that must keep their exact bytes must be listed in `.gitattributes` as `binary` or `-text`.

### CI

`.github/workflows/ci.yml`:

| Job | Runner | Runs |
|---|---|---|
| `linux` | ubuntu-latest | `cargo fmt --all --check`, clippy `-D warnings`, tests, all for the whole workspace |
| `windows` | windows-latest | clippy `-D warnings` and tests; starts only after `linux` passes |
| `deny` | ubuntu-latest | `EmbarkStudios/cargo-deny-action`, all four checks |

- Token permissions `contents: read`. One run per workflow and ref, with `cancel-in-progress`.
- Pushes and pull requests that only touch `docs/**` or `*.md` files do not run CI. If CI ever becomes a required status check, this filter would leave docs-only pull requests waiting, so it would have to move into the jobs.
- `Swatinem/rust-cache` caches the registry and `target`, and only runs on `main` save it. CI builds without debug info (`CARGO_PROFILE_DEV_DEBUG=0`) and with `--locked`. Job timeouts: 20, 30 and 15 minutes.
- Actions are pinned to full commit SHAs, with the release in a comment. To update one, change both: `git ls-remote --tags https://github.com/<owner>/<action>` lists the tags (for annotated tags, use the `^{}` commit).
- The cargo-deny action image ships cargo-deny 0.22.2 and installs the pinned toolchain inside its container. Local runs used 0.22.3.

## Phase 1: Core engine

| Milestone | Status | Date | Commit |
|---|---|---|---|
| M1.1 Workspace and CI | Done locally; GitHub Actions result not yet checked | 2026-12-06 | `acb39f0`, `c994c4d`, `1c754fd` |
| M1.2 Entry store | Done locally; GitHub Actions result not yet checked | 2026-12-08 | `bbeb273`, `3772b40`, `236db99`, `0dd557f`, plus the docs commit |
| M1.3 Query core v1 | Done locally; GitHub Actions result not yet checked | 2026-12-08 | `c328a2c`, `dc2d73b`, `486748d`, `ff0ed82`, plus the docs commit |
| M1.4 Sorting and results | Done locally: sorts by name, path, size, date modified and `get_rows` (Phase 2, 2026-12-08); saved orders for size and date, total tie orders, a delta for live changes, highlighting (2026-12-09). Live on C:: replayed start 0.19–0.27 s, typing p95 36–38 ms on mains power. GitHub Actions result not yet checked | 2026-12-09 | `71ef83f`, `cc42e7c`, `33d20f8`, `bd52acf`, plus the live-test docs commit |
| M1.5 NTFS and crawler sources | Done locally: parallel folder crawler (Phase 2); MFT and USN parsers and `DirectNtfs`, tested on hand-built images and on C: (1.48M entries in 2 s, same paths as the crawler). GitHub Actions result not yet checked | 2026-12-09 | `3df7518`, `de2ba4f`, `043ae8c`, plus the docs commit |
| M1.6 Service | Built locally: `GlassFinderService` (install, pipe, client checks, MFT streaming, USN following), protocol, live updates in the app; all checks pass; live test on C: passed (read in 2.4–2.6 s, changes followed, typing latency as in Phase 2). GitHub Actions result not yet checked | 2026-12-09 | `93dfd7f`, `f9adc52`, `fad0a92`, `73a8728`, `520d4c7`, plus the docs commit |
| M1.7 Persistence | Done locally: snapshot save and load with checksums and backup (2026-12-08); per-volume journal ids and checkpoints, an MFT record column, replay of the USN journals at start with rescan fallback, saves every 5 minutes and on exit (2026-12-09). Live on C:: searchable and followed 0.43–0.51 s after start instead of 2.6 s. GitHub Actions result not yet checked | 2026-12-09 | `5b50d6a`, `8b31bf4`, `de5aed4`, `15123d6`, plus the docs commit |
| M1.8 Benchmarks | Done locally: criterion suite (`cargo bench -p gf-engine`) and the `bench_report` example; `docs/BENCHMARKS.md` with 1M, 2M and 5M. Phase 1 exit criteria met except `regex:` (24 ms p95 at 2M). GitHub Actions result not yet checked | 2026-12-09 | the M1.8 commit |

### M1.1 Workspace and CI

**Built**

- Cargo workspace (resolver 3, edition 2024, `publish = false`, `rust-version = "1.100"`) with shared `[workspace.package]`, `[workspace.dependencies]` (empty: the stubs have no dependencies) and `[workspace.lints]`.
- Nine stub crates as in the layout table. Each has a crate-level doc comment stating its responsibility and one smoke test. The seven libraries test that the crate builds and its test harness runs. `gf-service` and `gf-cli` run their built executable: it must start, print "not implemented yet" naming the milestone that builds it (M1.6, M3.8) and exit with a failure code.
- `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml`, `.gitattributes`; no `clippy.toml` (not needed).
- `.github/workflows/ci.yml` with the three jobs described above.

**Commands and results** (Windows 11, Rust 1.100.1, empty `target` directory)

| Command | Result | Time |
|---|---|---|
| `rustup toolchain install` | Installed `1.100-x86_64-pc-windows-msvc` (1.100.1) with rustfmt and clippy | 8 s |
| `git add --renormalize .` | Nothing to change: tracked files were already LF in the index and working tree | |
| `cargo fmt --all --check` | Exit 0 | 0.4 s |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0, no warnings | 0.8 s |
| `cargo test --workspace` | Exit 0; 9 passed, 0 failed (7 library and 2 binary smoke tests) | 4.8 s |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 (Linux type check; tests cannot run here) | 1.1 s |
| `cargo install --locked cargo-deny` | cargo-deny 0.22.3 installed | 2 min 11 s |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` | 27 s with advisory database download, then 1.9 s |
| CI workflow parsed with `yaml-rust2` (scratch program outside the repository) | Valid; jobs, steps, triggers and settings as intended | |

**Not verified here**: the GitHub Actions run itself (this environment has no `gh`). Check the Actions tab on GitHub for the push of these commits.

**Notes**

- No `#![allow(non_snake_case)]` is needed for the `GlassFinderService` binary: rustc 1.100 does not apply the snake-case lint to binary crate names.
- Defining the internal crates in `[workspace.dependencies]` ahead of use was tried and dropped because of Cargo's unused-entry warning.

### M1.2 Entry store

**Built**

- `gf_engine::index::store`: the columnar entry store. Struct-of-arrays columns (names, parents, flags, then size and the three dates and attributes as optional columns chosen by `ColumnConfig`; default is size and date modified). Names are WTF-8 in one pool with a 1–2 byte varint length, so unpaired surrogates survive; the limit is 255 UTF-16 units. Deletes leave tombstones; ids are never recycled, and `compact()` rewrites the store in BFS order and returns an `IdMap`. Mutations: `insert_root`, `insert`, `rename`, `move_entry`, `set_size`, the date and attribute setters, `delete`, `delete_subtree`, `compact`. `StoreBuilder` takes keyed records in any order (last duplicate wins, orphans reported) and emits parent-first BFS order. `heap_bytes()` reports each column.
- `gf_engine::index::tree`: full paths in Everything's form (`C:\Dir\file`, `\server\share\…`), depth, a lazy CSR children index (patched on insert and move, dropped when the patch list grows past `max(4096, len/32)`), child counts, folder sizes kept exact through the ancestor chain on every mutation.
- `gf_engine::efu`: `read_efu` / `read_efu_file` and `write_efu` per PARITY EFU-001 to EFU-006 (CSV with quoting, CRLF/LF/CR, BOM tolerated; FILETIME or ISO 8601 dates; decimal or hex attributes; relative paths against a base; missing parent folders reconstructed and flagged). The writer produces the es.exe export format (D-021).
- `gf_testkit::synth`: deterministic synthetic trees (SplitMix64, integer-only arithmetic, `GENERATOR_VERSION = 1`), with realistic names (common words, dotfiles, non-ASCII, punctuation, 255-unit names), depth, fan-out, sizes and dates, EFU output and an FNV-1a hash of it. The 2 000-entry and 1M trees' EFU hashes are pinned.
- Tests: unit tests per module, a proptest against a plain model (256 cases by default; 5 000 passed once locally), EFU edge cases and exact writer bytes, a 50 000-entry round trip (records = EFU = written EFU) and an ignored 1M one.
- Decisions: ARCHITECTURE 3.2 "Decisions made in M1.2"; PARITY EFU items and D-019 to D-022.

**Commands and results** (Windows 11, Rust 1.100.1, warm `target`)

| Command | Result | Time |
|---|---|---|
| `cargo fmt --all --check` | Exit 0 | 0.3 s |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0, no warnings | 0.4 s (warm) |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 | 0.3 s (warm) |
| `cargo test --workspace` | Exit 0; 56 passed, 2 ignored (engine: 37 unit, model test, 2 round trips; testkit: 9 including both hash pins) | 3.2 s (tests about 2 s) |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` | 2.2 s |
| `cargo test -p gf-engine --release --test synth_roundtrip -- --ignored` | 1M round trip passes | 2.4 s (13 s in debug) |
| `PROPTEST_CASES=5000 cargo test -p gf-engine --test store_model` (the variable overrides the 256 in the test) | Passes | 10–18 s |

**Measurements** (release, `cargo run --release -p gf-engine --example store_measure`; ranges over several runs)

| | 1M entries | 5M entries |
|---|---|---|
| Generate the tree | 0.51–0.55 s | 3.1–3.3 s |
| Generator EFU text | 0.20 s, 141 MB | 1.1 s, 708 MB |
| `StoreBuilder::build`, default columns | 151 ms (6.6 M entries/s) | 0.95–1.05 s (4.8–5.2 M entries/s) |
| Bytes per entry, default columns | 44.7 | 44.7 |
| Children index build | 6–8 ms, +8.0 bytes per entry | 34–42 ms |
| `write_efu`, default columns | 269–292 ms | 1.6 s |
| `read_efu`, default columns | 1.08–1.23 s | 7.4–7.9 s |
| EFU columns (+date created, attributes) | read 1.34 s, write 348 ms, 56.7 bytes per entry, output identical to the generator's | read 7.6 s, write 2.0 s |

- Bytes per entry with default columns: name offsets 4, name pool 18.7, parents 4, flags 2, size 8, date modified 8 = 44.7. This is inside the 47-byte budget; with the children index built it is 52.7.
- Synthetic 1M tree: 120 000 folders (4 821 empty), average name 17.7 bytes, average depth 7.4 (max 46; 91% of entries at depth 3–12), about 4 700 paths over 260 characters, about 25 400 non-ASCII names, 286 names at the 255-unit limit, 17 600 empty files, largest folder 6 572 children.

**Not verified here**: the GitHub Actions run, and in particular the hash pins on Linux (the generator uses only integer arithmetic and no platform APIs, so they should match; the Linux job will show it).

**Notes**

- `read_efu` is the slowest path, about 1.1 µs per row at 1M and not quite linear at 5M (hashing the folded parent path per row and the resolver map growing). Good enough for M1.2; M1.7 persistence does not go through EFU.
- The writer follows es.exe's export (no BOM, CRLF, always-quoted paths, raw FILETIMEs, empty folder sizes, reconstructed folders left out). The Everything GUI's own export has not been compared byte for byte (D-021, VERIFY with the oracle).
- D-019 (unknown sizes count as 0 in folder sizes; folder-row sizes in EFU ignored), D-020 (ISO dates without an offset are UTC) and D-022 (a leading `\` resolves to the EFU location's root; paths match case-insensitively) need checking against Everything.
- EFU-002 is partial: property columns other than size, dates and attributes are ignored. EFU-003 is partial: URL entries are not supported.

### M1.3 Query core v1

**Built**

- `gf_engine::query`: the v1 search grammar and a parallel evaluator over the M1.2 store. `Query::parse(text, &SearchOptions)` never fails (malformed syntax and unknown `name:` prefixes are literal text); `search` returns a `ResultSet` (bitset over ids, with the store generation it was computed on) or `Cancelled`.
- Grammar (`lex`, `parse`): AND by space, `|` OR, `!` NOT, `< >` groups, quotes, OR-first or AND-first precedence, literal `AND`/`OR`/`NOT` (option), `no-!:`, `name*:` rest-literal, `?` globals, `no` prefixes, modifier names case-insensitive with optional dashes. Modifiers: `case:`, `diacritics:`, `whole-words:`, `path:`, `whole:`, `start-with:`, `end-with:`, `regex:` (consumes `|`), `wildcards:`, `file:`, `folder:`, with their 1.4 spellings. Wildcards `*`, `?`, `**`; path terms with `\`; drive terms `d:`. The AST keeps modifiers where they were written so M3.1 can add functions and macros without reshaping it.
- `SearchOptions` with Everything's defaults (match case, whole word, path, diacritics off; wildcards and whole-filename-with-wildcards on; OR binds tighter; literal operators off).
- Matching (`text`): case and diacritic folding (PARITY D-023, D-024), whole words (D-025), anchors, a two-row wildcard matcher with fast paths.
- Evaluation (`plan`, `eval`): cost-ordered AND/OR over domain bitsets, 64K-entry chunks on rayon, a SIMD name scan over the pool (packed pair, the faster of the two measured), non-ASCII candidates folded one by one, path terms by per-query folder passes in parent order (with an explicit-order fallback when it is broken), `regex` crate for `regex:`. Details: ARCHITECTURE 3.3 "Decisions made in M1.3".
- Refinement: `Searcher` evaluates only the previous results when the store generation is unchanged and the new query can only match less (`Store::generation()` added for this). Cancellation: `SearchEpoch` / `CancelToken`, checked per chunk; never partial results.
- Tests: unit tests per grammar rule for the parser and the evaluator (cited by PARITY id), a naive reference evaluator (`query::naive`), and `tests/query_model.rs`: random v1 queries and options over small synthetic trees with random renames, moves, deletes and inserts (including names containing `\`), optimised = naive, also after refinement; arbitrary text never makes the parser or evaluator panic. 64 cases each by default.
- Decisions: ARCHITECTURE 3.3 "Decisions made in M1.3"; PARITY D-023 to D-037.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result | Time |
|---|---|---|
| `cargo fmt --all --check` | Exit 0 | 0.6 s |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0, no warnings | 0.3 s (warm) |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 | 1.4 s |
| `cargo test --workspace` | Exit 0; 113 passed, 2 ignored (engine: 89 unit, 4 query model, store model, round trips, doc test) | 25 s (engine unit tests 13 s and query model 8 s in debug) |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` | 4.2 s |
| `PROPTEST_CASES=3000 cargo test -p gf-engine --release --test query_model` | Passes | 28 s |
| `cargo run --release -p gf-engine --example query_measure` | Table below | about 3 min |

**Latency** (release, `query_measure`: parse, plan and search, 40 runs per query after 3 warm-up runs; default scan strategy)

| Query | Text | Results at 2M | 1M p50 / p95 | 2M p50 / p95 | 5M p50 / p95 |
|---|---|---|---|---|---|
| Short substring | `rep` | 17 664 | 2.1 / 2.4 ms | 3.5 / 3.9 ms | 8.8 / 9.6 ms |
| Long substring | `controller` | 16 934 | 2.1 / 2.4 ms | 3.5 / 4.0 ms | 8.5 / 15.2 ms |
| Multi-term AND | `report final pdf` | 2 | 2.5 / 2.6 ms | 4.2 / 5.3 ms | 13.9 / 15.6 ms |
| OR | `invoice\|budget` | 50 651 | 4.2 / 4.4 ms | 6.5 / 7.0 ms | 24.6 / 25.6 ms |
| Negation | `photo !jpg` | 15 773 | 2.4 / 2.6 ms | 3.8 / 4.2 ms | 13.9 / 20.2 ms |
| Wildcard | `*.mp3` | 28 650 | 2.1 / 2.4 ms | 3.5 / 4.1 ms | 12.4 / 13.7 ms |
| Path term with `\` | `\src\main` | 73 | 3.8 / 4.6 ms | 7.9 / 9.1 ms | 24.4 / 30.7 ms |
| `case:` | `case:Report` | 7 660 | 1.3 / 1.5 ms | 2.8 / 3.3 ms | 8.2 / 9.0 ms |
| `file:` + term | `file:config` | 31 711 | 2.3 / 2.4 ms | 3.8 / 4.1 ms | 15.3 / 20.9 ms |
| `regex:` | `regex:^report.*\.pdf$` | 170 | 10.0 / 12.1 ms | 19.6 / 22.9 ms | 78.9 / 88.7 ms |
| Refinement | `repo` → `repor` | | 0.4 / 0.6 ms | 0.8 / 1.0 ms | 2.5 / 3.0 ms |

- Target (under 20 ms p95 at 2M, regex excepted): met; the slowest non-regex query at 2M is the path term at 9.1 ms p95. Numbers vary by about ±30% between runs on this desktop (other load); an earlier run on a busier machine had the 2M substring queries at 5–7 ms.
- Scan strategies at 2M (p50, same run): packed pair 3.5 ms vs fold-then-memmem 5.1 ms for `rep`, 3.5 vs 5.0 ms for `controller`, 6.5 vs 8.6 ms for the OR. Over three runs packed pair was 7–30% faster on substring queries and is the default.
- The path term was 17 ms p50 at 2M before two changes in `ff0ed82` (folder pass over 64-entry flag masks, skipping the per-file `\` check when no name contains `\`); it now costs about twice a name substring.
- Regex falls short (about 23 ms p95 at 2M): every live name runs through the regex engine (no literal prefilter yet; about 120 ns of CPU time per name). A required-literal prefilter from `regex-syntax` would let the name scan skip most names; left for M3.1, when regex gets its own work (RX items).
- 5M is outside the target; the OR, the path term and regex there are 25–90 ms.

**Not verified here**: the GitHub Actions run, and the tests on Linux (only clippy for the Linux target ran locally).

**Notes**

- Memory per query: the result bitset (1 bit per entry), plus 2 bytes per entry while a path term with `\` is evaluated and 2 bits per entry for a path flag pass. Nothing is kept between searches except the `Searcher`'s last result.
- Decisions marked VERIFY in PARITY (D-023 to D-025, D-027 to D-029, D-034, D-036) need checking against the reference copy with the oracle in M3.2.
- Partial PARITY items: SYN-001, SYN-005, SYN-015 (functions are M3.1), PATH-002 (interpretation, D-029), MOD-021 (basic wildcard set), MOD-036 (`no-reorder:`), RX-001 (no look-around fallback), RX-003 (no global regex toggle).

### M1.4 Sorting and results

Built 2026-12-09 (the part Phase 2 did not need). Design decisions: ARCHITECTURE 3.6, "Decisions made in M1.4". Numbers: [BENCHMARKS.md](BENCHMARKS.md).

**Built**

- Engine (`cc42e7c`): `results` is a module folder. `results::sort`: the sort data holds the live ids in name, path, size and date-modified order plus the name rank (20 bytes per entry, 12 before). Every order is total (D-038): name, then the folder path, then the id; path folder by folder, then name; size and date by value (unknown last), then the name order. Large result sets filter the saved order, small ones sort by integer keys. `Store::track_changes` starts a `ChangeLog` (`index::store::changes`): two bits per entry, "placed" (inserted, deleted, renamed, moved) and "value" (new size or date, folder sizes included), set by the store's own mutations; renaming or moving a folder of the baseline, or a compaction, sets `restructured`. `SortIndex::updated(store)` sorts the marked live entries as a delta on the shared base; every sort filters the base order without them and inserts them with a galloping search; `rebased` merges the delta in linear time; `delta_limit` (4096 + entries/256) says when. Snapshot sort sections are now 30 to 34 (with size and date orders); files from before load without sort data. `results::Highlighter` (D-039): the matched text of every term outside a NOT, as UTF-16 ranges for name and path; `SortedResults::rows_highlighted`. `bench_report` measures the delta.
- App (`33d20f8`): the live store tracks changes from the sort data it was published with; each publish computes the delta (or merges it past the limit, restarting the log from the published copy), and builds only when the log says restructured. Views keep the query's highlighter; rows carry `nameHighlights` and `pathHighlights` (left out when empty); the list shows matched text in bold.
- Not built: secondary and tertiary sorts chosen by the user (SORT-004, a 1.5 feature: needs the column options of Phase 3 and 4), a radix sort (the saved orders cover large sets, ARCHITECTURE 3.6), `no-highlight:` and the highlight options (HL-002, HL-003), highlighting for text functions (Phase 3).

**Tests**

- Engine (153 in the library; 18 in `results`, 10 of them new or rewritten for sorting, 7 for highlighting): orders on a hand-built store (case, folder path order, unknown last, folder sizes); equal names in four folders sort by folder path in every column; dense and sparse sorts agree; on a random store of 5 000 entries with many equal names, sizes and dates every adjacent pair of every order compares as less with the comparison the delta uses; on a random store of 8 000 entries, six rounds of 60 random inserts, deletes, renames, moves, sizes and dates, after each the delta's sorts (all entries and seven queries, dense and sparse, every column) equal a fresh build's, and so does the rebased data (also as the base of the next rounds); a new size marks the file and the folders above it only for size and date; a renamed base folder, a compaction and a log from another baseline need a build, a folder made after the baseline may be renamed; sort data with a delta is saved merged and loads equal to a fresh build; sort parts of the wrong length or without a size order are refused. Highlighting: every occurrence ignoring case, NOT and filters mark nothing, wildcard pieces and anchors, whole words, case, diacritics and UTF-16 ranges, path terms split into both columns, regex matches and invalid patterns as text.
- App core (16, 2 extended): highlights in the rows of a search and none (and no JSON field) for the empty search; a live publish after an insert, rename and delete carries a delta and sorts like a fresh build.
- UI (15, 1 new): splitting text at highlighted ranges (UTF-16, clipping).

**Results** (2M synthetic entries, details in BENCHMARKS.md)

| Measure | Before (M1.8) | After |
|---|---|---|
| All entries sorted by size / date | 65 / 65 ms p50 | 0.8 / 0.8 ms |
| Sort data per entry | 12.2 bytes | 20.2 bytes (store and sort data 64.9, budget 66) |
| Snapshot | 56.7 bytes per entry, load 41–42 ms | 64.7 bytes per entry, load 50 ms |
| Sort data build | 446 ms | 525 ms (with the two new orders) |
| A publish after inserts, deletes, renames or moves | a build | a delta: 0.2 ms for 1 000 changed entries, 2 ms at the limit (11 900); the empty search with it 4–12 ms; merging at the limit 40 ms |

**Commands and results** (Windows 11, Rust 1.100.1, Node 26.13, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 153, app 16 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npm --prefix ui run typecheck`, `npm --prefix ui test` | Exit 0; 15 tests |
| `cargo run --release -p gf-engine --example bench_report` | Tables in BENCHMARKS.md |
| `cargo bench -p gf-engine -- "build\|sort_switch"` | Criterion rows in BENCHMARKS.md |

**Live test** (2026-12-09, this machine, C: only; release build, the user added it to the service's allowlist in an elevated terminal, the runs themselves were unelevated: `GlassFinder.exe --benchmark=<file> --linger=0`)

| Run | Power | Start (`ui.indexAtStart`) | Keystroke to painted rows p50 / p95 / max | End of the run |
|---|---|---|---|---|
| 1 | battery | stderr "the USN journal of C: no longer holds the saved position" (the M1.7 snapshot was hours old): MFT read through the service, ready after 2.43 s, 1 541 184 entries; snapshot load 455 ms (the old file has no M1.4 sort sections, so the sort data was built) | 35.0 / 55.8 / 102.8 ms | 81 live changes, 381 MB private |
| 2 | battery | `replay: true`, ready and followed after 0.35 s; snapshot load 114 ms | 33.7 / 53.9 / 100.8 ms | 184 live changes, 377 MB |
| 3 | battery | `replay: true`, 0.38 s; load 115 ms | 32.3 / 48.9 / 81.2 ms | 158 live changes, 379 MB |
| 4 | mains | `replay: true`, **0.27 s**; load 52 ms | 25.2 / **38.1** / 59.2 ms | 273 live changes, 377 MB |
| 5 | mains | `replay: true`, **0.19 s**; load 55 ms | 25.0 / **36.4** / 63.9 ms | 183 live changes, 378 MB |

- On mains power typing is as in M1.7 (p50 22.8–23.2, p95 35–37 ms): the search for `rep` took 3.3–3.5 ms in the app (M1.7: 4.0), the sort 0.3–0.4 ms. On battery every search and sort in the app took about twice as long, code M1.4 did not touch included (`rep`: 10.6 against 4.0 ms), while `bench_report` at the same time measured the engine unchanged (`rep` at 2M 3.5–3.9 ms): with 80 ms between keys the CPU clocks down on battery. Typing measurements are therefore compared on mains power only.
- The replayed start (0.19–0.38 s) is shorter than in M1.7 (0.43–0.51 s); not broken down (the snapshot file is 127.4 MB, 115.2 MB before).
- Private bytes at the end 377–378 MB (M1.7: 364–366 MB): about 12 MB for the size and date orders of the published index (8 bytes × 1.54M).
- Scrolling: 60 Hz frames, p95 17.1–17.2 ms in every run.

**Not verified**: that the app publishes C:'s changes as a delta rather than a build (the status does not show which; the core test checks it with the fake source); how the highlighting looks in the window (no screenshot taken); the tie orders and the highlighting rules against Everything (D-038, D-039, VERIFY); the GitHub Actions run and the tests on Linux.

### M1.5 NTFS source

The folder crawler came with Phase 2. This part (2026-12-09) reads NTFS volumes directly. Design decisions: ARCHITECTURE 3.2, "Decisions made in M1.5".

**Built** (`gf_engine::source::ntfs`)

- `boot`: the boot sector (sector and cluster size, large-cluster encoding, `$MFT` position, FILE and index record sizes, serial), with range checks.
- `runs`: data run (mapping pairs) decoding, including sparse runs and negative offsets, and an encoder used by the tests.
- `record`: MFT FILE records. Update sequence fixups (512-byte strides, torn records refused), the header (in use, directory, sequence, link count, base reference, the record's own number), `$STANDARD_INFORMATION`, every `$FILE_NAME` with its namespace (`listed_names` drops DOS 8.3 names and repeats, keeps hard-link names), unnamed `$DATA` sizes (resident and non-resident) and, on request, its runs, and `$ATTRIBUTE_LIST` (resident entries, or the runs of a non-resident list). Named streams are skipped.
- `usn`: `USN_RECORD_V2`, `V3` and `V4` (the range record), the leading next-USN or next-file value of `FSCTL_READ_USN_JOURNAL` and `FSCTL_ENUM_USN_DATA` buffers, an iterator that stops at the first bad record, `Reason` with every `USN_REASON_*` bit, a readable `Debug` (`FILE_CREATE|CLOSE`) and `affects_index`, and `FileId` (128-bit, with the NTFS file reference when it has one).
- `volume`: `MftVolume` over anything implementing `ReadAt` (a volume handle, an image file, a byte slice). `open` reads the boot sector and record 0 and gathers `$MFT`'s runs, also from the extension records its attribute list names. `scan` reads the MFT in 8 MiB sequential chunks on a reading thread, parses each chunk's records in parallel (rayon) while the next chunk is read, and builds the store on the calling thread. `DirectNtfs::open_drive('C')` (Windows only) opens `\\.\C:` through `std::fs`, so no `unsafe` code was needed.
- Store (`de2ba4f`): `StoreBuilder::add_mft` with `MftFields` (sequence, hard-link secondary). The store gets the MFT sequence column and sets the hard-link flag (ARCHITECTURE 3.2); the snapshot saves the column as section 6.
- Example `ntfs_measure`: opens a drive, scans it in several rounds, prints the times, counts and memory; `--compare` then crawls the same drive and lists paths found by only one of them, folder/file disagreements and file size differences.

**Tests**: 27 new tests in `source::ntfs`, all running on Linux too. 22 unit tests: fixups, torn, `BAAD` and zeroed records, a file record with long, DOS and stream attributes, hard links, directories and non-resident data with sparse runs, resident and non-resident attribute lists, extension records, 4096-byte records, known run lists and bad ones, the boot sector and its bad fields, USN records of each version in one buffer and bad ones, reasons, file references. Whole volumes: an MFT in three fragments whose last two are listed in an extension record of `$MFT`, and a 512-byte-cluster volume where records span fragments, each scanned with several chunk sizes (as small as one record) to the same store. That store's content is checked entry by entry: hard links, attribute-list records, metafiles and `$Extend` left out, orphans, nameless, stray, bad and unused records, dates, attributes, folder sizes and sequence numbers. Other unit tests check the crawler's shape, the snapshot round trip and compaction with the new column, and that bad volumes are errors. 5 proptests: random bytes into every parser; corrupted records, both with broken fixups and corrupted after the fixups; corrupted USN buffers; run lists round trip; corrupted volume images (boot sector and MFT fragments) through `open` and `scan`. None may panic.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 135 passed (27 new), the other suites unchanged |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `ntfs_measure C:` in a normal (not elevated) terminal | Stops with "cannot open \\.\C: (Access is denied. (os error 5)); run this in an elevated terminal", as intended |

```powershell
cargo build --release -p gf-engine --example ntfs_measure
# in an elevated terminal:
target\release\examples\ntfs_measure.exe C: --rounds=3 --compare
```

**Measured** (`ntfs_measure C: --rounds=3 --compare`, release, run by the user in an elevated PowerShell 7.7, 2026-12-09; NVMe, 12 threads)

| | Result |
|---|---|
| Open `\.\C:` and find `$MFT` | 786 ms (cluster 4096 B, record 1024 B; 1 435 904 records, 1470 MB, in 10 runs) |
| MFT scan, three rounds | 2.02 s, 1.89 s, 2.22 s (1.27–1.33 s of it waiting for reads), 663–779 MB/s |
| Entries | 1 479 814 (299 718 folders, 1 180 096 files), of which 116 594 further hard-link names |
| Records | 1 435 591 in use, 72 337 of them extension records; 0 bad, 0 nameless, 0 stray extensions, 0 orphans; 21 system entries skipped, 19 entries dropped below `$Extend` |
| Store | 86.1 MB, 58.2 bytes per entry (MFT sequence column 3.0 MB) |
| Crawler on the same drive, right after (elevated) | 21.5 s, 1 479 632 entries, 11 folders it could not list |
| Comparison | 1 479 631 paths in both; 0 folder/file disagreements |
| Only in the MFT scan | 184; the 15 shown all lie in folders the crawler could not list even elevated (it reported 11 such folders), for example `ProgramData\Microsoft\Windows\CapabilityAccessManager`, `ProgramData\Microsoft\Windows\SystemData\<SID>`, `ProgramData\Lenovo\Vantage\...\Vault` |
| Only in the crawl | 1: an app cache file (Claude desktop) created between the two runs |
| File size differences | 170, all files open for writing (logs, database WAL files, ETL traces). The MFT scan reads the real `$DATA` size; the directory listing shows the size NTFS last copied into the folder's index, which lags while a file stays open (many show 0) |

- The MFT scan is about 10 times faster than this crawl and about 3 times faster than the warm unelevated crawl of Phase 2 (4.8–6 s), and it needs no folder access rights.
- Reads into ordinary heap buffers worked on the raw volume handle, so no sector-aligned buffers are needed.
- Opening took 786 ms, mostly before the scan; not broken down further.
- The entry count is higher than the 1.31 million of the unelevated crawl on 2026-12-08 (another day, no administrator rights); the elevated crawler found almost the same count in this run.

**Not verified**: the GitHub Actions run and the tests on Linux (only clippy for the Linux target ran locally); other drives than C:; a cold MFT read right after a reboot.

**How it plugs into the app (M1.6)**: done in M1.6 (below), through the service and its record stream rather than `DirectNtfs`. The plan here was: `core.rs` indexes with `crawl(roots, …)`, which returns a `Store`. An NTFS root would instead call `DirectNtfs::open_drive(letter)?.scan(&ScanOptions::drive(letter), …)` (or the service's record stream) and install `scan.store` the same way. Several volumes in one store need either one builder fed by several scans or a merge of stores, decided with the service. Not wired in, as planned: an unelevated app cannot open the volume, so it comes with the service.

### M1.6 Service

Built 2026-12-09. Design decisions: ARCHITECTURE 4, "Decisions made in M1.6".

**Built**

- Engine (`93dfd7f`, and parts of the later commits): `source::ntfs::entries`. A `RecordState` is one file or folder as the MFT describes it now (base record merged with its extension records). `MftVolume::scan_records` hands out one per record; `scan` builds its store from them. `MftVolume::read_state` reads one record on its own, `read_state_from` takes the records from another `RecordSource`. `NtfsBuilder` turns states of one or more volumes into one store and a `VolumeMap` per volume (record number to entry ids: a dense `Vec<u32>` plus a table for further hard-link names). `VolumeMap::apply` brings the store up to date with a `RecordChange` (`Upsert(state)` or `Remove(file reference)`): inserts, renames, moves, hard links added or removed, reused records, deletes (folders with their subtree), sizes, dates and attributes. `remap` follows a compaction. `StoreBuilder::build_with_keys` and `Store::set_hard_link_secondary` are new; `ParseOptions::fixups_may_be_applied` accepts records that come fixed up already.
- `gf-protocol` (`f9adc52`): frames (`u32` length, `u8` kind, payload; 64 MiB at most), the service messages (hello and welcome with the protocol version, volume list, scan with record batches and `ScanDone` carrying the journal position, follow with change lists and `JournalGone`, error) and columnar record batches. Every decoder checks lengths; no dependencies.
- `gf-service` (`fad0a92`): `GlassFinderService.exe`.
  - `-install [-allow <exe>]...` (administrators): copies itself to `%ProgramFiles%\Glass Finder`, adds the SHA-256 of `GlassFinder.exe` from its own folder (or the `-allow` paths) to the allowlist in `HKLM\SOFTWARE\Glass Finder\Service`, registers the service (LocalSystem, automatic start) and starts it; run again, it stops the service, replaces the executable and starts it. `-uninstall` stops and removes the service, its executable and the registry key. `-allow <exe>...` adds clients. `-console` serves in the terminal for debugging. Without administrator rights the switches stop with "access denied. Run it in a terminal opened with "Run as administrator"".
  - The pipe `\\.\pipe\GlassFinder Service` with the DACL and first-instance flag of ARCHITECTURE 4; one thread per client; a client whose executable is not on the allowlist gets an error and is logged. The log is `%ProgramData%\Glass Finder\service.log`.
  - Sessions (platform-independent, `session::serve` over a `Host`): volumes are the fixed NTFS drives; a scan streams the MFT in batches of 4096 records; following polls the journal every 0.5 s (`FSCTL_READ_USN_JOURNAL`, versions 2 and 3), turns the records into changes (`changes::changes_from_usn`: each changed record read once, in journal order, through `FSCTL_GET_NTFS_FILE_RECORD`), sends them, and sends an empty batch after 10 quiet seconds.
  - `client::ServiceClient` for the app: refuses a pipe served by any process but the one the service control manager names; `connect`, `volumes`, `scan`, `follow`.
  - Example `service_probe`: connects like the app, lists the volumes, scans one, follows it and prints the changes.
- App (`73a8728`, `520d4c7`): `core::VolumeSource`, implemented by `service::ServiceSource`. When the service serves every root drive, indexing reads the MFTs through it into one store, saves the snapshot with each volume's journal id and checkpoint, and follows every journal. Changes go to a writable copy of the store; a publisher thread clones it, builds the sort data (or keeps it when only metadata changed) and swaps it in at most once a second, never within 1.5 s of a typed search and never more than a fifth of the time (and compacts when an eighth of the ids are dead); then the last search runs again. A lost journal position reads the volumes again. Without the service the app crawls as before. The status bar says "read in … · live (n changes)".

**Tests**

- Engine (140 in the library, 5 new): sort data carried over when only metadata changed; single record states equal the scan's, with extension records merged; the volume map finds every name; a round of changes (rename with a new hard link, move, removed link, deleted folder with its file, reused record, new files, changed attributes, a stale removal, a system record) applied to a scanned store gives the same rows and metadata as a fresh scan of the changed volume, also after a compaction; two volumes in one store, changes on one leaving the other alone; records with fixups already applied.
- Protocol (4): every message round-trips through frames; bad frames, kinds, lengths and batches are errors; 2 proptests with random and corrupted payloads.
- Service (6 unit, 2 smoke): argument parsing; states and changes through the wire format (invalid names dropped); USN records to changes (journal order, each record once, deleted and reused records, ignored reasons and system records, unreadable records counted); a session over a fake host (welcome, volumes, batches of 4096 and the rest, scan errors, wrong hello, following until the host ends, a lost journal, a client that goes away). The binary prints its usage without arguments, and `-svc` outside the service control manager fails.
- App core (12, 2 new): with a fake source, the index is read from it, then a new file, a rename and a delete arrive and show up in searches within about a second; the end of following keeps the index. Roots the source does not serve are crawled.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npm --prefix ui run typecheck`, `npm --prefix ui test` | Exit 0; 14 tests |
| `GlassFinderService -install` in a normal terminal | "writing the allowlist: access denied. Run it in a terminal opened with "Run as administrator".", exit 1 |
| `service_probe C:` without the service | "the Glass Finder service is not running", exit 1 |

```powershell
npm --prefix ui run build
cargo build --release -p glass-finder --features custom-protocol
cargo build --release -p gf-service --bin GlassFinderService --example service_probe
# in an elevated terminal (the paths must be absolute or relative to the current folder):
target\release\GlassFinderService.exe -install -allow target\release\GlassFinder.exe -allow target\release\examples\service_probe.exe
# then, not elevated:
target\release\examples\service_probe.exe C: --follow=30
```

**Live test** (2026-12-09, this machine, C: only; the user ran `-install` and later `-allow` in an elevated terminal, everything else ran unelevated)

| Check | Result |
|---|---|
| `service_probe C:`: connect, list, scan | Connected and checked in 4.3 ms; C: NTFS, 1 465 600 MFT records; scan 1.84 s and 2.16 s (1 392 990 records, 1 509 619 names, 341 batches) |
| Following, unattended (15 s) | About 50 changes from the system (registry logs, prefetch, app caches): new, grown, deleted and reused records, each reused record removed under its old sequence and added under the new one |
| Own file operations while following | Create `gf-live-a.txt`, rename to `gf-live-b.txt`, create folder `gf-live-dir`, move the file into it, delete the folder: every step arrived as the matching upsert or removal; the folder's record was reused by Windows for a prefetch file within the second (sequence 9 removed, 10 added) |
| Service | 11.7 MB working set; its log shows only the start |
| App, first built-in benchmark (`--benchmark`) | Index read through the service: 1 510 019 entries in 2.65 s (87 ms of it loading the saved index); 299 live changes in the 29 s run. Keystroke to painted rows p50 27.7 ms, **p95 116 ms**, max 273 ms: worse than Phase 2 (38.6 ms p95) |
| Cause and fix (`520d4c7`) | C: changes every second, so the store was cloned and sorted every second while typing. Publishing now waits until 1.5 s after the last typed search, waits at least four times its own duration, and keeps the sort data when only sizes, dates or attributes changed |
| App, two benchmarks after the fix | Read through the service in 2.60 s and 2.39 s (1 516 986 entries); 199 and 161 live changes; keystroke to painted rows p50 30.7 / 24.7 ms, **p95 49.0 / 39.3 ms**, max 79 / 88 ms; private bytes 244 MB after the read, 355 MB at the end (the writable copy of the store) |

**Not built yet**

- ACL filtering (ARCHITECTURE 4): every allowed client sees every name on the volume, as in Everything with "Show all files". The service does not impersonate the client yet.
- Authenticode signer checks: development builds use the hash allowlist only, so every rebuild of `GlassFinder.exe` needs `GlassFinderService -allow` again (elevated).
- ~~Replay at start~~: done in M1.7 (below, "M1.7 Persistence (replay at start)").
- Volumes without a drive letter, removable drives, ReFS; volumes added or removed while running.
- The sort data is rebuilt for every publish (about 0.4 s for 1.5 million entries) and the published store is a full copy, so live updates cost a second copy of the store in memory.

### M1.7 Persistence (first part)

Done after Phase 2 (2026-12-08), for crawled roots: the app no longer starts from nothing. Design decisions: ARCHITECTURE 3.5, "Decisions made in M1.7".

**Built**

- `gf_engine::index::snapshot`: `save` (temporary file, flush, rename; the previous file becomes `Index.backup.gfdb`) and `load` / `load_or_backup`, format version 1 with a checksummed header, per-volume records and one XXH3-64-checked section per column plus the sort data. `Store::from_parts` and `SortIndex::from_parts` (crate-internal) check that the loaded parts fit together.
- App (`src-tauri/src/core.rs`): `Core::with_snapshot`, `restore` and `save`. The first indexing run loads `%LOCALAPPDATA%\GlassFinder\Default\Index.gfdb` (or the backup), installs it and announces it, then crawls without partial stores and replaces it; every finished crawl is saved. The status carries `snapshotSavedMs` and `snapshotLoadMs`, and the status bar shows "… from the saved index · updating C: …" until the crawl ends.
- The setup's uninstaller and `install.ps1 -Uninstall` delete the `Default` folder.
- `crawl_measure` saves and loads the crawled index three times and prints the times.

**Tests**: 6 in `index::snapshot` (round trip of every column with renames, tombstones, a broken parent order, two roots and long non-ASCII names; default and empty stores; sort data of another store is not saved; damaged magic, version, header, sections and truncation; backup rotation and fallback; parts that do not fit) and 1 in the app core (first start saves, the next start restores and searches at once, a crawl replaces it, damaged files are refused).

**Measured** (`crawl_measure`, release, C: with 1 308 965 entries, NVMe, warm cache, three rounds)

| | Result |
|---|---|
| Snapshot file | 90.2 MB (store 74.5 MB and sort data 18.9 MB in memory) |
| Save, including the flush to disk | 110–168 ms |
| Load, including all checks | 79–80 ms |

**In the app** (release `GlassFinder.exe`, C: with 1.31 million entries, 2026-12-08)

| | Result |
|---|---|
| First start without a saved index | crawled and saved; `Index.gfdb` (90.4 MB) on disk 11 s after the start |
| Next start | window visible after 1.5 s; at 2.4 s the status bar showed "1,312,917 files and folders from the saved index · updating C: … 1,036,866 found (2.3 s)", all entries listed and searchable |
| Crawl replacing it | 5.9–6.2 s later the fresh index (1,312,919 entries) replaced it and was saved again |
| `snapshotLoadMs` in the benchmark run | 42 ms (file in the Windows cache) |
| Memory while the saved index is shown and the crawl runs | 202 MB working set (two indexes and the crawl's builder), back to 127–132 MB afterwards |
| Built-in benchmark afterwards | keystroke to painted rows p50 20.3 ms, p95 38.6 ms (100 keys), same range as Phase 2 |

- The benchmark's scroll frames this time were 17.6 ms p50 (Phase 2: 16.7 ms), every frame just over 16 ms, which looks like the display ran below 60 Hz or the unfocused window was throttled during this run; nothing in this change touches rendering. Not investigated further.

**Not verified here**: a start right after a reboot (file not in the Windows cache), the GitHub Actions run, and the tests on Linux (only clippy for the Linux target ran locally).

### M1.7 Persistence (replay at start)

Built 2026-12-09. Design decisions: ARCHITECTURE 3.5, "Decisions made in M1.7 (replay)".

**Built**

- Engine (`de5aed4`): an MFT record number column in the store (`u32` per entry, like the sequence column: `MftFields::record`, `Store::mft_record`, `set_mft_record`), kept in step on insert, compaction and clone, saved as snapshot section 7 and checked on load. `VolumeMap::apply` sets it for inserted entries. `VolumeMap::from_store(store, roots)` rebuilds one record map per given volume root from it (the volume of an entry is the root above it); `None` for a store without the column. `VolumeMap::records` lists the records with live entries (tests).
- App (`15123d6`): `VolumeSource::volumes` (was `letters`) also reports each journal's id and its first and next USN. At the first start with a snapshot, when the source serves the same drives, each journal has the saved id and still holds the saved checkpoint, and the store has record numbers, the app keeps the installed snapshot, rebuilds the maps, and follows every journal from its checkpoint: no MFT read. Otherwise it says why on stderr and reads the volumes as before; a `JournalGone` while following does the same. Followers keep each volume's checkpoint next to the changes they applied; the publisher hands the checkpoints to the published index, which is saved every 5 minutes when it changed (not while typing) and when the app exits (`RunEvent::Exit`). The status has `replay`; the status bar says "… from the saved index and the journal in … s".

**Tests**

- Engine (141 in the library, 1 new, 3 extended): the record column through a snapshot and a compaction; parts with a record or sequence column of the wrong length are refused; maps rebuilt from a scanned store, from a two-volume store (each volume, and one volume alone) and from a store loaded from a snapshot equal the scan's maps; the round of changes of M1.6 applied to the loaded store through the rebuilt map gives the rows and metadata of a fresh scan, and after a compaction the map rebuilt again still matches.
- App core (16, 4 new) with the `FakeSource`: first start reads and saves, a change is published and saved with checkpoint 1001; the next start replays (no scan, follows from 1001, the change is there) and further changes (new file, delete, rename) apply through the rebuilt maps. A new journal id reads the volume again and saves the new id; a checkpoint before the journal's first USN reads it again; `JournalGone` on the first follow reads it again and follows from the new position; a crawled snapshot (no journal) is read through the service.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 141, app 16 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npm --prefix ui run typecheck`, `npm --prefix ui test` | Exit 0; 14 tests |

**Live test** (2026-12-09, this machine, C: only; release build, the user added it to the allowlist in an elevated terminal, the runs themselves were unelevated: `GlassFinder.exe --benchmark=<file> --linger=0`)

| Run | Start (`ui.indexAtStart`) | End of the run (`status`) |
|---|---|---|
| 1: snapshot from M1.6 without record numbers | stderr "reading the volumes again: the saved index has no MFT record numbers"; MFT read through the service, ready after 2.61 s, 1 532 883 entries; snapshot load 64 ms | 1 540 110 entries, 7 316 live changes; saved on exit (115.2 MB, before 106.2 MB) |
| 2: replay | `replay: true`, ready and followed after **0.51 s**, 1 540 110 entries; snapshot load 49 ms | 1 540 129 entries, 322 live changes |
| 3: replay | `replay: true`, ready and followed after **0.43 s**, 1 540 129 entries; snapshot load 59 ms | 1 540 128 entries, 184 live changes |

- Typing (keystroke to painted rows, 3 runs): p50 22.8 / 22.9 / 23.2 ms, p95 35.0 / 36.1 / 36.8 ms, max 61–63 ms; private bytes at the end 364–366 MB, working set 289–291 MB (M1.6: 355 MB private).
- The replay time is counted from the start of indexing: snapshot load (about 50 ms), the volume list from the service (a pipe connection and its client check), rebuilding the maps and cloning the store. It was not broken down further.
- The record column costs 4 bytes per entry: about 6 MB per copy of the store for C: (the app holds two copies while following) and the same on disk.

**Not verified**: that a replayed index equals a fresh MFT read of C: entry by entry (the counts of consecutive runs agree; the engine tests check it on volume images); a replay after a long time off (a journal that wrapped, so the fallback ran only in tests); other drives than C:; a start right after a reboot; the GitHub Actions run and the tests on Linux (only clippy for the Linux target ran locally).

### M1.8 Benchmarks

Built 2026-12-09. Results and how to run them: [BENCHMARKS.md](BENCHMARKS.md).

**Built**

- `criterion` 0.7.0 (Apache-2.0 OR MIT, without its default features: no plotting, no rayon; 0.8 needs a C compiler for its `alloca` dependency, which broke the Linux clippy check on Windows) as a dev-dependency of `gf-engine`, and `crates/engine/benches/engine.rs`: store build and sort data build, the ten benchmark queries of M1.3 and the refinement, sort switches (every entry and the results of `rep`, by name, path, size and date), snapshot save and load. `GF_BENCH_ENTRIES` sets the tree size (1M by default).
- Example `bench_report`: the same operations timed 100 times each with p50, p95 and p99, bytes per entry in memory and in the snapshot file, build rate, save and load times, printed as the Markdown tables of BENCHMARKS.md.

**Results** (2M synthetic entries, details in BENCHMARKS.md)

| Phase 1 exit criterion | Result |
|---|---|
| 10 queries under 20 ms p95 at 2M | 9 of 10, the slowest 7.5 ms (OR); `regex:` 24.3 ms (known since M1.3, prefilter planned with M3.1) |
| Cold start under 1 s | snapshot load 41–42 ms at 2M; the app on C: searchable and followed 0.43–0.51 s after indexing starts (M1.7); file in the Windows cache |
| At most 100 bytes per entry on disk | 56.7 (synthetic); 75 on C: |
| This PC's NTFS volumes through the service | C: |

- Found: sorting every entry by size or date takes 65–69 ms at 2M and 423–444 ms at 5M (a comparison sort; name and path use the saved order and take about 1 ms). Size and date rank columns are the open part of M1.4. (Done the same day in M1.4: about 1 ms; BENCHMARKS.md was measured again.)
- Criterion's means are up to 40% above `bench_report`'s medians for the same operations (it runs each one for seconds without pause); both are recorded.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo run --release -p gf-engine --example bench_report` | Tables in BENCHMARKS.md, about 5 minutes |
| `cargo bench -p gf-engine` | 25 benchmarks at 1M, about 4 minutes |

**Not verified**: a cold start after a reboot; the time from process start to a visible window; the criterion suite at 2M and 5M; the GitHub Actions run and the tests on Linux.

## Phase 2: Tauri shell and plain results list

Brought forward ahead of M1.4 to M1.8 at the user's request (2026-12-08), together with the parts of M1.4 and M1.5 it needs: the folder crawler as the data source and sorting with row windows.

| Milestone | Status | Date | Commit |
|---|---|---|---|
| M2.1 Shell | Done locally | 2026-12-08 | `49a36dc`, `c2f2986`, `9ae7600` |
| M2.2 Results list | Done locally | 2026-12-08 | `9ae7600` |
| M2.3 Basics | Mostly done: open, open path, copy full path, tray icon, global hotkey, single instance; shell icons through `gficon://` open (plain file and folder glyphs for now) | 2026-12-08 | `49a36dc`, `c2f2986`, `9ae7600` |
| M2.4 Measurements | Partly done: keystroke-to-paint latency, scroll frame times, process memory with the window open (built-in benchmark); memory with the window hidden or the WebView released, and 120 Hz frame times open | 2026-12-08 | `583c8db` |
| Packaging (interim) | Setup and `install.ps1` install the app with a Start menu shortcut | 2026-12-08 | `1510458` |

### What was built

- **Crawler** (`gf_engine::source::crawler`): every folder is a task on a dedicated rayon pool (2 × CPUs threads, at most 32); `std::fs::read_dir` (FindFirstFileExW, metadata from the listing) sends one batch per folder to a collector that feeds `StoreBuilder`. Links and junctions are listed as folders but not followed. Progress counters, a cancel flag, and partial stores built from a clone of the builder (first after 0.75 s, then at doubling intervals up to 8 s) so the window can search before the crawl ends. Roots are the fixed drives (`gf_winapp::fixed_drives`), named `C:` as in Everything.
- **Sorting and rows** (`gf_engine::results`): `SortIndex` (name order, name rank, path order; 12 bytes per entry, built in about 0.4 s for 1.3M entries). Name and path sorts filter the precomputed order through the result bitset (or sort small results by rank); size and date re-sort stably. `SortedResults::rows(start, count)` returns name, folder path, folder flag, size (folder sizes for folders) and date modified. Name order is case-insensitive then exact bytes, an interim choice until D-018.
- **App core** (`src-tauri/src/core.rs`, platform-independent, tested on a temporary folder tree): one immutable `Index` behind an `Arc`, swapped on every (partial) build; searches serialised and cancelled through `SearchEpoch`, refined through `Searcher`; each finished search is a `View` with an id that row requests name; after an index change the last search runs again and is sent as `results_changed`.
- **Shell** (`src-tauri/src/app.rs`): commands `search`, `get_rows`, `get_status`, `open_result`, `full_path`, `rebuild_index`, `ui_ready`, `hide_window`, `app_info`, `benchmark_done`; events `results_changed`, `index_status` (every 250 ms while indexing), `focus_search`. The window is created in code (hidden until the UI is ready, so no white flash); WebView2 data in `%LOCALAPPDATA%\GlassFinder\WebView2`. Closing hides to the tray (Show, Rebuild index, Exit; left click toggles). `Ctrl+Alt+Space` toggles the window (registration failure is reported in the status bar tooltip, not fatal). A second start focuses the running window. `--startup` starts in the tray. Open uses `ShellExecuteW`, open path `SHOpenFolderAndSelectItems`, each on its own COM thread (`gf-winapp`). The executable carries the Glass Finder icon through `tauri-build` (bundle icons generated with `tauri icon` from `assets/icon/glassfinder.svg`; the `.ico` is the existing `assets/icon/glassfinder.ico`).
- **UI** (`ui`): React 19, TypeScript strict (plus `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`), Zustand, Tailwind 4, light and dark following Windows. Search on every keystroke with stale replies dropped; Match Case, Whole Word, Path and Diacritics toggles. Fixed-row-height virtualizer (22 px rows) that caps the scroll height at 8 million pixels and scales positions onto the full list, so 2M+ rows stay reachable; row-window cache of 128-row blocks (at most 96 kept, the farthest dropped), the old rows stay visible while an index change refetches. Click-to-sort headers, status bar (count, indexing progress, search and sort time, keystroke latency with p50/p95, memory, Rebuild), context menu, keyboard handling as in the README.
- **Benchmark** (`--benchmark=<file>`): waits for the index, types ten searches letter by letter into its own search box (same code path as typing, 80 ms between keys, each key waits for its results to be painted), scrolls the full list (300 frames at 20 rows per frame, then 120 jumps to far positions), writes JSON and exits. It never sends input to other programs; the window is topmost and does not take the focus. (An earlier attempt drove the window with `SendKeys` from a script; when the window hid on Escape the keys went to another application, so that approach was dropped.)

### Commands and results (Windows 11, Rust 1.100.1, Node 26.13, 12 threads, warm `target`)

| Command | Result | Time |
|---|---|---|
| `cargo fmt --all --check` | Exit 0 | 0.4 s |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0, no warnings | 2.2 s (warm) |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 | 1.1 s (warm) |
| `cargo test --workspace` | Exit 0; 141 passed, 2 ignored (new: 7 crawler, 6 results, 9 app core and switches, 2 `gf-winapp`) | 72 s including the build |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` (duplicate-version warnings from Tauri's tree) | 5 s |
| `npm run typecheck` / `npm test` / `npm run build` (in `ui`) | Exit 0; 14 vitest tests passed; bundle 240 kB JS (76 kB gzip), 15 kB CSS | 1.1 s / 6 s / 1.3 s |
| `cargo build --release -p glass-finder --features custom-protocol` | `GlassFinder.exe` 12.4 MB | 2 min 4 s cold, about 40 s incremental |
| `installer/build-installer.ps1` | `GlassFinderSetup-0.1.0.exe` built with both programs | about 1 min |
| Test install: `GlassFinderSetup-0.1.0.exe /VERYSILENT /CURRENTUSER` (default tasks), then the Start menu shortcut | Exit 0; `GlassFinder.exe`, `gf.exe` and the uninstaller in `%LOCALAPPDATA%\Programs\Glass Finder`; shortcut `Glass Finder.lnk` in the Start menu; Run value `"…\GlassFinder.exe" --startup`; folder added to the user `PATH`. The shortcut opened the visible "Glass Finder" window (1115 × 717), 132 MB working set after indexing; a second start through the shortcut left a single running copy | setup a few seconds |

**Crawl** (`crawl_measure`, release, C: only, NVMe, 2026-12-08)

| | Result |
|---|---|
| Entries | 1 259 642 (264 659 folders, 994 983 files); 575 folders could not be listed (access denied) |
| First crawl after a while (cold cache) | 38.3 s (33 000 entries/s) |
| Repeated crawl (warm cache) | 4.8 s with 12 threads, 5.7 s with 24 (the default), 5.9 s with 32 |
| Store | 72.2 MB, 57.3 bytes per entry (real names are longer than the synthetic tree's) |
| `SortIndex::build` | 0.36–0.68 s, 18.5 MB (14.7 bytes per entry) |

**App benchmark** (`GlassFinder.exe --benchmark=…`, release, window 1100 × 680 at 150 % scaling, 60 Hz display, C: with 1 304 668 entries, indexed by the app in 8.0 s including the partial stores)

| Search typed | Keys measured | Keystroke to painted rows p50 / p95 / max | Engine search max | Results at the end |
|---|---|---|---|---|
| `report` | 6 | 18.5 / 27.6 / 27.6 ms | 6.1 ms | 1 586 |
| `notepad.exe` | 11 | 23.3 / 32.8 / 32.8 ms | 7.2 ms | 25 |
| `system32 dll` | 12 | 21.9 / 30.5 / 30.5 ms | 6.9 ms | 0 |
| `*.mp3` | 5 | 18.6 / 65.4 / 65.4 ms | 37.3 ms (`*` alone matches everything) | 79 |
| `windows\fonts` | 13 | 27.9 / 33.9 / 33.9 ms | 9.9 ms | 609 |
| `config\|setup` | 12 | 22.8 / 32.7 / 32.7 ms | 8.9 ms | 10 879 |
| `photo !jpg` | 10 | 22.1 / 29.6 / 29.6 ms | 6.2 ms | 1 298 |
| `readme` | 6 | 24.8 / 33.4 / 33.4 ms | 7.1 ms | 4 038 |
| `invoice` | 7 | 23.3 / 28.9 / 28.9 ms | 7.3 ms | 29 |
| `regex:^read.*\.md$` | 18 | 27.2 / 40.8 / 40.8 ms | 17.4 ms | 3 573 |
| **All 100 keystrokes** | 100 | **23.4 / 34.0 / 65.4 ms** (mean 24.0) | | |

- Keystroke-to-paint is measured from the input event to the animation frame after the visible rows were rendered. The engine's part (search plus sort) is usually under 10 ms; the rest is the IPC round trips (`search`, then `get_rows`), React rendering and waiting for the next 60 Hz frame (up to 16.7 ms). 62 of 100 keys were refinements of the previous results.
- Scrolling over all 1 304 668 rows: steady (20 rows per frame) 300 frames, p50 16.7 ms, p95 16.8 ms, max 17.5 ms, 1 frame over 17 ms, no frame drawn with placeholder rows; jumps to far positions every frame: 120 frames, p95 16.9 ms, 6 over 17 ms, 1 frame with placeholders. Every frame met the 60 Hz display's refresh; the 120 fps target needs a 120 Hz display to measure.
- Memory with the window open after the benchmark: `GlassFinder.exe` working set 125 MB, private 105 MB (index 93 MB of it: store plus sort data for 1.3M entries). WebView2: 6 processes, 559 MB working set summed (shared pages counted in each process) and 362 MB private. That is well above the 80–120 MB ARCHITECTURE 3.4 expected; to be investigated with M2.4 (hidden window, releasing the WebView).

**Not verified here**

- The setup was installed and started from the Start menu (table above), but uninstalling it, the autostart at sign-in (the Run value is written; a sign-in was not done) and `install.ps1` end to end were not run.
- The tray menu, the global hotkey, bringing the window forward on a second start, open, open path and copy were not exercised by hand (the benchmark covers search, sorting and scrolling only; the second start was only checked to leave one copy running).
- The GitHub Actions run, including the new `ui` job, and the Linux tests (only clippy for the Linux target ran locally).

**Notes**

- Without the service, the index does not follow changes after the crawl: every start crawls again (about 8–10 s warm, 40 s or more after a reboot), and **Rebuild index** picks up changes. Since M1.7 the start shows the saved index while that crawl runs. With the service installed (M1.6) the app reads the MFTs and follows changes live.
- Escape hides the window when the search box is empty (and clears it otherwise).
- The crawler uses 2 × CPUs threads; on this NVMe disk 12 threads were slightly faster warm, while the cold case benefits from more outstanding I/O. Not tuned further.

## Phase 3: Full Everything parity

Started 2026-12-09, right after M1.4. M3.1 (full grammar, estimated 7 units, about 200 open PARITY items in section 1) is split into parts, each with its own tests and commit:

| Part | Scope | Status |
|---|---|---|
| M3.1a Values and indexed columns | Comparison and range syntax, sizes, dates, attributes; `size:`, `dm:`, `dc:`, `da:`, `attrib:`, `ext:`, `extension:` | Done locally, 2026-12-09 |
| M3.1b Names and the tree | `name:`, `stem:`, `full-path:`, `len:`/`name-length:`, `full-path-length:`, `depth:`, `parent:`, `location:`, `ancestor:`, `root:`, `child:`/`descendant:`/`sibling:` and their counts, `empty:`, `file-id:` | Done locally, 2026-12-09 |
| M3.1c Value syntax, rest | Date parts (`dmyear:` ...), durations, `metric:`, named-size thresholds, `size-on-disk:`, ordinal and wildcard dates, locale order | Done locally, 2026-12-09, without the INI thresholds and `size-on-disk:` (moved to M3.6 and M3.1e) |
| M3.1d Modifiers, entities, macros, regex options | The remaining modifiers of PARITY 1.4 and 1.5, entities, `$0:` substitution, filters and macros as far as the grammar needs them | Done locally, 2026-12-10, without `$property:` substitution, `$0:` captures, the global regex toggle and user filters (moved to M3.1e, M3.6 and later) |
| M3.1e Property catalog | The property table generated from the ES headers (418 ids, 572 names); every property a function, a column and a sort key; gathering properties that are not indexed (with M3.7) | Done locally, 2026-12-10, without gathering (M3.7) and the app's columns (M3.4) |

| Milestone | Status | Date | Commit |
|---|---|---|---|
| M3.1 Full grammar | Parts a (values and the indexed columns), b (names and the tree), c (the rest of the value syntax), d (modifiers, entities, macros) and e (the property catalog) done locally | 2026-12-10 | the M3.1a to M3.1e commits |
| M3.2 Oracle | Done: a (the harness: IPC3 client, oracle tree, 660-query corpus, golden format, runner, comparison test), b (the golden file from the reference copy, 149 differences) and c (136 differences resolved in the engine, 13 recorded as decisions; Everything's name order D-018); follow-up: collation keys bring the sort build back to 0.4 s at 2M | 2026-12-11 | the M3.2a to M3.2c commits and the collation-key commit |
| M3.3 Search features | Done locally: filters, bookmarks, user macros, search and run history in Everything's CSV files, the global regex toggle, Advanced Search, highlighting options; menus, dialogs and shortcuts in the UI | 2026-12-11 | f4b2b76 |
| M3.4 Results view | Done locally: any column, secondary and tertiary sorts, sort-mix, columns shown, moved, resized and saved, size formats, multi-selection, type-ahead, selection size in the status bar, editable keyboard shortcuts, Edit, View and Tools menus | 2026-12-11 | b0dac5c, 6e556f2 |
| M3.5 File actions | Done locally: copy, cut and paste of files, Recycle Bin and permanent delete, rename in place, Advanced Rename, Copy To, Move To, Properties, the Explorer context menu, drag out, undo, export in eight formats, open commands | 2026-12-12 | 01f81b0 |
| M3.6 Options | Done locally: the Options dialog with twelve pages from one list, checks on both sides, Restore Defaults, Advanced, export and import; search, view, theme, scale, tray, hotkey and Home settings applied | 2026-12-12 | fb0bbd1 |
| M3.7a Indexing options | Done locally: drive choice by family and per drive, folder indexes, file lists and exclusions in the index plan; Volumes, Folders, File Lists and Exclude pages | 2026-12-12 | 641c37a |
| M3.7b Monitoring and rescans | Done locally: watched folder indexes, file lists and crawled drives, rescan schedules, Rescan Now and Rescan All Now; replay replaces extra roots by id | 2026-12-12 | 8702ff5 |
| M3.7c File lists | Done locally: Open and Close File List (Ctrl+O), the File List Editor, File > Exit (Ctrl+Q) | 2026-12-12 | f779231, 3f07f6b |
| M3.7d Recent changes and the index journal | Done locally: recent changes, the Index Journal, Pause Updates and Update Indexes, the Index menu | 2026-12-12 | bf51797 |

### M3.1a Values and the indexed columns

Design: ARCHITECTURE 3.3, "Decisions made in M3.1 (first part)". PARITY items marked "M3.1a" (CMP, SIZE, DATE, ATTR, FN-001 to FN-003, FN-010, FN-042, FN-043, FN-060); decisions D-040 (comparisons), D-041 (extensions), D-042 (relative dates and the locale).

**Built**

- `query::lex`: a function table (`size`, `dm`/`date-modified`, `dc`/`date-created`, `da`/`date-accessed`, `attrib`/`attributes`/`attr`, `ext`, `extension`), `scan_function`, and `scan_value` (leading `<`, `>`, `=`, `!` belong to the value; `<` is literal in it).
- `query::parse`: `Expr::Function(FunctionTerm)`; `Node::Number { property, values }`, `Node::Attributes`, `Node::Extension`, `Node::Nothing`; `resolve_at` with a `DateContext` (`resolve` creates the system context only when a date value needs it).
- `query::value`: `ValueSet` and the comparison syntax (`=`, `==`, `<`, `<=`, `>`, `>=`, `!=`, `!`, `a..b`, `a-b`, `;` lists, `unknown`, empty = non-zero); sizes (bytes, `KB` to `EB`, `KiB` to `EiB`, single letters, decimals with a unit, named sizes); dates in local time (constants, month and weekday names, `this`/`last`/`prev`/`next`/`coming`/`past`/`in-the-last` with an optional count and hyphens, `N<unit>`, ISO extended and basic, `YYMMDD`, `YYYY`, `YY`, `MM/YYYY`, `a/b/c` by date order, Excel serials, FILETIMEs, times to fractions of a second); attributes (17 letters, decimal and hex, `!`, `;`); extensions.
- `query::plan`, `query::eval`: number and attribute nodes scan the column (cost class 2); `ext:` compares ASCII extensions byte by byte. `Nothing` folds away. A number term narrows another of the same property when its values are a subset.
- `query::naive` evaluates the new nodes from the store's per-entry getters and its own regex for `ext:`; `naive::evaluate_at` and `Query::parse_at` take a fixed date context.
- `bench_report` measures `size:`, `dm:`, `ext:` and a combination.
- Dependency: `jiff` 1.1 (MIT or Unlicense; time zones; already in the lock file through Tauri), declared in `[workspace.dependencies]`.

**Tests**

- Engine library 174 (21 new): value parsing (units and precision, named sizes, every comparison, ranges, lists, unknown, invalid values, subsets; attributes; extensions; date constants and names, relative dates including a Sunday week start, absolute forms and invalid ones, a UTC+1 zone around midnight, date comparisons), the lexer's function and value scanning, parsing and resolving function terms, and evaluation over a store with sizes, dates and attributes, each query checked against the naive evaluator (`query::function_tests`).
- `query_model` (proptest): random queries now include 33 function terms and the stores index every column; 400 cases passed locally (64 by default).

**Results** (2M synthetic entries, `bench_report --runs=30`, mains power): `size:>1mb` 0.9 / 1.0 ms p50 / p95, `dm:2020..2021-06` 1.5 / 1.7 ms, `ext:jpg;png;gif` 5.7 / 5.9 ms (12.2 ms before the ASCII comparison), `ext:pdf size:>100kb report` 4.0 / 4.2 ms. Other queries unchanged.

**Commands and results** (Windows 11, Rust 1.100.1, Node 26.13, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 174 |
| `PROPTEST_CASES=400 cargo test -p gf-engine --test query_model` | 4 passed |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npm --prefix ui run typecheck`, `npm --prefix ui test` | Exit 0; 15 tests |

**Limits**

- The app indexes size and date modified only (`ColumnConfig::DEFAULT`, as Everything's defaults), so in the app `dc:`, `da:` and `attrib:` find nothing but `unknown`. Everything reads such values from disk when asked; Glass Finder will with property gathering (M3.1e, M3.7).
- Week start and date order are fixed (Monday, day-month-year) until the Options read the Windows locale (M3.6).
- Not verified: every meaning marked VERIFY (D-040 to D-042) against the reference copy (M3.2 oracle); the functions in the app on C:; the GitHub Actions run and the tests on Linux.

### M3.1b Names and the tree

Design: ARCHITECTURE 3.3, "Decisions made in M3.1 (second part)". PARITY items marked "M3.1b" (FN-012 to FN-016, FN-030 to FN-041, FN-046, FN-050 in part); decision D-043 (values of the tree functions).

**Built**

- `query::lex`: 38 more function names (`name`, `stem`, `full-path`, `location`/`loc`, `parent`, `parent-name`, `ancestor`, `ancestor-name`, `root`, `child`, `descendant`, `sibling` and their `-file`/`-folder` forms, `empty`, `name-length`/`namelen`/`len`, `full-path-length`/`fullpathlen`, `parent-count`/`depth`/`parents`, the six count functions, `file-id`/`frn`, `parent-file-id`/`parentfrn`).
- `query::parse`: `Node::Stem`, `Node::Relation { relation, inner }` (`Relation::Parent`, `Ancestor`, `Child`, `Descendant`, `Sibling`), derived `NumberProperty` kinds; `name:` and `full-path:` resolve to text terms with a forced target; `root:` and `empty:` to derived numbers.
- `query::plan`, `query::eval`: relation passes (bitsets computed before the scan), the count pass, per-entry derived numbers, `stem:` with a name prefilter.
- `query::naive` computes every relation and number the slow way (a children map, parent walks, UTF-16 via `encode_utf16`), independently of the bitset code.
- `bench_report` measures `stem:`, `parent:`, `child:`, `descendant-count:` and `depth:` with a term.

**Tests**

- Engine library 179 (5 new): every function over the test tree, each checked against the naive evaluator, and the tree functions after moves (`query::tests::fn_*`, `tree_functions_follow_edits`).
- `query_model` (proptest): 40 more function terms; the synthetic stores now carry MFT record and sequence numbers, so `file-id:` is compared too. 400 cases passed locally.

**Results** (2M synthetic entries, `bench_report`, mains power, p50 / p95): `stem:report` 4.4 / 5.0 ms, `parent:c:\users` 5.0 / 5.6 ms, `child:*.mp3` 4.8 / 6.1 ms, `descendant-count:>1000` 8.7 / 10.2 ms, `depth:4 report` 3.0 / 3.6 ms. Other queries unchanged.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 179 |
| `PROPTEST_CASES=400 cargo test -p gf-engine --test query_model` | 4 passed |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |

The UI is unchanged, so its checks were not run again.

**Limits**

- `sibling:` without `$stem:` substitution (done in M3.1e); the 1.5 `len:` modifier form (`len:title:5`, MOD-020) and `fsi:` are open.
- Counts and relations are computed for every search, not cached; a `descendant-count:` term costs about 9 ms at 2M on each keystroke.
- Not verified: D-043 against the reference copy (M3.2 oracle); the functions in the app on C:; the GitHub Actions run and the tests on Linux.

### M3.1c The rest of the value syntax

Design: ARCHITECTURE 3.3, "Decisions made in M3.1 (third part)". PARITY items marked "M3.1c" (FN-001 to FN-003 completed, DATE-007, DATE-008, DATE-015, DATE-016 to DATE-019 in part, SIZE-003, MOD-026); decision D-044, D-042 updated.

**Built**

- `query::value::parts`: `DatePart` (year, month, day, day of week, hour, time, date), part values with month and weekday names, `10am`/`2pm`, ordinal days, times of day with their precision; `LocalOffsets` (the zone's offsets from 1900 to 2200 with a bucket index); `wildcard_date`.
- `query::value::duration`: `parse_duration` (units, clock form, ISO 8601 designators and alternative forms, the five named lengths).
- `query::lex`: 48 date-part function names (`dmyear`, `date-modified-year`, `dmdow`, `dmdayofweek` ... for `dm`, `dc` and `da`) and the `metric:` modifier.
- `query::parse`: `Node::DatePart`; wildcard date values resolve to ANDs of parts; `metric:` reaches size values; the system date context takes the week start and date order from `SearchOptions`.
- `query::plan`, `query::eval`: `PNode::DatePart` (cost class 22, after name scans). `query::naive` splits dates through `jiff`'s calendar instead.
- `gf-winapp`: `date_locale` and `field_order` (`GetLocaleInfoEx`; feature `Win32_Globalization`); the app passes them in every search's options.
- `bench_report` measures `dmyear:`, `dmdow:` with `dmtime:`, a wildcard date and `dmyear:` with a term.

**Tests**

- Engine library 189 (10 new): part values and their errors, parts of FILETIMEs in two zones, the offset table against `jiff` (1850 to 2230, Central European rules), wildcard dates, durations, metric sizes; evaluation of every part function, wildcard dates, parts one hour west of UTC and `metric:`, each against the naive evaluator.
- `gf-winapp` 5 (2 new): date pattern orders; the locale is read on Windows.
- `query_model` (proptest): 20 more function terms, and random week starts and date orders in the options. 400 cases passed locally.

**Results** (2M synthetic entries, `bench_report`, on battery power, p50 / p95): `dmyear:2015..2018` 7.9 / 9.3 ms, `dmdow:saturday;sunday dmtime:9pm..11pm` 5.4 / 6.2 ms, `dm:*-12-25` 7.8 / 9.0 ms, `dmyear:2020 report` 5.3 / 5.9 ms. Other queries within about 0.5 ms of the table. To be measured again on mains power.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 189, `gf-winapp` 5 |
| `PROPTEST_CASES=400 cargo test -p gf-engine --test query_model` | 4 passed |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |

The UI is unchanged, so its checks were not run again.

**Limits**

- Named-size thresholds from the INI (SIZE-006) wait for the Options (M3.6); `size-on-disk:` (SIZE-007, FN-011) for the allocation size as a gathered property (M3.1e, M3.7).
- Durations have no property to search yet (`length:` with M3.1e).
- The locale is read once when the app starts; a change in the Windows settings takes effect after a restart.
- The app indexes date modified only, so `dc*:` and `da*:` parts find nothing but `unknown` there (as in M3.1a).
- Not verified: D-044 against the reference copy (M3.2 oracle); the functions in the app on C:; the benchmark on mains power; the GitHub Actions run and the tests on Linux.

### M3.1d Modifiers, entities, macros, regex options

Design: ARCHITECTURE 3.3, "Decisions made in M3.1 (fourth part)". PARITY items marked "M3.1d" (SYN-009, SYN-011, SYN-014, WC-006 in part, WC-008, OPT-005 to OPT-008 in the engine, MOD-003, MOD-004, MOD-008, MOD-009, MOD-021, MOD-027, MOD-030, MOD-035, MOD-036, MOD-039, RX-007, HL-003, FLT-002 in part, FLT-003, FLT-009); decision D-045.

**Built**

- `query::text`: `Folding` drops punctuation (`is_punctuation`) and white space when asked; `Words` (word edge at the start, the end or both); `Syntax` (wildcards, the extended set, `star-all:`); `Token::Digit` and `Token::Class`; `LITERAL_MARK` for entity-made characters; `Pattern::compile` with all of it (`Pattern::new` stays for the old callers).
- `query::lex`: 14 modifier kinds (`prefix:`, `suffix:`, `ignore-punctuation:`/`nopunc:`, `ignore-whitespace:`/`nows:`, `star-all:`, `no-highlight:`, `dot-all:`, `multi-line:`, `ungreedy:`, `and-precedence:`, `or-precedence:`, `no-reorder:`, and `ascii:`, `utf8:`, `global:`, `no-fast-regex:` accepted); the six macros as functions (`audio:`, `zip:`, `doc:`, `exe:`, `image:`/`pic:`, `video:`); `scan_entity` (SYN-014).
- `query::parse`: the new `TextSpec` fields with `folding()`, `words()`, `syntax()` and `pattern()`; the macros' extension lists; `?and-precedence:`/`?or-precedence:` parse the text again.
- `SearchOptions`: `match_prefix`, `match_suffix`, `ignore_punctuation`, `ignore_whitespace` (default off; the app does not set them yet).
- `query::plan`: `build(node, reorder)` for `?no-reorder:`; the name scan looks for the literal's rarest byte when the fold drops characters (`rarest_byte`); `stem:` without the name prefilter then; the regex flags; `AsciiExtensions` (binary search over an `ext:` list). `query::naive`: its own regex for classes, digits, `star-all:` and entity marks.
- `results::highlight`: `no-highlight:`, the word-edge rules per side, marks that end at the last character a match used.
- `bench_report` measures `prefix:`, `nopunc:`, extended wildcards, an entity, `audio:` and `?no-reorder:`.

**Tests**

- Engine library 206 (17 new): ignored characters and the ASCII byte loop against `fold_char`, word edges per side, the extended set (ranges, negation, `]` and `-` as members, unclosed `[`), `star-all:` and entity marks; the modifier table and entities in the lexer; evaluation of every new modifier, entities, macros, precedence and `no-reorder:`, accepted modifiers, regex flags and highlighting, each against the naive evaluator.
- `query_model` (proptest): 14 more modifiers, 14 extended-wildcard, `star-all:` and entity terms, 7 macro terms, the four new options, and `&`, `[`, `]` in the random text. 400 cases passed locally.

**Results** (2M synthetic entries, `bench_report`, on battery power, p50 / p95): `prefix:rep` 4.4 / 4.8 ms, `nopunc:reportfinal` 18.6 / 19.2 ms (52.6 ms before the rarest-byte scan and the byte checks), `wildcards:*[0-9]#.mp3` 10.2 / 10.6 ms, `report&sp:final` 3.9 / 4.1 ms, `audio:` 10.8 / 11.3 ms (14.5 ms before the binary search), `?no-reorder: report final pdf` 4.5 / 4.8 ms. Other queries within about 1 ms of the table. To be measured again on mains power.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 206 |
| `PROPTEST_CASES=400 cargo test -p gf-engine --test query_model` | 4 passed |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |

The UI is unchanged, so its checks were not run again.

**Limits**

- Not built: `$stem:` substitution and `no-substitute:` (FN-040, MOD-034), `$0:` captures (RX-008), the global regex toggle (OPT-009, RX-002), user filters and macros, `and-filter:`/`or-filter:` and the filter UI (FLT-004 to FLT-008, MOD-037, MOD-038; M3.6), content modifiers, `::` (SYN-017), the 1.5 `len:` modifier form (MOD-020), `\` escapes in the extended wildcard set (D-045).
- The four new options have no menu items yet (M3.6); `regex:` with `ignore-punctuation:` ignores the fold (a regex sees the raw name).
- Not verified: D-045 against the reference copy (M3.2 oracle); the modifiers in the app on C:; the M3.1c and M3.1d benchmarks on mains power; the GitHub Actions run and the tests on Linux.

### M3.1e The property catalog

Design: ARCHITECTURE 3.3, "Decisions made in M3.1 (fifth part)". PARITY 1.10 (the catalog paragraph), FN-040, FN-091 in part, and notes on SIZE-007, FN-011, FN-101 and COL-003; decision D-046.

**Built**

- `gf_engine::props`: `catalog.rs`, generated by `examples/gen_props.rs` from `Everything3.h` and `property_name_to_id_macro.h` (ES 1.1.1.40, MIT, credited in the file): 418 properties with id, header constant, display name, value type and kind, the 572 names as sorted search keys, and a constant per id (`props::ids`). `lookup` (case and `-` ignored), `info`, `all`, `names`, `source` (where the engine gets a value) and `function` (the search function of a name).
- Every catalog name is a function: after the function table, `lookup_function` tries the catalog. Names of computed properties map to the engine's functions; three derived numbers are new (`name-length-in-utf-8-bytes:`, `path-and-name-length-in-utf-8-bytes:` and their aliases, `sibling-count:`, `sibling-file-count:`, `sibling-folder-count:`). The others are `Function::Property`: values are read by kind (number, size, date, duration) and, since nothing is gathered yet, the term is every entry for `unknown` and nothing otherwise.
- `props::Column`: a property's value for any entry and a sort (unknown last, text ignoring case, ties by name), for all 418 properties.
- `props::Template` and `Node::SiblingTemplate`: `$stem:` and other `$property:` references in `sibling:` values (FN-040), with a per-query pass that builds a hash table or the children per folder (`Prep::SiblingTemplate`), a per-entry test in the parallel phase (`PNode::SiblingTemplate`), and the naive evaluator's own per-sibling test.
- `bench_report` measures a property that is not gathered, `sibling-count:`, the UTF-8 path length and `sibling:$stem:` with and without wildcards.

**Tests**

- Engine library 215 (9 new, `props::tests`): the catalog against the headers (counts, ids, kinds), name lookup, the committed file against a fresh generation (when the local headers exist), every name as a function, properties without values, the computed properties, `$stem:` in `sibling:` (literal expansions, wildcards, case, kinds), templates, columns and their sorts; query results against the naive evaluator.
- `query_model` (proptest): 17 property terms (not gathered, computed, `sibling:$stem:` forms). 400 cases passed locally.

**Results** (2M synthetic entries, `bench_report`, on battery power, p50 / p95): `width:>1000` (not gathered) 0.3 / 0.3 ms, `sibling-count:<3` 8.9 / 9.5 ms, `path-and-name-length-in-utf-8-bytes:>100` 8.8 / 9.8 ms, `ext:jpg sibling:$stem:.raw` 31.2 / 32.3 ms (242 ms as a whole-store pass with SipHash, 58 ms as a per-entry test on the JPEGs, 31 ms with only the names that end in `.raw` in the table), `sibling:$stem:.*` 253.7 / 272.1 ms (every entry is expanded and the whole store sorted by folder and name; listing the children per folder instead did not finish in minutes, because large synthetic folders made it quadratic). Other queries within about 0.5 ms of the table. To be measured again on mains power.

**Commands and results** (Windows 11, Rust 1.100.1, 12 threads, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-engine` library 215 |
| `PROPTEST_CASES=400 cargo test -p gf-engine --test query_model` | 4 passed |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |

The UI is unchanged, so its checks were not run again.

**Limits**

- No property values are gathered yet (M3.7): `size-on-disk:`, `length:`, `width:` and the other 390-odd properties match `unknown` only. Text properties that are not computed match nothing.
- Not built: `$0:` captures (RX-008), substitution outside `sibling:` (`exists:`, FN-049), `no-substitute:` (MOD-034), the 1.5 `len:` modifier form (MOD-020), the app's property columns and the Add Columns dialog (M3.4).
- Not verified: D-046 against the reference copy (M3.2 oracle); the M3.1c to M3.1e benchmarks on mains power; the GitHub Actions run and the tests on Linux.

### M3.2a The oracle harness

Design: ARCHITECTURE 11.1; decision D-047. M3.2 is split: a (the harness, this part), b (running the reference copy of Everything to write the golden file, after the PLAN checkpoint's approval), c (working through the differences, the name sort order D-018).

**Built**

- `gf_testkit::oracle::ipc`: the IPC3 messages of Everything 1.5 after ES 1.1.1.40 (MIT, credited): header, variable-length sizes, the search request, the reply reader across messages and the result list (folder flag and full path per item).
- `gf_testkit::oracle::client` (`cfg(windows)`): finds an instance's pipe by listing `\\.\pipe\`, opens it as a file, and offers `version`, `is_db_loaded` and `search`. No `unsafe`.
- `gf_testkit::oracle::tree`: the 20 000-entry synthetic tree and 88 probe entries under `P:` (case outside ASCII, diacritics, punctuation, wildcard characters in names, dots, siblings, the tree) as one EFU file list, with row paths, folder flags and an FNV-1a hash; `with_spec` builds it on a smaller synthetic tree.
- `gf_testkit::oracle::corpus` and `crates/testkit/oracle/corpus.txt`: 660 queries (generated once from the `query_model` lists, the synthetic vocabulary and the probes, then committed as text), with the Search menu toggles in braces.
- `gf_testkit::oracle::golden`: the golden file format (header with Everything's version, the tree's hash and rows, the time zone and clock; per query the counts and the rows in Everything's order, or Everything's error).
- `examples/oracle.rs`: the runner (separate instance `gf-oracle`, own settings file and database in `target/oracle/`, the file list as the only index, `-exit` at the end). Not run yet.
- `tests/oracle.rs`: the comparison with the golden file and `oracle/differences.txt` (empty), and the corpus against the naive evaluator on the small tree.
- `DateContext::in_zone`: a fixed clock in a time zone named by its IANA name, for reading dates as in the oracle run.

**Tests**

- `gf-testkit` 17 (8 new): variable-length sizes, the search request's bytes, a reply split over messages, error replies, corpus lines and the committed corpus (at least 500 queries, each listed once, each line round-trips), the golden format, the probes (parents first, distinct paths, one EFU line per row, a stable hash).
- `gf-engine` `oracle` 2: without a golden file the comparison passes; all 660 corpus queries give the same results with the plan and the naive evaluator on the probes after 400 synthetic entries (about 10 s in a debug build; on the full tree it took almost 7 minutes, mostly the naive evaluator's macros and `sibling:` terms).

**Commands and results** (Windows 11, Rust 1.100.1, warm `target`)

| Command | Result |
|---|---|
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `gf-testkit` 17, `gf-engine` `oracle` 2 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |

The engine library and the UI are unchanged apart from `DateContext::in_zone`; the benchmarks were not run again.

**Limits**

- The reference copy has not been run: no golden file yet, so nothing is compared with Everything so far. The runner's assumptions (that `-filelists` with `-config` and `-db` makes the file list the only index of a separate instance, that the IPC3 search covers it, the reply layout) are checked in M3.2b.
- The comparison is by sets; the order (D-018, D-038) is compared in M3.2c.
- Not covered by the corpus: queries that depend on the clock or the date order, bookmarks, filters and macros defined by the user, and the properties that are not gathered (they all give `unknown` in the file list as well).

### M3.2b The golden file

Approved by the user on 2026-12-10 (PLAN checkpoint M3.2): the reference copy ran as the separate instance `gf-oracle` with its own settings and database in `target/oracle/`, three times, and closed itself each time (no Everything process left).

**What happened**

- First run: the pipe was found, Everything reported 1.5.0.1424, indexed all 20 089 rows of the file list and answered all 660 queries without an error or a path outside the tree. The IPC3 format and `-filelists` worked as read from ES. But every `dc:` and `attrib:` query found nothing: Everything indexes neither date created nor attributes by default, also not from a file list. The runner's settings now index size, both dates and attributes.
- The golden file took 4.6 MB. Every result came in one total name order (the empty search's order), so the format now writes each result as positions in that order (ARCHITECTURE 11.1): 790 KB.
- Third run: `crates/testkit/oracle/golden.txt`, committed.

**Results**

511 of 660 queries give the same entries as Everything. The 149 others are recorded in `crates/testkit/oracle/differences.txt`, grouped:

| Group | Queries | What Everything does |
|---|---|---|
| OPEN-fold | 106 | Folds more than case and diacritics: full-width letters (`ｒｅｐｏｒｔ` is `report`), `ß` and `ẞ` match `ss`, `ı` matches `i`, `ς` matches `σ`, `æ` matches `ae`, `ø` matches `o`, `ł` matches `l`, the en dash matches `-`. Most of the 106 are `report` queries that miss the one full-width probe (D-023, D-024) |
| OPEN-substitution | 10 | `sibling:$stem:...` and the other `$property:` forms match nothing (FN-040) |
| OPEN-functions | 9 | `parent-name:`, `ancestor-name:`, `child:`, `descendant-folder:` match part of a name; `parent-path:` is the parent's folder; `long-name:` matches nothing; volume roots count in `sibling-count:` |
| OPEN-wildcard-path | 8 | `*\docs\*` and `*\a\*` match folders on the way; `path:*.txt` matches; `\` alone matches 2 417 entries; `wildcards:report` matches the whole name only |
| OPEN-values | 8 | `size:abc` and `depth:abc` match some entries; `attrib:!A` is the opposite of the engine's; empty `ext:` and `stem:`; `ext:tar.gz`; a `dmtime:` range; `dm:>*-1` |
| OPEN-operators | 5 | `!` alone or at the end matches nothing; `|` at either end matches everything |
| OPEN-unknown | 3 | `width:unknown` and the like match nothing |

The engine's test passes with these recorded; `target/oracle/report.txt` lists each difference with examples.

**Commands and results**

| Command | Result |
|---|---|
| `cargo run -p gf-engine --example oracle -- --everything reference\everything-1.5.0.1424b\Everything.exe` | Golden file written, 660 queries, instance closed |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0; `oracle` 2 (about 10 s in a debug build) |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |

**Limits**

- The differences are recorded, not resolved: M3.2c works through each group, changes the engine or records a decision, and removes the lines.
- The order is not compared yet (D-018, D-038, M3.2c).
- The golden file holds the corpus of this part; changing the corpus or the probes means running the reference copy again.

### M3.2c Working through the differences

Design: ARCHITECTURE 3.3, 3.6 and 11.1; decisions D-018, D-023, D-024, D-033, D-038, D-041, D-043 to D-046 (updated), D-048 and D-049 (new). The reference copy was not run again: everything here is read from the M3.2b golden file.

**What changed**

| Group | Queries | Engine now |
|---|---|---|
| Name order (D-018, D-038) | the empty search | Folders first, then Everything's collation (`results::collate`): `-`, `'`, the Unicode hyphens and dashes and combining marks ignored but ending a number; numbers by value; symbol < digit < letter < pictograph; ASCII symbols in Everything's order; letters by script, then by the folded letter; then the folder path, the bytes, the id. All 20 089 entries in Everything's order (new test `name_order_matches_everything`) |
| Folding (D-023, D-024) | 106 | The diacritic fold is the compatibility decomposition without marks plus Everything's expansions (`æ` → `ae`, `ø` → `o`, `ł` → `l`, `ß` → `ss`, `ı` → `i`, full width, the en dash → `-`), also with Match Case; `ς` folds like `σ`; wildcard patterns fold one character to one (`text::Folded`, `Folding::single`) |
| Operators (D-033) | 5 | An empty operand matches everything, a negated one nothing: `\|` at either end finds all, `!` alone, at the end or before white space nothing |
| Values (D-041, D-044, D-048) | 8 | An unreadable size, count or date is 0; `!` inside `attrib:` is ignored; `stem:` alone needs a stem; `ext:` never matches folders or names ending with `.`, and `ext:tar.gz` compares the last dotted parts; a `dmtime:` range ends at its end time |
| Functions (D-043, D-046) | 9 | `parent-name:`, `ancestor-name:`, `child:`, `descendant:` match a part of the name; `parent-path:` is the parent's location (new `Function::ParentPath`); `long-name:` matches nothing; roots are siblings of each other |
| Wildcard paths (D-045, WC-004, WC-006) | 8 | A wildcard path pattern may start at any path component (`*\docs\*`, `path:*.txt`); `wildcards:` matches the whole name even without a wildcard and `\` escapes there; a lone `\` finds the folders |
| Substitution (D-049) | 10 | Kept: the reference build finds nothing for `sibling:$stem:...`, Glass Finder keeps the documented substitution |
| Unknown (D-046) | 3 | Kept: a property that is not gathered matches `unknown` for every entry; Everything, reading a file list, matches nothing |

`oracle/differences.txt` now holds only the 13 kept queries, with their decisions. The comparison test also fails when a listed query matches Everything again, so the list cannot go stale. The old unit tests that encoded the replaced guesses (a dangling `!` or `\|` ignored, `attrib:!A` as a negation, whole names in the name functions, `\` as the path separator under `wildcards:`) now test Everything's behaviour.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed: 660 queries, 13 recorded differences; the name order of all 20 089 entries |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo test --workspace` | Exit 0 |
| `PROPTEST_CASES=3000 cargo test --release -p gf-engine --test query_model` | 4 passed (the first run found a naive-evaluator gap for path wildcards with Match Suffix; fixed, the seeds are kept in `query_model.proptest-regressions`) |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo run --release -p gf-engine --example bench_report -- 2000000` (mains power) | Sort data built in 1198 ms (525 ms before); queries within the usual spread; BENCHMARKS.md |

**Limits**

- Building the sort data takes 1.2 s at 2M instead of 0.5 s: the collation compares unit by unit. It is needed only after a folder rename or move, a compaction or a first start; a precomputed collation key per name would bring it back (done in the follow-up below).
- Not measured, assumed from the rest of the fold: `ß`, `ı` and full-width letters with Match Diacritics (the fold is off there, as measured for `ø`, `æ`, `ł`); date parts and durations that cannot be read (they still match nothing); the tie order of the path, size and date columns (D-038).
- The corpus and probes are those of M3.2b; checking the open assumptions means new probes and running the reference copy again.
- Not verified: the GitHub Actions run and the tests on Linux; the app on C:.

### M3.2c follow-up: collation keys for the sort build

Design: ARCHITECTURE 3.6 ("Building", "Rebasing"); D-018 unchanged. The name order is the same as in M3.2c, only computed differently.

**Built**

- `results::collation_key`: a byte string per name whose byte order is exactly `collate`'s order. Units that are not ignored become self-delimiting codes in the order symbol < digit run < letter (Latin, then the other scripts) < pictograph: one byte for an ASCII symbol (its rank in Windows' order) and for `a` to `z`, otherwise a class or script byte plus the rank or code point in an order-preserving variable length (1 to 5 bytes). A digit run is a header byte, the count of its significant digits and the digits, so `9` < `10` and `007` = `7`; an ignored character still ends a run.
- `SortIndex::build` sorts the live names once by key (8-byte integer prefix first, then the whole key, then the bytes) and ranks them: a collated rank and an exact rank per entry. The folder walk, the name order and the path order then sort integer tuples. The keys and ranks are temporary; the stored sort data stays 20 bytes per entry (40.0 MB at 2M, the vectors are now allocated to their exact length).
- `SortIndex::rebased` merges the name and path orders in parallel, then the size and date orders, which break ties by the new name ranks instead of comparing names.

**Tests**

- `key_order_is_collate_order` and `key_order_is_collate_order_after_a_shared_start` (proptest, 4096 cases each): key order equals `collate` on random names built from ASCII letters, digit runs with leading zeros, hyphens, apostrophes, the Unicode dashes, symbols, control characters, combining marks, letters of Latin, Greek, Cyrillic, Armenian, Georgian, kana, Hebrew, Arabic, Devanagari, Hangul and Han (with and without decompositions and Everything's expansions), compatibility digits, emoji and random characters. Checked against two deliberate faults (leading zeros kept, pictographs before Greek): both fail at once.
- `keys_of_unpaired_surrogates_follow_collate`: WTF-8 names with a lone surrogate.
- The existing sort tests (`orders_agree_with_the_comparison`, `a_delta_sorts_like_a_fresh_build`, ...) and `name_order_matches_everything` (oracle, all 20 089 entries) pass unchanged.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed; the name order of all 20 089 entries unchanged |
| `cargo test --workspace` | Exit 0 |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `cargo run --release -p gf-engine --example bench_report -- 2000000` (mains power) | Sort data built in 395 / 409 ms (1269 / 1419 ms for the M3.2c build in the same conditions); rebase 24 / 38 ms instead of 28 to 31 / 48 to 49 ms; sort data 40.0 MB; BENCHMARKS.md |

**Limits**

- The build briefly needs more memory on top of the sort data: the keys (about the names' length again) and 16 bytes per entry to sort them, then the two ranks (8 bytes per entry) and the name-order tuples (24). All of it is freed before the build returns.
- The delta update and a sort with a delta still compare with `collate` (a few thousand entries); only the build and the rebase use ranks.
- GitHub Actions run 48873474914 for 6694572: success (Linux fmt, clippy, test; Windows clippy, test; cargo-deny; UI).

### M3.3 Search features

Design: ARCHITECTURE 3.3 ("Decisions made in M3.3"), 10; PARITY 1.11 to 1.15 and 3.7; D-050 (the CSV files), D-051 (how filters and macros combine).

**Built**

- Engine, `gf_engine::lists`: `Table` reads and writes Everything's CSV files by column name (1.4 and 1.5 names, BOM, quotes, CRLF); `Filters` (with Everything's eight defaults and the 1.4 resource names), `Bookmarks` (unknown columns kept per bookmark), `UserMacros`, `SearchHistory` (record, prune by days, sort by search, count or date, suggestions), `RunHistory` (by lower-cased path; record, set count, prune, the store's entries in one pass), and `macro_table`, the macros of all three lists.
- Engine, `query::macros`: user macros expanded before parsing, with `$param:`, a value ANDed when there is none, modifiers kept in front, `::` for the built-in meaning, nothing expanded in quotes, after `regex:` or after a `*` modifier, depth 8 and no self-expansion.
- Engine, `Query::filtered`: a filter ANDed with the search, its own match settings on its own text, its terms not highlighted; `SearchOptions::regex`, the global regex toggle; `query::advanced::AdvancedSearch`, the Advanced Search dialog's text.
- Engine, highlighting: `Highlighter::filename_only`, the 4096-character limit (`MAX_HIGHLIGHT`), `stem:` marks the name, `results::markup` writes `*text*` with `**` for a literal `*` (for IPC in M3.9). `SortedResults::rows_where` finds the view rows of a set of entries.
- App: `settings.rs` (`GlassFinder.ini`, `[Glass Finder]`, Everything's key names, defaults not written), `userdata.rs` (the five CSV files and the INI in `%APPDATA%\GlassFinder`, saved when they change), `userapi.rs` (what the UI reads and changes), and in `core.rs` the filter, macros and the new options in `SearchRequest`, run history on open (`runCount`, `dateRun` on rows), `top_run_row` and `record_search`. 15 new Tauri commands.
- UI: a menu bar with Search (the nine options, Advanced Search, the filters, Add to Filters, Organize Filters), Bookmarks (add, organize, the bookmarks under their folders) and History (Back, Forward, Home, suggestions, search and run history, options); the filter dropdown and a `.*` toggle by the search box; history suggestions (Ctrl+Space, Alt+Down, "always suggest"); dialogs for Organize Filters, Add to and Organize Bookmarks, Search History, Run History, History options, Advanced Search and Set Run Count; Ctrl+R, Ctrl+Shift+F, Ctrl+D, Ctrl+Shift+B, Ctrl+H, Alt+Left, Alt+Right, Alt+Home and the mouse buttons, the filters' and bookmarks' own shortcuts; Enter in the search box selects the most-run result and moves to the list; the status bar shows the options that are on and the filter (double-click clears it).

**Tests**

- `lists::tests` (13): table read and write, the default filters, filters round trip and 1.4 files, `macro_text`, bookmarks with unknown columns and 1.4 `Sort Ascending`, search history record, prune and suggest, run history by path, user macros, macros from the lists searching like their filters (and `::audio:`), a filter restricting the search without highlights (and filtered queries narrowing), the global regex toggle, the run history finding its entries in a store.
- `query::macros::tests` (7), `query::advanced::tests` (4, one of them searching a store), `results::highlight::tests` (4 new).
- `query_model` now draws the global regex toggle too (1 case in 8); the oracle's regex rows use `SearchOptions::regex` instead of a `regex*:` prefix.
- App: `settings::tests` (2), `userdata::tests` (1, through a temporary folder), `userapi::tests` (5: filters, macros and regex in searches through `Core`; run history on rows and the top row; search history behind its setting; bookmarks keeping unknown columns; the Advanced Search text with a filter macro).
- UI: `keys.test.ts` (3), `nav.test.ts` (2).

**Results** (2M synthetic entries, `bench_report`, the M3.2 build and this one alternately from a detached worktree, on battery power): every query within the spread of the two builds (`rep` 4.6 and 4.1 ms p50 for the old build, 4.1 and 4.1 ms for the new one; `regex:` 20.7 and 21.7 against 20.2 and 19.0 ms; `audio:` 10.6 and 10.6 against 10.9 and 11.0 ms; refinement 0.9 to 1.0 ms in all four runs); sort data built in 330 to 384 ms. The engine's search path changed only in `parse` (one check of the regex option) and `Query` (the highlight node), and macros and filters are expanded in the app. To be measured again on mains power.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed |
| `cargo test -p gf-engine --test query_model` | 4 passed |
| `cargo test --workspace` | Exit 0, 328 tests in 33 binaries |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 20 tests in 5 files; 270 kB of JavaScript |
| `bench_report -- 2000000`, old and new build alternately, twice (battery) | No regression: every row within the spread of the old build |

**Limits**

- FLT-006: Everything's documentation says a filter combines with the search by OR unless `and-filter:` is used; the 1.5 binary has no such string, and Glass Finder ANDs (D-051). To check against the reference copy.
- The filter bar and the filter and bookmark sidebars (FLT-008, BM-004) wait for the layout work of M3.4; the run count and date run as columns and as `runcount:`/`daterun:` too (HIST-006).
- `bookmark_remember_*` (BM-001), the date keywords of the Advanced Search dialog (ADV-007) and the other INI keys come with the Options (M3.6); `-bookmark` with the command line (M3.8); sessions (HIST-010) later.
- The keyboard shortcuts are fixed for now; Everything's numeric shortcut codes in an imported `Filters.csv` read as none (D-050).
- Not verified: the app in a real window (no simulated keystrokes on this machine; the dialogs were checked by type checks and the build only), the GitHub Actions run, the tests on Linux.

### M3.4 Results view

Design: ARCHITECTURE 3.3 ("Decisions made in M3.4"), 3.6, 9; PARITY 3.1, 3.2, 3.4, 3.5 and 4; D-052 (results view details), D-053 (editable shortcuts).

**Built**

- Engine, `results::spec`: `SortSpec` (up to three `SortKey`s, each a saved column or any property, with its direction, and `mix`). `SortedResults::with_spec` reads the saved order when the spec is one saved column (the fast path of M1.4, unchanged); any other spec sorts the result ids: saved columns by their ranks (a small result set is ranked by sorting it with the saved order, a large one by one pass over the order), sizes and dates by value, names with folders mixed by collation key, other properties by `props::Column` values or by `ExtraValues` (values the app keeps, such as the run count). Unknown values come last in both directions; ties go by the name order, then the id. Large sets sort in parallel; the sort checks the cancel token between steps.
- Engine, `props`: the Type column has a fallback text ("File folder", "PDF File", "File"); `type:` searches are unchanged.
- App, `columns.rs`: column names to sort keys, the sort spec from a request, `RunValues` (run count and date run as sort keys), cell values for any column (`RowColumns`, dates in ms), the column catalog (`ColumnInfo`, the thirteen core columns first). `SearchRequest` takes the sort by property name, the secondary and tertiary sorts and `sortMix`; rows carry the values of the extra columns asked for (`get_rows` with `columns`); `get_columns`, `selection_summary` (count, files, folders and size over row ranges), `find_row` (type-ahead). Results settings in the INI with Everything's keys (`sort`, `sort_ascending`, `secondary_sort`, ..., `sort_mix`, `size_descending_first`, `date_descending_first`, `size_standard`, `clear_selection_on_search`, `include_selected_folder_size_in_statusbar`) and `columns`, `size_format`, `keyboard_shortcuts`.
- UI, `columns.ts`: the column layout (parse, format, show and hide, move, resize, clamp), cell formatting for every kind (size formats and standards, attributes, durations, dates, numbers), Ctrl+1 to Ctrl+9. `selection.ts`: a selection as sorted row ranges with anchor and focus (single, extend, extend and keep, toggle, focus only, all, invert, contains, count, clamp).
- UI, the results list: columns in pixels from the layout; header click sorts, Shift+click sets the secondary sort, arrows show all three; drag the edge to resize, double-click it to auto-fit, drag a header to move it; the header menu (core columns, More Columns..., Size Columns to Fit, Remove, Search &lt;column&gt;..., Mix Files and Folders, Clear Secondary Sort); the More Columns dialog with every property. Multi-selection with click, Shift, Ctrl, Ctrl+Shift and the keys (Shift extends, Ctrl moves the focus, Space and Ctrl+Space, Ctrl+A); right-click keeps a selection that contains the row; type-ahead jumps by name. The status bar shows the selection count and size. The sort and the columns are saved and read at start.
- UI, `keymap.ts`: every window command with Everything's default keys, in the global, search and list scopes; Tools > Keyboard Shortcuts changes them (a key another command uses is taken from it) and saves only the changes. Edit (Copy Full Path, Select All, Invert Selection), View (Sort by eleven columns, Ascending, Descending, Mix Files and Folders, Clear Secondary Sort, Columns..., Size Columns to Fit) and Tools menus; the menus show the current keys.
- `bench_report`: three sorts without a saved order (extension then size, size then path, name with folders mixed).

**Tests**

- `results::spec::tests` (5): one saved column reads its order; secondary and tertiary keys; unknown values last in both directions; extra keys (the run count) and mixed folders; a cancelled sort returns nothing.
- App, `columns::tests` (4): names become keys; the column list starts with the core columns; views sort by any column, rows carry values, the selection summary and type-ahead through `Core`. The `core` tests use the new request fields.
- `props::tests::every_name_is_a_function` allows the Type column's text source.
- UI: `columns.test.ts` (4: layout parse and format, show, move, resize; formats; cells), `selection.test.ts` (2), `keymap.test.ts` (2: default keys in their scopes; changing, saving and resetting keys).

**Results** (2M synthetic entries, `bench_report`, the M3.3 build and this one alternately from a detached worktree, on battery power): the search and saved-order rows are within the spread of the two builds (`rep` 4.2 and 4.1 ms p50 for the old build, 4.4 and 4.7 ms for the new one; `regex:` 19.6 and 20.3 against 20.0 and 22.8 ms; `audio:` 10.7 and 10.9 against 10.7 and 11.1 ms; switching to a saved order 0.9 to 1.2 ms for all results in both). The new sorts: for `rep` (17 664 results) 3.8 to 5.4 ms p50, for all 2M entries 160 ms (size then path) to 640 to 720 ms (extension then size, names with folders mixed). At 1M on the same machine, ranking a small result set by sorting it instead of reading the whole order took the `rep` case from 5.7 to 6.3 ms down to 1.7 to 2.5 ms. To be measured again on mains power.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed |
| `cargo test --workspace` | Exit 0, 336 tests in 33 binaries |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 28 tests in 8 files; 292 kB of JavaScript |
| `bench_report -- 2000000`, old and new build alternately, twice (battery) | No regression in the existing rows |

**Limits**

- A sort over all 2M entries by a column without a saved order takes 0.2 to 0.7 s; it runs on the search thread and can be cancelled by the next keystroke, but shows no progress yet (SORT-007). Properties that are not gathered (P5) sort as unknown.
- The filter bar and the filter and bookmark sidebars (FLT-008, BM-004) moved to the views of P4 (VIEW-008); `runcount:` and `daterun:` as search functions wait for the property work (HIST-006).
- Type shows a fallback name, not the shell's type name (D-052); folder sizes in the Size column wait for the indexing options (M3.7).
- Type-ahead has no Backspace editing and the status bar shows no jump text (SEL-003, SB-007; VERIFY how Everything edits it). Selected item details in the status bar and its format tokens (SB-002, SB-003) come with the Options (M3.6), the views other than details with P4.
- The app's `core` snapshot and journal tests failed three times while `bench_report` ran at the same time on all cores, and passed in each run without it: their waits are timing-sensitive under full load (a follow-up, not caused by this milestone).
- Not verified: the app in a real window (no simulated keystrokes on this machine; column dragging, the dialogs and the keys were checked by type checks, unit tests and the build only), the GitHub Actions run, the tests on Linux.

### M3.5 File actions

Design: ARCHITECTURE 3.3 ("Decisions made in M3.5"); PARITY 3.6, 4.2 and 5; D-054 (file actions).

**Built**

- Engine, `efu::export`: results as EFU (`write_efu_entries`, any entries in any order), CSV, TSV, TXT, JSON, HTML, M3U and M3U8; the shown columns with raw values (sizes in bytes, dates as ISO 8601 UTC, durations in seconds, fixed decimals), quoting per format, a byte order mark for CSV, TSV and M3U8.
- `gf-winapp`: `dropfiles` (the `CF_HDROP` block, built and read as bytes on every platform) and, behind the `shell` feature, `shell`: copy, move, Recycle Bin and permanent delete through `SHFileOperationW` (pairs with `FOF_MULTIDESTFILES`, " - Copy" for a copy into the item's own folder), files on the clipboard with `Preferred DropEffect`, Properties for one or several items, the Explorer context menu (shell extensions, extended verbs, Glass Finder's items on top, `IContextMenu3` messages through a window subclass), drag out (`DoDragDrop` with an `IDropSource` of its own and the shell's data object), the folder picker and the Save As dialog.
- App, `fileops.rs`: Windows name checks; the multi-file rename rules (old and new format, find and replace, regex, case, numbering, edit all names); plans that catch clashes before anything runs; renames with swaps and chains; the undo history (100 actions) with labels.
- App, `actions.rs`: copy and move into a folder, delete, paste (into the selected folder or the selected file's folder), rename, the rename preview and undo over a `Shell` trait, recording only what can be undone safely; open commands from the settings.
- App, `core.rs` and `app.rs`: `Core::paths`, `Core::export`, the undo history; 15 commands (`copy_files`, `paste_files`, `delete_files`, `rename_items`, `rename_preview`, `rename_many`, `transfer_files`, `show_properties`, `shell_menu`, `drag_out`, `undo_last`, `undo_list`, `export_results`, `open_rows`, `selected_paths`); the settings `close_on_execute`, `double_quote_copy_as_path`, `rename_select_filepart_only`, `open_many_files_warning_threshold`, `allow_context_menu` and the three `*_command2` keys.
- UI: Cut, Copy, Paste, Delete, Shift+Delete, F2 in place (the name without its extension selected), Advanced Rename with a live preview, Copy To, Move To, Properties, Ctrl+Z and Undo History, Export and Export Selection, F5, Shift+F10 and the Menu key, all in the keymap; right-click shows the Explorer menu; pressing a row and moving 5 pixels drags the selection out (a press on a selected row keeps the selection); File and Edit menus; several selected rows open together, with the warning above 32.

**Tests**

- `efu::export::tests` (3): tables with raw values (CSV, TSV, JSON, HTML), the path lists and EFU, values as text.
- `dropfiles::tests::paths_round_trip`; `shell::tests::copies_moves_and_deletes_files` (copy, a copy into its own folder, a paired move and a permanent delete in a temporary folder, without windows; the Recycle Bin and the clipboard are not touched by tests, so the user's are left alone).
- `fileops::tests` (4): Windows name rules, every rename rule, clashes in plans, renames with a swap and their undo on disk.
- `actions::tests` (3, with a fake shell on a temporary folder): copies and moves record only new items and undo leaves an existing file alone; deletes, renames and their undo; paste folders and open command lines.
- `columns::tests::views_sort_by_any_column_and_rows_carry_values` also exports rows through `Core` and reads their paths.
- UI: `keymap.test.ts` checks the file action keys and that they work in the list only.

**Results** (2M synthetic entries, `bench_report`, the build before M3.3 (6f468dc) and this one alternately from a detached worktree, two runs each; started on mains power, `BatteryStatus` read 1 (battery) when the runs ended, so the power may have changed during them): no regression from M3.3 to M3.5. `rep` 3.8 and 4.1 ms p50 for the old build, 4.1 and 4.1 ms for the new one; `regex:` 19.8 and 19.7 against 18.5 and 19.8 ms; `audio:` 10.9 and 9.6 against 9.7 and 9.6 ms; refinement 0.9 ms in all four runs; switching to a saved order 0.9 to 1.3 ms; sort data built in 285 to 346 ms. The M3.4 sorts without a saved order: 4.8 to 5.6 ms p50 for `rep`, 640 to 740 ms for all 2M entries. M3.5 changed the engine only in the EFU writer (an entries iterator) and the new export module, neither on the search or sort path.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed |
| `cargo test --workspace` | Exit 0, 348 tests in 33 binaries |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 28 tests in 8 files; 305 kB of JavaScript |
| `bench_report -- 2000000`, the M3.2 build (6f468dc) and this one alternately, twice (mains power) | No regression in any row (mains power at the start) |

**Limits**

- None of the windows were seen: the context menu, drag out, Properties, the pickers, the clipboard and the shell's dialogs were checked by the build, type checks and the tests above only (no simulated keystrokes on this machine; the tests do not use the user's Recycle Bin or clipboard). To be tried by hand.
- Undo does not restore items from the Recycle Bin (VERIFY what Everything 1.5 does); undo of a copy moves the copies to the Recycle Bin.
- The export's value formats are Glass Finder's own (D-054, VERIFY against Everything's CSV export).
- `custom_open_commands`, `explore_*_command2`, `context_menu_remove_verbs` and the per-item settings of Everything's own menu items come with the Options (M3.6); the command-line forms of rename, copy and move with M3.8; reading properties on demand (Ctrl+E) with P5.

### M3.6 Options

Design: ARCHITECTURE 3.3 ("Decisions made in M3.6"); PARITY section 6; D-055 (options).

**Built**

- App, `options.rs`: the twelve pages (General, UI, Home, Search, Results, View, Context Menu, Fonts and Colors, Keyboard, History, Indexes, Advanced) and 74 settings with their kinds, ranges and choices; settings Glass Finder does not act on yet are greyed with the milestone that will; checks, export, import, Restore Defaults per page. 50 new defaults in `settings.rs`.
- Search page: `options::syntax` gives every search the wildcard, literal operator and precedence settings; forward slashes become backslashes outside regex searches; search as you type (off: Enter searches) and the search delay; select the search on the first click; focus the search when the window is activated.
- Home page: match options, search text, sort and columns from the defaults or the last values (the match options are kept under Everything's `match_*` keys).
- UI and View pages: run in background (off: closing exits), tray icon, single or double click on the tray, the toggle and show window hotkeys from the settings, the UI scale (WebView zoom); alternate rows, the row under the mouse, the selected item in the status bar.
- Results page: hide results when the search is empty, single-click open, double-click in the path column; the M3.4 and M3.5 settings in one place.
- Context Menu page: Glass Finder's four items shown, shown with Shift or hidden; shell verbs removed from the Explorer menu.
- Fonts and Colors: theme (user default, dark, light) through a class-based dark variant, the result font size with the row height following, the accent colour.
- Keyboard page: the hotkeys and the shortcut editor of M3.4; History page: the History Options of M3.3; Indexes page: Force Rebuild; Advanced page: every key with filter, only modified, edit and reset.
- Tools > Options (Ctrl+P); History Options opens the History page.

**Tests**

- `options::tests` (4): every setting has a valid default on a known page and no key twice; values are checked by kind; the Search settings change the syntax and the typed text; export, import (unknown keys skipped, invalid values named) and Restore Defaults.
- UI: `appearance.test.ts` (theme, accent, row height) and `options.test.ts` (changed values only, the same checks as the server, Home start values).

**Results** The engine did not change (the options reach it through `SearchOptions`, which M3.1 already had), so `bench_report` was not run again; the window's benchmark mode uses the default row height, which is unchanged at 22 px.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --workspace` | Exit 0, 352 tests in 33 binaries |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 32 tests in 10 files; 316 kB of JavaScript |

**Limits**

- Not seen in a window: the dialog, the theme switch, the zoom and the tray clicks were checked by the build, type checks and tests only.
- The General page's installs (startup, shortcuts, URL protocol, EFU association, folder menu) are greyed until M3.11, which installs them only after asking; the index pages (FAT, NTFS, ReFS, network, folders, file lists, properties, exclude) come with M3.7, the server pages with M3.10.
- The key names of D-055 that Everything's binary does not show are Glass Finder's own (VERIFY against an Everything.ini).
- Font family, per-state colours, auto scroll, underline icon titles and a command per context menu item come with P4.


### M3.7a Indexing options: what is indexed and what is left out

Design: ARCHITECTURE 3.3 ("Decisions made in M3.7"); PARITY 2.1 to 2.6 and 6; D-056 (indexing options).

**Built**

- Engine, `index::exclude`: exclusions (hidden, system, excluded folders by path, wildcard or `regex:`, include-only folders, include-only and excluded files) applied to a built store; grafting one store's roots into another; deleting roots; a depth limit for folder indexes without subfolders; Everything's list form.
- `gf-winapp`: `drives()` with each drive's kind (`GetDriveTypeW`) and file system (`GetVolumeInformationW`; not asked for network drives).
- App, `indexing.rs`: the plan from the settings: drives by family and kind with the `auto_include_*` keys and a choice per drive, folder indexes with their subfolder flag, file lists, exclusions, the five column settings; 28 new defaults.
- Core: `IndexExtras`; served volumes are read and followed, the other volumes, the folder indexes and the file lists are crawled and grafted next to them (also after a journal replay, replacing the saved ones); without the service all of it is one crawl; exclusions on the built store and on every journal change; the build keeps attributes when hidden or system items are left out.
- Options: the pages Indexes (columns, Force Rebuild), NTFS, ReFS, FAT, Network (auto-include and a drive table), Folders (add with the folder picker, subfolders, remove), File Lists (add with the Open dialog or typed, remove) and Exclude; list settings get a list editor; saving a changed index setting indexes again.

**Tests**

- `index::exclude::tests` (3): wildcards and lists; hidden, folder paths, name filters, `regex:`, include-only files and folders, excluded files; grafting, deleting roots and the depth limit.
- `indexing::tests` (2): drives by family, kind and their own choice; folders, lists, exclusions (an invalid `regex:` reported), columns, the list form.
- `core::tests` (3): a crawl with a folder index without subfolders, a file list and exclusions; a served volume with a folder index and a file list, and journal changes where the excluded file stays out; a replay that reads the folder index again (a file added while closed appears) and drops it when it is no longer set.
- UI: `indexlists.test.ts` (the list form and folder rows).

**Results** All checks pass (360 tests). At 2M the search, refinement and sort rows of the M3.6 build and this one match within run-to-run noise, except `regex:`, which is about 1 ms (5 %) slower at p50 in both pairs (19.3 and 19.4 ms against 21.3 and 21.0 ms). The search path did not change; a third build, the M3.6 tree with only the new `index::exclude` module added, shows the same 1 ms (20.0 and 20.1 ms against 21.1 and 20.9 ms), so it comes from the module's own `regex` code changing the binary's layout, not from slower searching. It is recorded and not chased. The runs were on battery, alternating builds, so only the pairs compare with each other.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed |
| `cargo test --workspace` | Exit 0, 360 tests in 33 binaries |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 33 tests in 11 files; 320 kB of JavaScript |
| `bench_report -- 2000000`, the M3.6 build (3fc083f) and this one alternately, twice | `rep` p50 4.2 / 4.1 ms (M3.6 runs 1 and 2) against 4.1 / 4.1 ms; `audio:` 9.6 / 9.7 against 9.7 / 9.7 ms; refinement 0.9 ms in all; Extension then size 637.8 / 634.3 against 641.6 / 642.3 ms; `regex:` 19.3 / 19.4 against 21.3 / 21.0 ms, and 20.0 / 20.1 against 21.1 / 20.9 ms for the M3.6 tree with only `index::exclude` added (layout, see Results). On battery. |

**Limits**

- Not tried on this machine's real drives and folders: the drive table, the pickers and a run with folder indexes were checked by the build and the tests above only.
- Crawled roots (other drives, folder indexes, file lists) are read at each run and not followed yet: a change shows after the next run (M3.7b adds monitoring and schedules).
- A changed index setting reads everything again, the served volumes included (a quick reindex, IDX-051, comes later); exclusions that changed while Glass Finder was closed apply to a replayed volume only after a Rebuild.
- Fixed FAT and exFAT drives are no longer indexed by default (Everything's default, D-056); turn on `auto_include_fixed_fat_volumes` or tick the drive.

### M3.7b Monitoring, rescans and schedules

**Design** Each source besides the served volumes (a folder index, a file list, a drive Glass Finder crawls itself) keeps the ids of its roots in the live index, so it can be read again on its own (D-057). A watcher (`ReadDirectoryChangesW`, overlapped, 64 KB) marks a source when something in its folder changes, or for a file list when the list's own file does; a full buffer always counts as a change. One rescan thread per live index reads a marked source after a second of quiet and at least four times its last read's duration, a scheduled source when its time comes, and any source on Rescan Now. The read runs outside the lock; then the source's old roots are deleted and the new ones grafted under the lock, and the publisher sends the delta as for journal changes. A crawled index with watched or scheduled sources becomes a live index with no volumes followed. On replay, every root that is not a served volume's is dropped by id and the sources are read again, which fixes a file list root named like a volume being kept and doubled.

**Built**

- `gf_winapp::watch`: `watch(folder, subtree, buffer, stop, on_change)` on its own thread, `Change::{Path, Overflow}`, `parse_notifications`; `gf_winapp::utc_offset_seconds`.
- `gf_engine::index::exclude::graft` returns the new roots (`Grafted`).
- App `sources.rs`: `Source`, `SourceKey`, `Schedule` (never, daily at a time, every N minutes or hours; `due` with the local offset), `sources_for`, `read_all`, `read_lists`, `read_one`, `replace`, `claim`, `remap`, `prepare`.
- Core: `Live` holds the sources, the watchers' stop flags and `watching`; `spawn_watchers`, `spawn_rescanner`, `watch_crawled`, `rescan(name)`; the publisher stays while sources are watched and remaps their roots on compaction.
- Settings (11 defaults): `folder_monitor_changes`, `folder_update_types`, `folder_update_ats`, `folder_update_intervals`, `folder_update_interval_types`, `ntfs_volume_monitors`, `refs_volume_monitors`, `fat_volume_monitors` (empty: on, daily at 03:00), `filelist_monitor_changes` (1); all trigger a reindex when changed.
- Commands: `rescan(name)` (Rescan Now; indexes again when no live source matches), `drive_choice` takes `monitor`.
- UI: Options > Folders rows with Subfolders, Monitor changes, the schedule (never, daily at, every N minutes or hours) and Rescan Now; a Monitor column in the drive table; Rescan All Now on the Indexes and File Lists pages.

**Tests**

- `sources::tests` (2): schedules parse and fall due (daily with a UTC offset, missed days, intervals); a change waits for quiet and four times the last read, and a list watches only its own file.
- `core::tests` (2 new, 1 extended): a monitored folder index and file list follow file changes in a crawled index (an excluded new file stays out); Rescan Now reads a scheduled, unwatched folder again, by name and all; replay drops a file list's root named like the served volume and reads it once.
- `indexing::tests`: monitor flags per drive, kept parallel to the paths; folder monitoring and schedules from the settings.
- `watch::tests` (2): a notification chain; changes in a real folder.
- UI: `indexlists.test.ts` (folder rows with monitoring and schedules).

**Results** All checks pass (366 tests). The engine change (`graft` returns the new roots) is off the search path; at 2M the M3.7a build and this one match within run-to-run noise (on battery, alternating). Two flaws found while testing were fixed: a watcher was armed only after its thread started, so a change right after the run reported ready could be missed (`watch` now returns once the first request is issued, and the crawl arms its watchers before reporting ready); and two older replay tests checked the follower's start before its thread had asked the source, which failed under load (they now wait for it).

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --release -p gf-engine --test oracle` | 3 passed |
| `cargo test --workspace` | Exit 0, 366 tests |
| `cargo test -p glass-finder --lib`, five times in a row | 47 passed each time (after the two fixes in Results) |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 34 tests in 11 files; 323 kB of JavaScript |
| `bench_report -- 2000000`, the M3.7a build and this one alternately, twice | `rep` p50 4.1 / 4.2 ms (M3.7a) against 4.1 / 4.1 ms; `regex:` 21.6 / 21.7 against 21.6 / 21.1 ms; `audio:` 9.7 ms in all; refinement 0.9 ms in all; Extension then size 638.9 / 652.8 against 644.7 / 662.4 ms. On battery |

**Limits**

- Not tried with this machine's real folders and drives: watchers, schedules and Rescan Now were checked by the tests above only.
- A reread replaces the whole source (a folder index crawled again, a list read again); Everything's fast rescan of changed folders only (IDX-025) comes later. A busy folder is read at most every four times its read duration.
- Drives crawled without the service (FAT, ReFS, network, NTFS when the service is not there) are watched only when not NTFS; they have no schedule yet, and Rescan Now on a served NTFS drive indexes everything again.
- The buffer size and rescan-on-full-buffer options, include-only per volume and a Rescan entry in the Index menu come later.
- In a crawled index the rereads are saved with the index (every few minutes and on exit) like journal changes; the drives themselves are read again at each start.

### M3.7c File lists: open, close and the File List Editor

**Design** A file list can be searched in place of the index (D-058): `Core` keeps the opened list next to the index, searches run on it, and the live index keeps changing underneath without rerunning the search; closing the list searches the index again. The File List Editor keeps the list's rows themselves (order and repeats survive editing) and writes them in es.exe's EFU format; other formats are written from a store read back from the rows.

**Built**

- App `filelist.rs`: `read_store`, `read_rows`, `efu_text`, `Row` (path, folder, size, dates, attributes; `of_path` reads one from disk), `Editor` with `open`, `import`, `add_paths` (a folder with everything below it, links listed but not followed), `remove`, `remove_duplicates` (the last row of a path kept, as a reader does), `update` (rows read again from disk, gone ones dropped), `save`, `export`.
- Core: `open_file_list`, `close_file_list`, `opened_list`, `searched`, `editor`; `IndexStatus.file_list`; the refinement cache is cleared on open and close; `announce` does not rerun the search while a list is open.
- The crawl saves its index before it reports ready (a test found the save racing a reader).
- Commands: `open_file_list(path)` (the Open dialog without a path), `close_file_list`, `editor_state`, `editor_action(action, rows)`, `exit_app`.
- UI: File > Open File List (Ctrl+O), Close File List, File List Editor, Exit (Ctrl+Q); the status bar shows the opened list's name, and a double-click closes it; the File List Editor dialog (`FileListEditor.tsx`) with New, Open, Import, Add File, Add Folder, Remove, Remove Duplicates, Update, Search This List, Save, Save As, Export.

**Tests**

- `filelist::tests` (2): a list edited from a real folder (add with subfolders, a repeat removed, saved and read back, imported, updated after a file changed and one was deleted, a row removed); the EFU text with quoted names and folders, and TXT, M3U and CSV exports.
- `core::tests::an_opened_file_list_is_searched_in_place_of_the_index`: a missing list fails; an opened list is searched and named in the status; closing it searches the index again.
- UI: `filelisteditor.test.ts` (FILETIME to milliseconds, row selection).

**Results** All checks pass (369 tests). The engine did not change, so there is no benchmark. Repeated runs of the app tests found a race in an older test: the crawl saved its index after reporting ready, so the test could damage the file and have it overwritten; the crawl now saves first.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --workspace`, twice | Exit 0, 369 tests each time |
| `cargo test -p glass-finder --lib`, six times in a row | 50 passed each time |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 35 tests in 12 files; 327 kB of JavaScript |

**Limits**

- Not tried in the running app with real lists: the dialogs, the editor and the status bar were checked by the build and the tests above only.
- Double-clicking an `.efu` in Explorer and the `-filelist`, `-edit` and `-create-file-list` command line come with M3.11 and M3.8.
- The editor draws the first 5 000 rows (the rest are counted) and adds one file at a time; it has no sorting, search or in-place editing of a row, and Add Folder has no include or exclude filters (EFU-011).
- An opened list is read whole into memory and is not watched; reopen it to see changes.

### M3.7d Recent changes, the index journal and pausing updates

**Design** Recent changes and the journal are both filled from the changes the live updates apply (D-059). The follower compares the apply counts before and after each change to name it: Create, Delete, Rename, Move or Modify, for a file or a folder. The journal keeps those rows with their paths up to `journal_max_size` KB, dropping the oldest. The live index keeps a date recently changed per entry; it is remapped when the store is compacted and published with each update, so views and sorts read it next to the run history. Pause Updates keeps applying changes and saving, and only stops publishing until Update Indexes or resume.

**Built**

- App `journal.rs`: `Journal` (`push`, `query` with an action and a text, `to_csv`, `set_max_kb`, `clear`), `Kind::of_stats`, `action_names`.
- Core: the follower logs each applied change when `journal` or `index_recent_changes` is on (read per batch, so the settings apply at once); `Live.recent`, remapped on compaction; `Core.recent` published with the store; `recent_for` (none for an opened file list); `journal`, `set_paused`, `update_now`, `apply_index_settings`; `IndexStatus.paused`. The publisher waits while paused, and Update Indexes counts as done only once something is published.
- Columns: Date Recently Changed is offered and filled from the live index (`RunValues` carries it; `is_extra`).
- Settings (4): `index_recent_changes` 1, `journal` 1, `journal_max_size` 1024, `monitor_pause` 0; the first three on Options > Indexes.
- Commands: `set_paused`, `update_indexes`, `journal_rows`, `journal_export`, `journal_clear`, `reveal_path`.
- UI: the Index menu (Index Journal, Pause Updates, Update Indexes, Rescan All Now, Force Rebuild, Index Options); the Index Journal dialog (`IndexJournal.tsx`) with Search, Action, Refresh, Open Path, Copy Full Path, Export and Clear; "updates paused" in the status bar.

**Tests**

- `journal::tests` (2): rows kept within the size, newest first, filtered by action and text, CSV; the kind of an applied change.
- `core::tests::live_changes_fill_the_journal_and_recent_changes_and_can_pause`: a created file is logged and gets a recent change; while paused a rename is applied and logged but not published until Update Indexes; a delete is logged with the old path; with the journal off nothing more is logged.
- UI: `indexjournal.test.ts`.

**Results** All checks pass (372 tests). The engine did not change, so there is no benchmark. The test found that Update Indexes could be used up by a publisher round that skipped publishing because the user was typing; the request now stays until something is published.

**Commands and results**

| Command | Result |
|---|---|
| `cargo test --workspace` | Exit 0, 372 tests |
| `cargo fmt --all --check` | Exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | Exit 0 |
| `cargo clippy --workspace --all-targets --target x86_64-unknown-linux-gnu -- -D warnings` | Exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| `npx tsc --noEmit`, `npx vitest run`, `npx vite build` (in `ui`) | Exit 0; 36 tests in 13 files; 331 kB of JavaScript |

**Limits**

- Not tried in the running app: the Index menu, the journal dialog and pausing were checked by the build and the tests above only.
- Recent changes and the journal are in memory only: a restart starts them empty, and "Load recent changes from USN journal" (IDX-008) is not built.
- Only the journal followers feed them; rereads of folder indexes, file lists and crawled drives (M3.7b) do not.
- `rc:` and `date-recently-changed:` searches are not built (FN-005); the column shows and sorts.
- The journal's Source Date Changed column, its log file (`journal_log`) and the size advice dialogs come later. Property indexing is deferred to P5 (PARITY 2.7).
