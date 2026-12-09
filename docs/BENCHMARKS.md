# Glass Finder: Benchmarks

First version: M1.8, 2026-12-09. The final version comes with M6.3 (profiling, regression gate in CI).

## How to run

```powershell
# The tables below (p50 / p95 / p99, bytes per entry, snapshot), about 5 minutes:
cargo run --release -p gf-engine --example bench_report                 # 1M, 2M, 5M
cargo run --release -p gf-engine --example bench_report -- 2000000 --runs=200

# The criterion suite (same operations, compared with the previous run in target\criterion):
cargo bench -p gf-engine
$env:GF_BENCH_ENTRIES = 2000000; cargo bench -p gf-engine -- query
```

- Data: the deterministic synthetic trees of `gf-testkit` (`SynthSpec::new(n)`, M1.2), with the default columns (size, date modified, attributes, date created). Real drives differ in name lengths and folder shapes; C: numbers are in PROGRESS.md (M1.5 to M1.7) and in the app section below.
- Machine: Windows 11, 12 threads, NVMe, release build (Rust 1.100.1). Other programs were running; timings move by about ±30% between runs (M1.3).
- `bench_report` times each row 100 times after 3 warm-up runs and reports p50 / p95 / p99 (nearest rank). A query is timed from parsing the text to the finished result set, as one keystroke costs it, without sorting or rows.

## Phase 1 exit criteria

| Criterion (PLAN.md) | Result | Met |
|---|---|---|
| The 10 benchmark queries under 20 ms p95 on 2M synthetic entries | 9 of 10: the slowest is the OR at 7.5 ms p95. `regex:` is at 24.3 ms p95 (every name goes through the regex engine; a literal prefilter is planned with M3.1, see PROGRESS M1.3) | Not for `regex:` |
| Cold start under 1 s | Engine: a 2M snapshot loads in 41–42 ms, 5M in 110–113 ms (file in the Windows cache). App on C: (1.54M entries, M1.7): searchable and following the journal 0.43–0.51 s after indexing starts | Yes, with the file in the cache; a start right after a reboot is not measured |
| Index at most 100 bytes per entry on disk | 56.7 bytes per entry (synthetic, store and sort data); C: 75 bytes per entry (115.2 MB for 1.54M entries, longer real names plus the MFT columns) | Yes |
| Indexes this PC's NTFS volumes through the service | C: (M1.6, M1.7) | Yes (C: is this PC's only NTFS volume) |

## Engine (`bench_report`, 2026-12-09)

Release build, 12 threads, 100 timed runs per row after 3 warm-up runs; p50 / p95 / p99.

### 1 000 000 entries

| Measure | Result |
|---|---|
| Synthetic tree generated | 0.28 s |
| Store built | 0.10 s, 9.92 million entries per second |
| Sort data built | 163 ms |
| Memory | store 44.7 MB (44.7 bytes per entry) + sort data 12.2 MB (12.2) = 56.9 bytes per entry |
| Snapshot file | 56.7 MB, 56.7 bytes per entry |
| Snapshot save (with flush) | 48 ms (3 runs, median) |
| Snapshot load (file in the Windows cache, all checks) | 23.4 / 24.3 / 24.3 ms |

| Query | Text | Results | p50 / p95 / p99 |
|---|---|---|---|
| Short substring | `rep` | 8 749 | 2.1 / 2.4 / 2.8 ms |
| Long substring | `controller` | 8 548 | 2.3 / 2.4 / 2.5 ms |
| Multi-term AND | `report final pdf` | 0 | 2.5 / 2.7 / 2.9 ms |
| OR | `invoice\|budget` | 25 224 | 4.4 / 4.7 / 5.5 ms |
| Negation | `photo !jpg` | 7 789 | 2.4 / 2.7 / 2.7 ms |
| Wildcard | `*.mp3` | 14 206 | 2.5 / 2.9 / 3.6 ms |
| Path term with `\` | `\src\main` | 48 | 3.5 / 4.1 / 4.2 ms |
| `case:` | `case:Report` | 3 721 | 1.3 / 1.5 / 1.7 ms |
| `file:` + term | `file:config` | 16 008 | 2.3 / 2.5 / 2.6 ms |
| `regex:` | `regex:^report.*\.pdf$` | 107 | 10.6 / 12.3 / 12.7 ms |
| Refinement | `repo` → `repor` | | 0.4 / 0.5 / 0.6 ms |

| Sort switch to | Everything (1 000 000 results) | `rep` (8 749 results) |
|---|---|---|
| Name | 0.4 / 0.5 / 0.6 ms | 0.1 / 0.2 / 0.2 ms |
| Path | 0.4 / 0.4 / 0.5 ms | 0.1 / 0.2 / 0.3 ms |
| Size | 18.7 / 19.8 / 20.2 ms | 0.6 / 0.8 / 0.9 ms |
| Date modified | 19.4 / 23.6 / 24.2 ms | 0.6 / 0.8 / 0.9 ms |

### 2 000 000 entries

| Measure | Result |
|---|---|
| Synthetic tree generated | 0.60 s |
| Store built | 0.20 s, 9.98 million entries per second |
| Sort data built | 446 ms |
| Memory | store 89.4 MB (44.7 bytes per entry) + sort data 24.4 MB (12.2) = 56.9 bytes per entry |
| Snapshot file | 113.4 MB, 56.7 bytes per entry |
| Snapshot save (with flush) | 162 ms (3 runs, median) |
| Snapshot load (file in the Windows cache, all checks) | 40.9 / 42.2 / 42.2 ms |

| Query | Text | Results | p50 / p95 / p99 |
|---|---|---|---|
| Short substring | `rep` | 17 664 | 3.8 / 3.9 / 4.1 ms |
| Long substring | `controller` | 16 934 | 3.9 / 4.1 / 4.2 ms |
| Multi-term AND | `report final pdf` | 2 | 4.4 / 4.5 / 4.6 ms |
| OR | `invoice\|budget` | 50 651 | 7.4 / 7.5 / 7.7 ms |
| Negation | `photo !jpg` | 15 773 | 4.2 / 4.4 / 4.5 ms |
| Wildcard | `*.mp3` | 28 650 | 4.0 / 4.2 / 4.3 ms |
| Path term with `\` | `\src\main` | 73 | 6.6 / 7.2 / 7.6 ms |
| `case:` | `case:Report` | 7 660 | 2.6 / 2.7 / 2.9 ms |
| `file:` + term | `file:config` | 31 711 | 4.0 / 4.1 / 4.3 ms |
| `regex:` | `regex:^report.*\.pdf$` | 170 | 20.2 / 24.3 / 27.4 ms |
| Refinement | `repo` → `repor` | | 0.8 / 1.0 / 1.1 ms |

| Sort switch to | Everything (2 000 000 results) | `rep` (17 664 results) |
|---|---|---|
| Name | 0.8 / 1.0 / 1.0 ms | 0.4 / 0.4 / 0.5 ms |
| Path | 0.8 / 0.9 / 1.3 ms | 0.2 / 0.3 / 0.3 ms |
| Size | 65.0 / 68.4 / 68.6 ms | 1.2 / 1.5 / 1.7 ms |
| Date modified | 65.0 / 68.6 / 79.1 ms | 1.2 / 1.5 / 1.6 ms |

### 5 000 000 entries

| Measure | Result |
|---|---|
| Synthetic tree generated | 1.87 s |
| Store built | 0.57 s, 8.75 million entries per second |
| Sort data built | 1369 ms |
| Memory | store 223.5 MB (44.7 bytes per entry) + sort data 73.6 MB (14.7) = 59.4 bytes per entry |
| Snapshot file | 283.5 MB, 56.7 bytes per entry |
| Snapshot save (with flush) | 251 ms (3 runs, median) |
| Snapshot load (file in the Windows cache, all checks) | 109.6 / 112.8 / 112.8 ms |

| Query | Text | Results | p50 / p95 / p99 |
|---|---|---|---|
| Short substring | `rep` | 43 530 | 9.3 / 9.8 / 10.0 ms |
| Long substring | `controller` | 42 669 | 9.3 / 9.6 / 9.7 ms |
| Multi-term AND | `report final pdf` | 7 | 10.3 / 10.5 / 10.5 ms |
| OR | `invoice\|budget` | 126 926 | 17.3 / 17.9 / 18.7 ms |
| Negation | `photo !jpg` | 39 312 | 10.0 / 10.5 / 11.0 ms |
| Wildcard | `*.mp3` | 71 634 | 9.3 / 9.7 / 9.9 ms |
| Path term with `\` | `\src\main` | 296 | 16.0 / 16.5 / 16.7 ms |
| `case:` | `case:Report` | 18 621 | 6.2 / 6.5 / 6.6 ms |
| `file:` + term | `file:config` | 79 843 | 9.4 / 9.6 / 9.9 ms |
| `regex:` | `regex:^report.*\.pdf$` | 432 | 50.9 / 59.7 / 69.4 ms |
| Refinement | `repo` → `repor` | | 1.9 / 2.1 / 2.2 ms |

| Sort switch to | Everything (5 000 000 results) | `rep` (43 530 results) |
|---|---|---|
| Name | 2.2 / 2.5 / 2.5 ms | 1.3 / 1.3 / 1.4 ms |
| Path | 2.1 / 2.4 / 3.2 ms | 0.5 / 0.5 / 0.6 ms |
| Size | 423.0 / 444.2 / 471.4 ms | 2.9 / 3.5 / 3.9 ms |
| Date modified | 427.5 / 442.9 / 451.9 ms | 3.0 / 3.9 / 4.2 ms |

### What the numbers say

- **Queries** grow linearly with the entry count (about 2 ms per million for a substring on 12 threads). At 5M every query except `regex:` stays under 20 ms p95; the OR (17.9 ms) and the path term (16.5 ms) come closest.
- **Sort switches** by name and path read the saved order (rank columns of the sort data) and stay around 1 ms even for all 5M entries. **Size and date have no rank columns yet**: sorting every entry by them is a comparison sort, 65–69 ms at 2M and 423–444 ms at 5M; for typical result sets (tens of thousands) it stays under 4 ms. Rank columns for size and date with a delta (M1.4, still open) would bring the empty search sorted by size or date to the name sort's level, at 4 bytes per entry each.
- **Memory**: 44.7 bytes per entry for the store and 12.2 for the sort data at 1M and 2M (14.7 at 5M: vector growth); the budget of ARCHITECTURE 3.2 is about 66 with the default columns. Stores from NTFS add 6 bytes (sequence and record columns, M1.5 and M1.7).
- **Building** runs at 9–10 million entries per second from the generator's entries (the MFT scan of C: is bound by reading, about 2 s for 1.5M, PROGRESS M1.5); building the sort data takes longer than the store and is what each live publish pays (ARCHITECTURE 4, M1.6).
- **Snapshot**: the file is a little smaller than the memory (no spare capacity); loading runs at about 2.6 GB/s from the Windows cache, with every checksum and column check.

## Criterion suite (`cargo bench -p gf-engine`, 1M entries)

Criterion 0.7.0, same day, after `bench_report`. Criterion's estimate of the mean time per iteration with its 95% confidence interval (lower, estimate, upper).

| Benchmark | Time |
|---|---|
| `build/store` | 103.8 / 108.1 / 111.2 ms (9.3 million entries per second) |
| `build/sort_data` | 221.1 / 224.6 / 227.7 ms |
| `query/short_substring` | 3.01 / 3.02 / 3.03 ms |
| `query/long_substring` | 3.00 / 3.02 / 3.04 ms |
| `query/multi_term_and` | 3.31 / 3.32 / 3.34 ms |
| `query/or` | 5.71 / 5.73 / 5.75 ms |
| `query/negation` | 3.21 / 3.22 / 3.24 ms |
| `query/wildcard` | 3.02 / 3.03 / 3.05 ms |
| `query/path_term` | 3.86 / 3.89 / 3.92 ms |
| `query/case` | 1.75 / 1.76 / 1.78 ms |
| `query/file_term` | 2.93 / 2.97 / 3.01 ms |
| `query/regex` | 13.7 / 13.8 / 13.9 ms |
| `query/refine_repo_repor` | 0.43 / 0.45 / 0.46 ms |
| `sort_switch/everything/name`, `path` | 0.44 ms, 0.43 ms |
| `sort_switch/everything/size`, `date_modified` | 22.2 ms, 21.8 ms |
| `sort_switch/rep/name`, `path`, `size`, `date_modified` | 0.13, 0.20, 0.69, 0.69 ms |
| `snapshot/save` | 51.8 / 52.5 / 53.2 ms |
| `snapshot/load` | 23.4 / 23.6 / 23.8 ms |

The query means are up to 40% above the `bench_report` medians of the same operations (`rep` 3.0 against 2.1 ms, regex 13.8 against 10.6 ms). Criterion runs each benchmark for seconds without pauses, so the machine runs hotter and the mean includes the slow tail. A first run with criterion 0.8.2 gave similar numbers (10–50% above, regex 16.1 ms); 0.8 was dropped because it needs a C compiler for its `alloca` dependency, which the Linux cross-check on Windows does not have. Criterion compares each run with the previous one in `target\criterion` (`build/sort_data` was reported 18% slower than in the 0.8.2 run: noise of this machine, the same code). For comparing runs this does not matter, as long as they run the same way.

## App (from PROGRESS.md)

| Measure | Result | Source |
|---|---|---|
| Start with the saved index and the journal (C:, 1.54M entries) | searchable and followed 0.43–0.51 s after indexing starts; snapshot load 49–59 ms | M1.7 replay |
| Start reading the MFT through the service (C:) | 2.4–2.6 s | M1.6, M1.7 |
| Keystroke to painted rows (built-in benchmark, C:) | p50 22.8–23.2 ms, p95 35–37 ms | M1.7 replay |
| Scrolling | 16.7 ms frames (60 Hz display) | Phase 2, M1.7 |
| Private bytes while following C: | 364–366 MB (two copies of the store, sort data, WebView not included) | M1.7 replay |

## Not measured yet

- A cold start right after a reboot (snapshot not in the Windows cache), and the time from process start to a visible window.
- The criterion suite at 2M and 5M (only `bench_report` covers them), and a run on another machine.
- A regression gate in CI (M6.3).
