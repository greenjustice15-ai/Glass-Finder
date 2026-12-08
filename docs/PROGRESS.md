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
- In a new shell without `cargo` on `PATH`, prepend `%USERPROFILE%\.cargo\bin`.
- The default test run stays well under a minute (M1.2: about 3 s of test time after the build). Slow checks are `#[ignore]`d or examples, run in release:

```powershell
cargo test -p gf-engine --release --test synth_roundtrip -- --ignored
cargo test -p gf-testkit --release -- --ignored --nocapture synth_report
cargo run --release -p gf-engine --example store_measure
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
- Current entries (M1.2): `gf-testkit` (path) and `proptest` 1.12 with `default-features = false, features = ["std"]` (no fork or timeout support, so no `tempfile`/`rusty-fork`). Both are dev-dependencies of `gf-engine`. There are no runtime dependencies yet.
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
| M1.3 Query core v1 | Not started | | |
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
