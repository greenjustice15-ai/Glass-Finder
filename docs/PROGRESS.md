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

- Packages are named `gf-<crate>`, so library paths are `gf_engine`, `gf_protocol` and so on.
- The two binaries are thin `main.rs` files over their library. Logic stays testable in the library, and `pub` library items never trip dead-code warnings on Linux (see the platform policy below).
- `src-tauri` and `ui` join the workspace in Phase 2.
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
- The executables carry the Glass Finder icon, version information and a manifest (`gf-build` in each `build.rs`; needs the Windows SDK's `rc.exe`, part of the C++ build tools). Started by a double-click in Explorer, `gf.exe` and `GlassFinderService.exe` show a message box that explains what they are (`gf-winapp`) instead of a console window that closes at once. The icon's source is `assets/icon/glassfinder.svg`; `assets/icon/build-icon.ps1` renders the `.ico` and `.png` with headless Edge.
- In a new shell without `cargo` on `PATH`, prepend `%USERPROFILE%\.cargo\bin`.
- The default test run stays well under a minute (M1.2: about 3 s of test time after the build; M1.3: about 25 s, mostly the query tests' cross-checks against the naive evaluator in debug builds). Slow checks are `#[ignore]`d or examples, run in release:

```powershell
cargo test -p gf-engine --release --test synth_roundtrip -- --ignored
cargo test -p gf-testkit --release -- --ignored --nocapture synth_report
cargo run --release -p gf-engine --example store_measure
cargo run --release -p gf-engine --example query_measure
```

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
| M1.4 Sorting and results | Not started | | |
| M1.5 NTFS and crawler sources | Not started | | |
| M1.6 Service | Not started | | |
| M1.7 Persistence | Not started | | |
| M1.8 Benchmarks | Not started | | |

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
