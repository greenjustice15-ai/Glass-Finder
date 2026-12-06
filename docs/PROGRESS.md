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
| M1.2 Entry store | Not started | | |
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
