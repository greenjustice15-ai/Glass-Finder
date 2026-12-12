# Glass Finder: Benchmarks

First version: M1.8, 2026-12-09; measured again after M1.4 (orders for size and date, the delta for live changes) the same day. The final version comes with M6.3 (profiling, regression gate in CI).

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
| The 10 benchmark queries under 20 ms p95 on 2M synthetic entries | 9 of 10: the slowest is the OR at 7.4 ms p95. `regex:` is at 24.3 ms p95 (every name goes through the regex engine; a literal prefilter is planned with M3.1, see PROGRESS M1.3) | Not for `regex:` |
| Cold start under 1 s | Engine: a 2M snapshot loads in 50 ms, 5M in 117–122 ms (file in the Windows cache; 41–42 and 110–113 ms before M1.4 added the size and date orders). App on C: (1.54M entries, M1.7): searchable and following the journal 0.43–0.51 s after indexing starts | Yes, with the file in the cache; a start right after a reboot is not measured |
| Index at most 100 bytes per entry on disk | 64.7 bytes per entry (synthetic, store and sort data; 56.7 before M1.4 added the size and date orders); C: 75 bytes per entry before M1.4 (115.2 MB for 1.54M entries, longer real names plus the MFT columns), about 83 with the two orders | Yes |
| Indexes this PC's NTFS volumes through the service | C: (M1.6, M1.7) | Yes (C: is this PC's only NTFS volume) |

## Engine (`bench_report`, 2026-12-09, after M1.4)

Release build, 12 threads, 100 timed runs per row after 3 warm-up runs; p50 / p95 / p99. The M1.8 run before M1.4 is in git history (`6a1a5c1`); what M1.4 changed is listed below the tables.

### 1 000 000 entries

| Measure | Result |
|---|---|
| Synthetic tree generated | 0.24 s |
| Store built | 0.09 s, 10.56 million entries per second |
| Sort data built | 207 ms |
| Memory | store 44.7 MB (44.7 bytes per entry) + sort data 20.2 MB (20.2) = 64.9 bytes per entry |
| Snapshot file | 64.7 MB, 64.7 bytes per entry |
| Snapshot save (with flush) | 53 ms (3 runs, median) |
| Snapshot load (file in the Windows cache, all checks) | 25.3 / 25.9 / 25.9 ms |

| Query | Text | Results | p50 / p95 / p99 |
|---|---|---|---|
| Short substring | `rep` | 8 749 | 1.9 / 2.2 / 2.2 ms |
| Long substring | `controller` | 8 548 | 2.0 / 2.2 / 2.3 ms |
| Multi-term AND | `report final pdf` | 0 | 2.2 / 2.4 / 2.4 ms |
| OR | `invoice\|budget` | 25 224 | 3.8 / 4.0 / 4.4 ms |
| Negation | `photo !jpg` | 7 789 | 2.1 / 2.3 / 2.5 ms |
| Wildcard | `*.mp3` | 14 206 | 2.0 / 2.2 / 2.4 ms |
| Path term with `\` | `\src\main` | 48 | 3.1 / 3.7 / 3.9 ms |
| `case:` | `case:Report` | 3 721 | 1.2 / 1.3 / 1.4 ms |
| `file:` + term | `file:config` | 16 008 | 1.9 / 2.2 / 2.2 ms |
| `regex:` | `regex:^report.*\.pdf$` | 107 | 9.9 / 12.7 / 14.8 ms |
| Refinement | `repo` → `repor` | | 0.4 / 0.4 / 0.6 ms |

| Sort switch to | Everything (1 000 000 results) | `rep` (8 749 results) |
|---|---|---|
| Name | 0.4 / 0.5 / 0.6 ms | 0.1 / 0.2 / 0.2 ms |
| Path | 0.4 / 0.5 / 0.5 ms | 0.2 / 0.2 / 0.2 ms |
| Size | 0.4 / 0.5 / 0.6 ms | 0.4 / 0.4 / 0.5 ms |
| Date modified | 0.4 / 0.5 / 1.6 ms | 0.3 / 0.4 / 0.6 ms |

| Live changes (delta) | 1 000 changed entries | 8 002 changed entries (the rebase limit) |
|---|---|---|
| Delta update (sorts the changed entries) | 0.1 / 0.2 / 0.3 ms | 1.0 / 1.4 / 1.4 ms |
| Everything by name, with the delta | 2.4 / 2.7 / 2.8 ms | 2.2 / 2.7 / 2.9 ms |
| Everything by size, with the delta | 3.0 / 3.4 / 3.7 ms | 3.8 / 6.1 / 6.4 ms |
| `rep` by size, with the delta | 0.2 / 0.3 / 0.3 ms (8 749 results) | 0.3 / 0.3 / 0.3 ms (8 749 results) |
| Rebase (delta merged into new sort data) | 14.1 / 14.6 / 14.6 ms | 21.6 / 22.3 / 22.3 ms |
| Delta memory | 0.3 MB | 0.3 MB |

### 2 000 000 entries

| Measure | Result |
|---|---|
| Synthetic tree generated | 0.59 s |
| Store built | 0.20 s, 9.78 million entries per second |
| Sort data built | 525 ms (1198 ms with Everything's collation, M3.2c; about 400 ms with collation keys, see the M3.2c follow-up below) |
| Memory | store 89.4 MB (44.7 bytes per entry) + sort data 40.4 MB (20.2) = 64.9 bytes per entry |
| Snapshot file | 129.4 MB, 64.7 bytes per entry |
| Snapshot save (with flush) | 108 ms (3 runs, median) |
| Snapshot load (file in the Windows cache, all checks) | 49.9 / 50.3 / 50.3 ms |

| Query | Text | Results | p50 / p95 / p99 |
|---|---|---|---|
| Short substring | `rep` | 17 664 | 3.8 / 3.9 / 4.0 ms |
| Long substring | `controller` | 16 934 | 3.8 / 3.9 / 4.4 ms |
| Multi-term AND | `report final pdf` | 2 | 4.2 / 4.6 / 4.6 ms |
| OR | `invoice\|budget` | 50 651 | 7.2 / 7.4 / 7.6 ms |
| Negation | `photo !jpg` | 15 773 | 4.1 / 4.3 / 4.5 ms |
| Wildcard | `*.mp3` | 28 650 | 3.9 / 4.0 / 4.1 ms |
| Path term with `\` | `\src\main` | 73 | 6.5 / 7.4 / 7.8 ms |
| `case:` | `case:Report` | 7 660 | 2.6 / 2.7 / 2.8 ms |
| `file:` + term | `file:config` | 31 711 | 3.9 / 4.1 / 4.2 ms |
| `regex:` | `regex:^report.*\.pdf$` | 170 | 20.2 / 24.3 / 25.1 ms |
| `size:` (M3.1a) | `size:>1mb` | 130 494 | 0.9 / 1.0 / 1.1 ms |
| `dm:` range (M3.1a) | `dm:2020..2021-06` | 207 213 | 1.5 / 1.7 / 1.9 ms |
| `ext:` list (M3.1a) | `ext:jpg;png;gif` | 317 550 | 5.7 / 5.9 / 6.0 ms |
| `ext:` + `size:` + term (M3.1a) | `ext:pdf size:>100kb report` | 51 | 4.0 / 4.2 / 4.3 ms |
| `stem:` (M3.1b) | `stem:report` | 17 168 | 4.4 / 5.0 / 5.6 ms |
| `parent:` path (M3.1b) | `parent:c:\users` | 7 | 5.0 / 5.6 / 6.5 ms |
| `child:` name (M3.1b) | `child:*.mp3` | 25 915 | 4.8 / 6.1 / 6.9 ms |
| `descendant-count:` (M3.1b) | `descendant-count:>1000` | 979 | 8.7 / 10.2 / 13.1 ms |
| `depth:` + term (M3.1b) | `depth:4 report` | 1 596 | 3.0 / 3.6 / 3.9 ms |
| `dmyear:` (M3.1c, battery) | `dmyear:2015..2018` | 429 079 | 7.9 / 9.3 / 9.9 ms |
| `dmdow:` + `dmtime:` (M3.1c, battery) | `dmdow:saturday;sunday dmtime:9pm..11pm` | 71 458 | 5.4 / 6.2 / 6.3 ms |
| Wildcard date (M3.1c, battery) | `dm:*-12-25` | 5 712 | 7.8 / 9.0 / 9.2 ms |
| `dmyear:` + term (M3.1c, battery) | `dmyear:2020 report` | 1 201 | 5.3 / 5.9 / 6.0 ms |
| `prefix:` (M3.1d, battery) | `prefix:rep` | 15 770 | 4.4 / 4.8 / 4.9 ms |
| `nopunc:` (M3.1d, battery) | `nopunc:reportfinal` | 41 | 18.6 / 19.2 / 19.5 ms |
| Extended wildcards (M3.1d, battery) | `wildcards:*[0-9]#.mp3` | 7 877 | 10.2 / 10.6 / 11.5 ms |
| Entity (M3.1d, battery) | `report&sp:final` | 13 | 3.9 / 4.1 / 4.3 ms |
| `audio:` macro (M3.1d, battery) | `audio:` | 35 674 | 10.8 / 11.3 / 11.6 ms |
| `?no-reorder:` (M3.1d, battery) | `?no-reorder: report final pdf` | 2 | 4.5 / 4.8 / 4.9 ms |
| Property not gathered (M3.1e, battery) | `width:>1000` | 0 | 0.3 / 0.3 / 0.3 ms |
| `sibling-count:` (M3.1e, battery) | `sibling-count:<3` | 33 687 | 8.9 / 9.5 / 10.7 ms |
| UTF-8 path length (M3.1e, battery) | `path-and-name-length-in-utf-8-bytes:>100` | 713 828 | 8.8 / 9.8 / 11.1 ms |
| `sibling:$stem:` (M3.1e, battery) | `ext:jpg sibling:$stem:.raw` | 1 | 31.2 / 32.3 / 32.9 ms |
| `sibling:$stem:` wildcards (M3.1e, battery) | `sibling:$stem:.*` | 18 605 | 253.7 / 272.1 / 290.5 ms |
| Refinement | `repo` → `repor` | | 0.9 / 0.9 / 1.0 ms |

The four M3.1a rows were measured after the others (same machine, mains power, `--runs=30`, 2026-12-09); the 1M and 5M sections do not have them yet. The first `ext:` run, before the ASCII byte comparison, took 12.2 ms p50.

The five M3.1b rows come from a later run the same day (mains power, 100 runs per row); the other rows of that run were within 0.3 ms of the table, `regex:` at 20.8 ms p50. First versions took 16.5 ms for `stem:report` (no name prefilter) and 20.2 ms for `depth:4 report` (depth computed for every entry before the test).

The four M3.1c rows were measured on battery power (the laptop was unplugged), 100 runs per row; the other rows of that run were within about 0.5 ms of the table. Measure them again on mains power before comparing. Earlier versions in the same conditions: 14 to 17 ms with a zone lookup per entry (`jiff` `to_offset`, 128-bit arithmetic), 9 to 11 ms with the offset table and a binary search; `dmyear:2020 report` took 18.3 ms while the date part ran before the name scan.

The six M3.1d rows come from a run on 2026-12-10, again on battery power, 100 runs per row; the other rows of that run were within about 1 ms of the table. `nopunc:` cannot search the raw names for its literal (punctuation may split it), so it scans for the literal's rarest byte and checks that an ASCII name holds every byte of the literal before folding it: 52.6 ms p50 when every name was folded, 31.7 ms with an ASCII byte loop for the fold, 18.6 ms with the byte checks. `audio:` (41 extensions) took 14.5 ms while the extensions were compared one by one; a binary search brought it to 10.8 ms. Measure the M3.1c and M3.1d rows again on mains power before comparing.

The five M3.1e rows come from a run on 2026-12-10, on battery power, 100 runs per row; the other rows of that run were within about 0.5 ms of the table. A property that is not gathered resolves to nothing when the query is parsed. `sibling:$stem:.raw` took 242 ms as a pass over the whole store with the standard hasher, 58 ms once the pass only built the table and the term became a per-entry test on what the other terms leave (the JPEGs), and 31 ms with only the names ending in the template's literal tail (`.raw`) in the table. With wildcards in the template every name goes into a table sorted by folder and folded name, and each entry looks up the siblings that start with its expansion's literal prefix; `sibling:$stem:.*` alone expands all 2 million entries, hence 254 ms. Measure the M3.1c to M3.1e rows again on mains power before comparing.

M3.2c (2026-12-11, mains power, 100 runs per row, 2M only): building the sort data takes 1198 ms instead of 525 ms, because the name order now uses Everything's collation (D-018: folders first, numbers by value, hyphens ignored, scripts in Everything's order) instead of comparing case-folded bytes; the rebase takes 29 / 46 ms (1 000 / 11 908 changed entries) instead of 24 / 39 ms, and the sort data 40.8 MB. Every query row was within the usual spread of the table (the slowest change: `ext:jpg;png;gif` 8.1 ms p50, `sibling:$stem:.*` 316 ms, `regex:` 22.4 ms). On mains power the M3.1c to M3.1e rows read: `dmyear:2015..2018` 7.6 ms, `dm:*-12-25` 7.5 ms, `dmyear:2020 report` 5.5 ms, `prefix:rep` 5.5 ms, `nopunc:reportfinal` 21.4 ms, `wildcards:*[0-9]#.mp3` 11.1 ms, `audio:` 11.6 ms, `sibling-count:<3` 8.3 ms (p50). Result counts that changed on purpose: `dmdow:saturday;sunday dmtime:9pm..11pm` finds 47 528 (a time range now ends at its end time, D-044), `sibling-count:<3` 33 689 (the roots are siblings of each other), `sibling:$stem:.*` 18 602 (wildcard patterns fold one character to one, D-024).

M3.2c follow-up, collation keys (2026-12-11, mains power, 100 runs per row, 2M only): the build sorts each name's collation key once and then only integers, and the rebase breaks size and date ties by name rank (ARCHITECTURE 3.6). The machine ran slower that evening than for the table (`rep` 6.2 to 7.3 ms p50 instead of 3.8 ms), so the M3.2c build (from its commit, in a temporary worktree) and the new one ran alternately, twice each, in the same conditions. Building the sort data: 1269 / 1419 ms before, 395 / 409 ms after (525 ms before M3.2c, on a faster evening). Rebase, 1 000 changed entries: 27.7 / 31.0 ms before, 24.4 / 24.4 ms after; 11 908 changed entries: 47.5 / 49.0 ms before, 38.2 / 37.3 ms after. The sort data takes 40.0 MB (20.0 bytes per entry) instead of 40.8 MB, because the orders are now allocated to their exact length. The delta update (2.4 / 2.5 ms after, 1.8 / 2.5 ms before at 11 908 entries) and the sorts with a delta, which still compare names, stayed within the spread; the query rows moved with the machine by the same factor for both builds.

| Sort switch to | Everything (2 000 000 results) | `rep` (17 664 results) |
|---|---|---|
| Name | 0.8 / 0.9 / 1.1 ms | 0.5 / 0.5 / 0.6 ms |
| Path | 0.8 / 0.9 / 0.9 ms | 0.3 / 0.3 / 0.4 ms |
| Size | 0.8 / 0.9 / 1.0 ms | 0.6 / 1.0 / 1.3 ms |
| Date modified | 0.8 / 0.8 / 0.9 ms | 0.6 / 0.7 / 0.7 ms |

| Live changes (delta) | 1 000 changed entries | 11 908 changed entries (the rebase limit) |
|---|---|---|
| Delta update (sorts the changed entries) | 0.1 / 0.2 / 0.2 ms | 1.4 / 1.8 / 2.0 ms |
| Everything by name, with the delta | 4.0 / 4.7 / 5.0 ms | 3.7 / 4.7 / 4.9 ms |
| Everything by size, with the delta | 5.3 / 6.2 / 6.3 ms | 9.6 / 11.4 / 12.4 ms |
| `rep` by size, with the delta | 0.7 / 0.9 / 0.9 ms (17 664 results) | 0.7 / 0.7 / 0.9 ms (17 664 results) |
| Rebase (delta merged into new sort data) | 24.3 / 25.4 / 25.4 ms | 39.3 / 41.6 / 41.6 ms |
| Delta memory | 0.5 MB | 0.6 MB |

### 5 000 000 entries

| Measure | Result |
|---|---|
| Synthetic tree generated | 1.90 s |
| Store built | 0.68 s, 7.36 million entries per second |
| Sort data built | 1870 ms |
| Memory | store 223.5 MB (44.7 bytes per entry) + sort data 113.6 MB (22.7) = 67.4 bytes per entry |
| Snapshot file | 323.5 MB, 64.7 bytes per entry |
| Snapshot save (with flush) | 277 ms (3 runs, median) |
| Snapshot load (file in the Windows cache, all checks) | 116.7 / 122.1 / 122.1 ms |

| Query | Text | Results | p50 / p95 / p99 |
|---|---|---|---|
| Short substring | `rep` | 43 530 | 8.7 / 9.0 / 9.1 ms |
| Long substring | `controller` | 42 669 | 9.0 / 9.4 / 9.5 ms |
| Multi-term AND | `report final pdf` | 7 | 10.1 / 10.3 / 10.4 ms |
| OR | `invoice\|budget` | 126 926 | 17.1 / 17.5 / 17.8 ms |
| Negation | `photo !jpg` | 39 312 | 9.8 / 9.9 / 9.9 ms |
| Wildcard | `*.mp3` | 71 634 | 9.6 / 10.4 / 10.8 ms |
| Path term with `\` | `\src\main` | 296 | 16.2 / 18.3 / 19.1 ms |
| `case:` | `case:Report` | 18 621 | 6.1 / 6.5 / 6.6 ms |
| `file:` + term | `file:config` | 79 843 | 9.4 / 10.0 / 10.5 ms |
| `regex:` | `regex:^report.*\.pdf$` | 432 | 50.3 / 58.5 / 68.3 ms |
| Refinement | `repo` → `repor` | | 1.9 / 2.2 / 2.3 ms |

| Sort switch to | Everything (5 000 000 results) | `rep` (43 530 results) |
|---|---|---|
| Name | 2.1 / 2.5 / 2.9 ms | 1.4 / 1.5 / 1.6 ms |
| Path | 2.1 / 2.4 / 2.6 ms | 0.6 / 0.8 / 0.8 ms |
| Size | 2.1 / 2.3 / 2.4 ms | 2.2 / 2.4 / 2.5 ms |
| Date modified | 2.2 / 2.7 / 2.8 ms | 2.1 / 2.4 / 2.6 ms |

| Live changes (delta) | 1 000 changed entries | 23 627 changed entries (the rebase limit) |
|---|---|---|
| Delta update (sorts the changed entries) | 0.2 / 0.2 / 0.2 ms | 4.6 / 5.7 / 6.1 ms |
| Everything by name, with the delta | 9.6 / 11.2 / 11.5 ms | 9.7 / 11.7 / 11.8 ms |
| Everything by size, with the delta | 12.3 / 16.0 / 16.5 ms | 24.9 / 26.4 / 27.3 ms |
| `rep` by size, with the delta | 2.0 / 2.2 / 2.9 ms (43 530 results) | 2.0 / 2.4 / 2.7 ms (43 530 results) |
| Rebase (delta merged into new sort data) | 66.5 / 68.8 / 68.8 ms | 107.9 / 143.9 / 143.9 ms |
| Delta memory | 1.3 MB | 1.4 MB |

### What the numbers say

- **Queries** grow linearly with the entry count (about 2 ms per million for a substring on 12 threads). At 5M every query except `regex:` stays under 20 ms p95; the path term (18.3 ms) and the OR (17.5 ms) come closest.
- **Sort switches** read the saved order of each column and stay around 1 ms for all 2M entries and 2–3 ms for 5M, in every column. Before M1.4, size and date had no saved order: sorting every entry by them was a comparison sort, 65–69 ms at 2M and 423–444 ms at 5M.
- **Live changes** (M1.4) no longer rebuild the sort data: the changed entries are sorted as a delta (0.2 ms for 1 000 changed entries, 2 ms at the limit for 2M) and merged into each sort. The empty search with the largest delta takes 4–5 ms by name and 10–12 ms by size at 2M (the changed entries here are mostly new sizes, which only the size and date orders must place again; new files go into every order). Past the limit the delta is merged into new sort data in 40 ms at 2M; a build takes 0.5 s and is needed only after a folder of the base was renamed or moved, or a compaction.
- **Memory**: 44.7 bytes per entry for the store and 20.2 for the sort data at 1M and 2M (22.7 at 5M: vector growth), 64.9 in all; the budget of ARCHITECTURE 3.2 is about 66 with the default columns. Stores from NTFS add 6 bytes (sequence and record columns, M1.5 and M1.7). Before M1.4 the sort data took 12.2 bytes (no size and date orders). A delta takes under 2 MB, a copy of the change log 2 bits per entry.
- **Building** runs at 9–10 million entries per second from the generator's entries (the MFT scan of C: is bound by reading, about 2 s for 1.5M, PROGRESS M1.5); building the sort data takes 0.2 s at 1M, 0.5 s at 2M and 1.9 s at 5M (more than the store), and is now paid after a full read, not on every live publish.
- **Snapshot**: the file is a little smaller than the memory (no spare capacity); loading runs at about 2.6 GB/s from the Windows cache, with every checksum and column check.

## Criterion suite (`cargo bench -p gf-engine`, 1M entries)

Criterion 0.7.0, same day, after `bench_report`; the `build` and `sort_switch` groups again after M1.4. Criterion's estimate of the mean time per iteration with its 95% confidence interval (lower, estimate, upper).

| Benchmark | Time |
|---|---|
| `build/store` | 103.8 / 108.1 / 111.2 ms (9.3 million entries per second) |
| `build/sort_data` | 227.8 / 228.7 / 229.9 ms (after M1.4, with the size and date orders; 224.6 ms before) |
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
| `sort_switch/everything/name`, `path` | 0.41 ms, 0.40 ms (after M1.4) |
| `sort_switch/everything/size`, `date_modified` | 0.41 ms, 0.62 ms (after M1.4; 22.2 and 21.8 ms before) |
| `sort_switch/rep/name`, `path`, `size`, `date_modified` | 0.14, 0.23, 0.29, 0.30 ms (after M1.4; size and date 0.69 ms before) |
| `snapshot/save` | 51.8 / 52.5 / 53.2 ms |
| `snapshot/load` | 23.4 / 23.6 / 23.8 ms |

The query means are up to 40% above the `bench_report` medians of the same operations (`rep` 3.0 against 2.1 ms, regex 13.8 against 10.6 ms). Criterion runs each benchmark for seconds without pauses, so the machine runs hotter and the mean includes the slow tail. A first run with criterion 0.8.2 gave similar numbers (10–50% above, regex 16.1 ms); 0.8 was dropped because it needs a C compiler for its `alloca` dependency, which the Linux cross-check on Windows does not have. Criterion compares each run with the previous one in `target\criterion` (`build/sort_data` was reported 18% slower than in the 0.8.2 run: noise of this machine, the same code). For comparing runs this does not matter, as long as they run the same way.

### Checks after Phase 3 milestones

Each milestone that changes the engine runs `bench_report` at 2M against the build before it (alternately, from a detached worktree when the machine is noisy). Only the rows that moved are listed; PROGRESS.md has the details.

| Milestone | Conditions | Result |
|---|---|---|
| M3.3 Search features | battery, old and new build alternately, two runs each | No regression: `rep` 4.1–4.6 ms p50 for both builds, `regex:` 19.0–21.7 ms, `audio:` 10.6 against 10.9–11.0 ms, refinement 0.9–1.0 ms, sort data 330–384 ms. To be measured again on mains power |
| M3.4 Results view | battery, old and new build alternately, two runs each | No regression: `rep` 4.1–4.2 ms p50 old, 4.4–4.7 ms new; `regex:` 19.6–20.3 against 20.0–22.8 ms; `audio:` 10.7–10.9 against 10.7–11.1 ms; saved-order switches 0.9–1.2 ms. New rows (sorts without a saved order): `rep` 3.8–5.4 ms, all 2M entries 160–720 ms. To be measured again on mains power |
| M3.3 to M3.5, again | started on mains power (`BatteryStatus` 1 at the end), the build before M3.3 (6f468dc) and the M3.5 build alternately, two runs each | No regression: `rep` 3.8–4.1 ms p50 old, 4.1 ms new; `regex:` 19.7–19.8 against 18.5–19.8 ms; `audio:` 9.6–10.9 against 9.6–9.7 ms; refinement 0.9 ms; saved-order switches 0.9–1.3 ms; sort data 285–346 ms. Sorts without a saved order: `rep` 4.8–5.6 ms, all 2M entries 640–740 ms |
| M3.7a | on battery, the M3.6 build (3fc083f) and the M3.7a build alternately, two runs each, plus the M3.6 tree with only `index::exclude` added | No regression on the search path: `rep` 4.1–4.2 ms p50 in all; `audio:` 9.6–9.7 ms; refinement 0.9 ms; Extension then size 634–642 ms. `regex:` 19.3–19.4 against 21.0–21.3 ms, and the same 1 ms with only the new module added (20.0–20.1 against 20.9–21.1 ms): binary layout, not search |
| M3.7b | on battery, the M3.7a build and the M3.7b build alternately, two runs each | No regression: `rep` 4.1–4.2 ms p50; `regex:` 21.6–21.7 against 21.1–21.6 ms; `audio:` 9.7 ms; refinement 0.9 ms; Extension then size 639–653 against 645–662 ms |

## App (from PROGRESS.md)

| Measure | Result | Source |
|---|---|---|
| Start with the saved index and the journal (C:, 1.54M entries) | searchable and followed 0.19–0.27 s after indexing starts, snapshot load 52–55 ms (M1.7: 0.43–0.51 s, 49–59 ms) | M1.4 live test (mains power) |
| Start reading the MFT through the service (C:) | 2.4–2.6 s | M1.6, M1.7 |
| Keystroke to painted rows (built-in benchmark, C:) | p50 25.0–25.2 ms, p95 36.4–38.1 ms with highlighted rows (M1.7: p50 22.8–23.2, p95 35–37 ms). On battery about 1.5 times that: the CPU clocks down between keys | M1.4 live test |
| Scrolling | 16.7 ms frames (60 Hz display) | Phase 2, M1.7, M1.4 |
| Private bytes while following C: | 364–366 MB (two copies of the store, sort data, WebView not included) | M1.7 replay |

## Not measured yet

- A cold start right after a reboot (snapshot not in the Windows cache), and the time from process start to a visible window.
- The criterion suite at 2M and 5M (only `bench_report` covers them), and a run on another machine. The delta (live changes) is measured only by `bench_report`.
- The delta on a real drive's change pattern: the publisher's times on C: were not measured after M1.4.
- A regression gate in CI (M6.3).
