# Glass Finder: Architecture

Status: draft for review, 2026-12-06. Companion documents: [PARITY.md](PARITY.md) (what must work), [PLAN.md](PLAN.md) (order and estimates).

## 1. Goals that drive the design

| Target (from the brief) | What it forces |
|---|---|
| Search-as-you-type under 20 ms on 2M files | In-memory columnar index, SIMD scans on all cores, no per-keystroke allocation of the full result set, incremental refinement |
| Cold start to searchable under 1 s | Binary snapshot loaded with large sequential reads, then replay only the USN delta per volume |
| 120 fps scrolling | The UI never holds the result set. It asks for row windows (`get_rows(start, count)`) and caches them |
| Idle RAM under 150 MB | About 66 bytes per entry in RAM with default columns; optional columns cost only when enabled; see 3.4 for the WebView2 caveat |
| Index under about 100 bytes per file on disk | Same columnar layout on disk, optional zstd per section |
| Least privilege | Unelevated app; a tiny elevated service that only streams file metadata |
| Everything parity | One query engine, used by the UI, the CLI, the IPC server, HTTP and ETP, so behaviour cannot drift between interfaces |

## 2. Processes

```mermaid
flowchart LR
    subgraph User session (unelevated)
        APP["GlassFinder.exe<br/>engine + windows + tray<br/>IPC compat + HTTP/ETP + remote API"]
        WV["WebView2<br/>React UI"]
        CLI["gf.exe<br/>es-compatible CLI"]
        TP["3rd-party tools<br/>(Everything SDK users)"]
    end
    subgraph LocalSystem
        SVC["GlassFinderService.exe<br/>MFT + USN reader"]
    end
    VOL[("NTFS / ReFS volumes")]
    FS[("FAT, exFAT, network,<br/>folder indexes")]

    APP <-- "Tauri IPC (commands, events)<br/>custom URI schemes (icons, thumbnails)" --> WV
    CLI -- "\\.\pipe\GlassFinder ..." --> APP
    TP -- "WM_COPYDATA (IPC v1/v2)<br/>\\.\PIPE\Everything IPC ... (v3)" --> APP
    APP <-- "\\.\pipe\GlassFinder Service<br/>(authenticated, metadata only)" --> SVC
    SVC -- "raw volume reads,<br/>FSCTL_READ_USN_JOURNAL" --> VOL
    APP -- "FindFirstFileExW,<br/>ReadDirectoryChangesW" --> FS
```

| Process | Privilege | Role |
|---|---|---|
| `GlassFinder.exe` | user | Owns the index in memory, runs every query, hosts the window(s), the tray icon, the global hotkeys, the IPC compatibility endpoints, the HTTP/ETP servers and the remote API. One process per instance name |
| WebView2 children | user | Render the React UI. Created with the first window |
| `GlassFinderService.exe` | LocalSystem | Opens volumes, reads the MFT and the USN journal, returns metadata records. Holds no index. Never reads file contents. About 1 to 5 MB of RAM |
| `gf.exe` | user | es.exe-compatible command-line client. Talks to `GlassFinder.exe` over the Glass Finder pipe; falls back to the Everything-compatible IPC |

Why one main process instead of a separate engine daemon: queries from the UI then cost a function call, not a pipe round trip, and the same arrangement is what Everything itself uses. The cost (a UI crash takes the engine down) is handled by fast restart from the snapshot plus USN replay.

When the service is not installed, `GlassFinder.exe` indexes NTFS volumes with the folder crawler instead (slower; no admin needed), or reads the MFT itself when the user runs it elevated. This mirrors Everything's three modes: service, "run as administrator", folder indexing.

## 3. Engine (`crates/engine`)

The engine is a library. It has no UI code and no Tauri dependency. The query modules have no Windows dependency at all, so the parser, evaluator and their tests and fuzz targets also build on Linux CI.

### 3.1 Modules

| Module | Responsibility |
|---|---|
| `index::store` | Columnar entry store, string pool, tombstones, id allocation |
| `index::volume` | Per-volume state: serial, file system, USN journal id and checkpoint, MFT-record-to-entry map |
| `index::snapshot` | Save and load the on-disk snapshot (3.5) |
| `index::tree` | Parent links, lazy children index (CSR), folder sizes, child counts, depth |
| `ntfs` | Pure parsers: MFT FILE records (fixups, `$STANDARD_INFORMATION`, `$FILE_NAME`, `$DATA`, `$ATTRIBUTE_LIST`), USN_RECORD_V2/V3. Tested against recorded fixtures, no live volume needed (M1.5: built as `source::ntfs`, see 3.2) |
| `source` | `Source` trait plus implementations: `ServiceNtfs` (via the service), `DirectNtfs` (when elevated), `Crawler` (FindFirstFileExW, parallel), `FileList` (EFU) (Phase 2: `source::crawler`, a function over `std::fs` rather than a trait implementation yet) |
| `watch` | Change application: USN batches from the service, ReadDirectoryChangesW for crawled roots, scheduled rescans |
| `query::lex`, `query::parse` | Everything grammar to AST (precedence options, modifiers, functions, entities, macros) |
| `query::plan` | Normalise, expand macros and filters, attach cost estimates, reorder (unless `no-reorder:`), detect refinement |
| `query::eval` | Evaluate the plan over entry ranges in parallel; produces a `ResultSet` |
| `query::text` | Matchers: substring, whole word, prefix, suffix, wildcard (compiled), regex, case and diacritic folding, punctuation and white-space stripping |
| `query::func` | Function registry generated from the property catalog: name, aliases, value type, comparator, cost class |
| `query::value` | Size, date, duration, attribute and number literal parsing, precision ranges, `unknown`, `;` lists |
| `sort` | Fast-sort rank columns, delta merge, radix sort of result ids, secondary and tertiary keys (M1.4: built as `results::sort`, see 3.6) |
| `results` | Result sets, windowed row fetch, highlighting, live patching when the index changes (M1.4: `results::SortIndex` with a delta, `SortedResults` and `rows(start, count)`, `results::Highlighter`; live patching is a re-run of the search after each publish, Phase 2) |
| `props` | Property catalog (generated from `Everything3.h`, MIT, credited), gatherers, property index (Phase 3 and 5) |
| `efu` | EFU read and write; CSV, TXT, TSV, JSON, M3U, M3U8 export |
| `history` | Search history and run history (CSV files compatible with Everything's) (M3.3: built as `lists`, with filters, bookmarks and user macros) |
| `lists` | M3.3: filters, bookmarks, user macros, search and run history; their CSV files (D-050) and the macro table they make (`macro_table`) |
| `query::macros`, `query::advanced` | M3.3: expansion of user macros before parsing (D-051); the Advanced Search dialog's search text |
| `results::spec` | M3.4: sorts without a saved order: up to three keys of any column or property, sort-mix, unknown last (`SortSpec`, `SortedResults::with_spec`, D-052) |
| `index::exclude` | M3.7: exclusions (hidden, system, folder and file filters), grafting one store's roots into another, depth limits (D-056) |
| `efu::export` | M3.5: results as EFU, CSV, TSV, TXT, JSON, HTML, M3U, M3U8 with raw values (D-054) |

### 3.2 Entry store

Every file or folder is an entry with a `u32` id (4 billion entries; real indexes stay far below). Columns are separate vectors (struct of arrays):

| Column | Type | Bytes | Always | Notes |
|---|---|---|---|---|
| name offset | `u32` | 4 | yes | Into the name pool. Pool holds `len: u8 or u16 varint` then UTF-8 bytes |
| name bytes | pool | ~18 average | yes | UTF-8. NTFS names are UTF-16; converted once at index time (unpaired surrogates kept with WTF-8) |
| parent | `u32` | 4 | yes | Entry id of the parent folder, `ROOT` for volume roots |
| flags | `u16` | 2 | yes | folder, root, tombstone, hard-link secondary, offline, volume index bits |
| MFT sequence | `u16` | 2 | NTFS | Validates USN file references against reused MFT records |
| MFT record | `u32` | 4 | NTFS | Rebuilds the record-to-entry maps after a snapshot load (M1.7) |
| size | `u64` | 8 | default on | Files; folders when folder size is indexed |
| date modified | `u64` FILETIME | 8 | default on | |
| date created / accessed | `u64` | 8 each | optional | |
| attributes | `u32` | 4 | optional | |
| rank per fast-sort column | `u32` | 4 each | name, path; others optional | See 3.6 (M1.4: an order per column plus the name rank, 20 bytes for name, path, size and date) |

Per volume, a dense `Vec<u32>` maps MFT record number to entry id (4 bytes per record). Hard links (one record, several names) chain through a small side table.

With Everything's default columns (size, date modified, name and path sorts, size and date sorts) this is about 66 bytes per entry, or roughly 130 MB for 2 million files. Each optional column adds 4 or 8 bytes per entry, and the Options page shows the cost the way Everything does.

Strings are UTF-8 because file names are mostly ASCII: half the memory of UTF-16 and directly usable by byte-oriented SIMD search. Case-insensitive matching does not need a second folded copy of the pool (3.3).

#### Decisions made in M1.2

Code: `gf_engine::index::store` and `gf_engine::index::tree`. Measured on the synthetic trees (PROGRESS.md, M1.2): 44.7 bytes per entry with the default columns (budget above: about 47 without ranks and MFT map).

- **Names.** Stored exactly as given, no normalisation. The pool is UTF-8, except that an unpaired UTF-16 surrogate is kept as WTF-8, so `Name::to_utf16` gives NTFS's name back unchanged; `to_string_lossy` shows U+FFFD. A name is 1 to 255 UTF-16 units (at most 765 bytes); anything else is a `NameError`, never a panic. The varint is 1 byte below 128 bytes, else 2.
- **Flags.** Bits 0 to 3: folder, root, tombstone, reconstructed (file-list folders). Reserved for M1.5: hard-link secondary (bit 4), offline (bit 5), volume index (bits 12 to 15). The MFT sequence column arrives with M1.5 as one more plain `Vec<u16>`. (M1.5 uses bit 4 and adds the column; offline and the volume index wait for M1.6.)
- **Ids are not recycled.** A delete sets the tombstone flag; every iterator skips tombstones. Ids are reclaimed only by `Store::compact()`, which returns an old-to-new `IdMap`. Why: a reused id would put a new name out of pool order and could sit below its parent's id (breaking both orders below), and it would silently change what ids held by result sets and rank columns mean. A compaction is one explicit event that M1.4's ranks and M1.7's snapshot remap through the map. When to compact (tombstone share, idle time) is the writer's policy, decided with M1.6.
- **Name order (for M1.3).** After a bulk build or a compaction, names sit in the pool in id order with no gaps, so a scanner walks the pool and maps a hit to its entry with a forward cursor over the offset column. An insert appends its name at the end and keeps that order (its id is the largest). A rename appends the new name at the end, leaves the old bytes as dead space, and lists the id in `names_out_of_order()` (ascending); its offset then points past `ordered_name_end()`. While that list is not empty, inserts are listed too. Contract for the scanner: walk `name_pool()[..ordered_name_end()]`; with the cursor skip listed and tombstoned ids; reject a hit that does not lie inside the name the cursor points at (dead space belongs to no entry); then test the listed ids one by one. `name_order_intact()` says when there is nothing listed and no dead space. Compaction restores the order.
- **Parent order (for M1.3).** After a bulk build or a compaction, every parent id is smaller than its children's ids and each folder's children are adjacent (parent-first breadth-first order). Inserts keep "parent id < child id" (new ids are the largest); renames, metadata updates and deletes do not touch it. Only a move can break it, when the entry lands under a folder with a larger id (a folder moved into a newer folder). The store counts live entries whose parent id is larger than their own, so `parent_order_intact()` is O(1); M1.3's one-pass path matching uses it to choose between the linear pass and a fallback. Sibling adjacency is not kept after inserts and moves.
- **Plain columns (for M1.4, M1.7).** Every column is a plain `Vec` of fixed-width values; optional columns are `Option<Vec<_>>` and allocate nothing when off. The children index is derived data and is not part of a snapshot.
- **Single writer (3.7).** Mutations take `&mut self`; reads take `&self` and have no interior mutability; `Store` is `Send + Sync` (tested). The lazy children index is therefore built by the writer: `ensure_children(&mut self)` builds it from the parent column (O(n), 6 ms for 1M entries); `children()` and `child_counts()` return `None` while it is not built. Tombstones need no index change; inserts and moves add the child to a small per-parent patch list, and once that list passes `max(4096, len / 32)` entries the index is dropped and the next `ensure_children` rebuilds it. The writer calls `ensure_children` at the end of a batch. The index costs 8 bytes per entry while built (not in the budget above, which assumed M1.3 needs no children: its path matching uses the parent-order pass).
- **Folder sizes.** A folder's slot in the size column holds the total size of the live files below it, computed in bulk by the builder (one pass over ids in reverse, or a breadth-first order when the parent order is broken) and kept exact by every mutation through the ancestor chain (O(depth)). Unknown file sizes count as 0, so a folder size is always known (PARITY D-019). Sizes given for folders (EFU rows) are ignored.
- **Bulk loads.** `StoreBuilder` takes entries in any order, keyed by a caller's `u64` (MFT record numbers in M1.5, counters for the crawler and EFU) with the parent's key. Duplicate keys: the last data wins at the first position. Entries whose parent key is unknown, not a folder, or themselves are reported as orphans and dropped with everything below them, as are parent cycles. The output is parent-first breadth-first, children in the order they were added, names in id order, folder sizes computed.
- **Paths.** Everything's form: a root's name is `C:` (or `\\server\share`), its full path is `C:`, and below it `C:\Users\Desktop`. Depth is the number of ancestors (a root is 0).

#### Decisions made in M1.5

Code: `gf_engine::source::ntfs` (`boot`, `runs`, `record`, `usn`, `volume`). Tested on hand-built records and volume images (PROGRESS.md, M1.5), and on C: (1.48 million entries in about 2 s, the same paths as the crawler apart from folders the crawler cannot list).

- **Where the code lives.** The parsers sit in `source::ntfs` next to the crawler, not in a top-level `ntfs` module (3.1): they serve only the NTFS sources, and the service (M1.6) uses them through `gf-engine`. They are pure functions over byte slices and build and run on Linux; only `DirectNtfs` (opening `\\.\X:`) is `cfg(windows)`. It opens the volume through `std::fs` (`GENERIC_READ`, sharing read, write and delete) and reads with `seek_read`, so it needs no `unsafe`.
- **Errors, not panics.** Every offset and length from the disk is checked (`ParseError`: not NTFS, not a FILE record, `BAAD`, fixup mismatch, corrupt field). A bad record in a scan is counted and skipped; only a bad boot sector or `$MFT` record stops a scan. `$MFT`'s runs must lie inside the volume and may not be sparse, which also bounds the record count by the volume size. Five proptests feed random and corrupted input (records, USN buffers, whole images) to every parser.
- **Keys.** The builder key is the MFT record number; a parent key is the parent's record number from `$FILE_NAME`. A further hard-link name gets key `record | link << 48` (record numbers have 48 bits). The parent's sequence number in `$FILE_NAME` is not compared during the scan: an in-use record cannot sit in a deleted folder.
- **Which names.** Every `$FILE_NAME` except DOS-only 8.3 names (namespace 2), without repeated (parent, name) pairs. Win32 and POSIX names are both real names. The first name in attribute order is the primary entry. The others become entries of their own, flagged `HARD_LINK_SECONDARY`, with the same size and dates. Folders cannot have hard links, so a folder keeps only its first name. Folder sizes count every name, like the crawler (which also lists each link with its full size).
- **What is left out.** Records 0 to 15 except the root (5) are NTFS system files, and the entries directly below them (the `$Extend` tree) are counted as skipped, not as orphans. Windows hides both from directory listings, and Everything does too. Unused records and extension records are not entries.
- **Metadata** matches the crawler: dates and attributes from `$STANDARD_INFORMATION` (what `FindFirstFileExW` reports), the directory bit added for folders, the size of the unnamed `$DATA` (resident length or the first extent's data size). Named streams do not count. A file without `$DATA` has size 0.
- **Attribute lists.** A record with `$ATTRIBUTE_LIST` waits until the scan ends and then takes the names and the data size from the extension records that name it as base (with matching sequence). This needs no read of the list itself and does not depend on record order. For `$MFT` itself the list is read (resident or not), because its extension records hold the later `$DATA` extents needed to find the rest of the MFT.
- **Reading.** One thread reads the MFT along its runs into 8 MiB buffers of whole records (records split across fragments are joined). The calling thread parses each buffer's records in parallel with rayon while the next buffer is read (a channel of 2 bounds the memory), then feeds the builder. The record count is the smaller of `$DATA`'s data and initialised sizes over the record size. Raw reads past the initialised size would return stale disk contents. `$MFT`'s `$BITMAP` is not used: the in-use flag of each record decides.
- **Store columns.** `StoreBuilder::add_mft` gives the store its MFT sequence column on first use (0 for entries added without one, also later inserts; `set_mft_sequence` changes it). Crawled stores have no such column and pay nothing. The snapshot saves it as section 6 (older readers skip unknown sections). The record-to-entry map came with M1.6 as `source::ntfs::entries::VolumeMap` (see "Decisions made in M1.6"), and the record number column with M1.7 (3.5).
- **USN records** are parsed, not applied: `Reason::affects_index` tells changes the index must follow (create, delete, rename, data size, dates and attributes, hard links) from those it can ignore (security, object id, named streams). M1.6 applies them (section 4).
- **Not wired into the app.** An unelevated app cannot open a volume, so the app keeps the crawler until the service streams MFT records (M1.6). Plugging it in means building the store with `MftVolume::scan` instead of `crawl` (PROGRESS.md, M1.5).

### 3.3 Query execution

Pipeline: text → tokens → AST → plan → parallel evaluation → `ResultSet` (sorted ids) → row windows.

- **Parsing** follows the grammar in PARITY.md section 1, including precedence options, `?`-global modifiers, `*`-literal suffixes, entities and macros. Errors never block: Everything treats malformed syntax as literal text, and so does Glass Finder.
- **Planning** gives every node a cost class: flag test, numeric column compare, name substring, path match, regex, property gather, content read. AND children run cheapest first, so a slow node only sees survivors. Content and hash functions always run last and in a cancellable background phase with progress.
- **Name matching**. For an ASCII needle, a SIMD scan compares `byte | 0x20` against the needle's folded first and last bytes (packed-pair search), then confirms candidates exactly. This runs over the contiguous pool at memory bandwidth. Non-ASCII needles use Unicode simple case folding and a precomputed diacritics fold table on the candidate names only. The diacritics fold is Everything's (measured in M3.2c, D-024): the compatibility decomposition without marks plus a few expansions (`æ` → `ae`, `ß` → `ss`, `ø` → `o`), so a character may fold to up to four; `text::Folded` carries them without allocating. Wildcard patterns fold one character to one, as Everything does.
- **Path matching** without a `\` in the needle uses a per-query folder flag pass in parent order ("this folder or an ancestor matched"), so files only test their own name. Needles with `\` build folder paths once per query into a scratch buffer (folders are about 12% of entries).
- **Parallelism**. Entry ranges are split into chunks of about 64K and evaluated with rayon on all cores. Each chunk writes a bitset segment; the segments are merged without locks.
- **Incremental refinement**. If the new query only extends the last term of the previous one in a way that can only remove matches (for example `repor` → `report`, with no negation, OR or option change), it evaluates only the previous results. The planner marks each node as monotone or not, so negations and ORs fall back to a full scan.
- **Cancellation**. Every search gets an epoch number. A new keystroke bumps the epoch, and workers check it between chunks, so a stale query stops within about a millisecond.
- **Live results**. When the index changes, each changed entry is tested against the active queries and patched into their result sets. The UI receives a `results_changed` event with the new counts and refetches only the visible rows.

#### Decisions made in M1.3

Code: `gf_engine::query` (`lex`, `parse`, `options`, `text`, `plan`, `eval`, `result`, and `naive`, the reference evaluator for tests). Measured on the synthetic trees (PROGRESS.md, M1.3): at 2M entries every measured query except regex has a p95 under 10 ms on 12 threads.

- **API.** `Query::parse(text, &SearchOptions)` never fails; `query.search(&store, &cancel)` returns a `ResultSet` or `Cancelled`. A `ResultSet` is a bitset over entry ids (`iter`/`to_ids` give ascending ids) plus the store generation and length it was computed on; sorting is M1.4. `Searcher` keeps the last complete result and decides refinement.
- **Two trees.** The `Ast` keeps modifiers where they were written (term, group, `?` global), so M3.1 adds functions as another kind of prefix and term without reshaping it. `resolve` applies the options, globals and group inheritance and gives each term its final settings (`TextSpec`), filters (`file:`/`folder:`) and drives as their own nodes. The planner and the naive evaluator both start from that resolved tree.
- **Plan and evaluation.** Node kinds: flag test, name match, regex, and three path kinds (below). AND and OR children are ordered by a fixed cost class. Evaluation runs per 64K-entry chunk on rayon: every node gets a domain bitset, an AND evaluates each child only on the survivors of the previous ones, an OR only on entries not matched yet, a NOT inside its domain. Chunks write disjoint bitset segments.
- **Name scan.** A term's longest ASCII literal (all of it for a plain substring) is searched in the ordered part of the pool, then hits map to entries through a galloping cursor over the offset column, and the full matcher confirms each candidate on its folded name. Two case-insensitive searches were built and measured: packed pair (compare `byte | 0x20` at the literal's first and last positions, 32 positions at a time) and lower-casing each pool slice before `memchr::memmem`. Packed pair was 7–30% faster (p50) for substring queries at 2M entries over three runs and is the default; both stay selectable for measurements. Because no non-ASCII character folds to ASCII (PARITY D-023), an ASCII literal can be searched in raw bytes; only when diacritics are ignored can a non-ASCII name fold to an ASCII match (`é` → `e`), so those names are tested one by one (a second, much smaller phase). Renamed and inserted-after-rename ids (`names_out_of_order`) are tested one by one, and so is a domain sparser than 1/32 of the chunk.
- **Path terms.** A plain substring without `\` (Match Path, `path:`, drive terms) is a folder flag pass: an entry matches when its own name matches or its parent folder is flagged, flags propagated in parent order. A plain substring with 1 to 6 backslashes uses a per-folder state byte, also propagated in parent order: which `\`-separated suffix chains of the needle the folder's path ends with, and whether the whole needle has appeared; per-folder predicates are computed in parallel first, and files need only their parent's state and their own name. Names that contain `\` (possible through the API, never from NTFS) take a general step; one SIMD pass over the pool tells whether any exists. Everything else on paths (wildcards, anchors, whole words, more separators) builds each candidate's full path into a per-thread buffer, with a name prefilter for end-anchored wildcard patterns. When the parent order is broken (3.2) the passes visit folders in an explicit parents-first order instead of id order.
- **Refinement.** The store has a generation number, taken from a process-wide counter and bumped by every mutation; a result set records it. `Searcher` evaluates only the previous results when they are current (same generation and length) and every top-level AND term of the previous query has a term in the new one that can only match less: the same term, or a plain substring containing the old one with the same settings (`repor` → `report`, `a` → `a b`). Under OR and NOT only identical subtrees count. This is broader than "extend the last term" in the plan above and needs no per-node monotone mark.
- **Cancellation.** `SearchEpoch::begin` hands out a `CancelToken`; `cancel_all` (the next keystroke) bumps the epoch. Every parallel pass checks the token per chunk and every sequential folder pass per 64K entries; a cancelled search returns `Cancelled` and never a partial result.
- **Not built yet.** Live result patching (with M1.6), entities, functions, macros and filters (M3.1), `no-reorder:` (the planner always reorders), and the global regex toggle.

#### Decisions made in M3.1 (first part: values and indexed columns)

Code: `gf_engine::query::value` (`size`, `date`, `attr`, `ext`), the function table in `query::lex`, `Expr::Function` and the new `Node` kinds in `query::parse`.

- **Function terms.** A known function name before `:` (`size:`, `dm:`, `ext:` ...; dashes and case ignored, as for modifiers) makes a `FunctionTerm` with its raw value; unknown names stay text. The value starts with any comparison characters, so `size:<1mb` and `<size:>1mb>` parse (a `<` right after the colon is not a group), and then reads like term text with `<` literal. Modifiers before a function apply as for text terms: `file:` filters, `case:` and `diacritics:` reach `ext:`.
- **Values are read when the tree is resolved**, not per entry: a size or date value becomes a `ValueSet` (sorted inclusive ranges of known values plus "unknown matches"), `attrib:` an `AttrTest` (alternatives of bit masks), `ext:` an `ExtTest`. A value that cannot be read resolves to `Node::Nothing`, which the planner folds away (AND → nothing, OR → dropped). Comparison rules: PARITY D-040.
- **Dates in local time.** `DateContext` carries now (a FILETIME), the time zone (`jiff`'s system zone, which follows Windows' DST rules), the first day of the week and the `a/b/c` date order. Calendar arithmetic (start of week, add months, period ends) is plain civil arithmetic on "local nanoseconds"; only the period ends are converted to FILETIMEs, so a day across a DST change has 23 or 25 hours. `Query::parse` builds the system context only when the query has a date value; `Query::parse_at` and `naive::evaluate_at` take a fixed one (tests). Locale settings are not read yet (D-042).
- **Evaluation.** Number and attribute nodes compare the store's column directly (cost class 2, after flag tests and before name matching); a column that is not indexed reads as unknown. `ext:` tests each candidate's text after the last `.`; when every extension is an ASCII literal and the name's extension is ASCII it compares bytes (ASCII case ignored), otherwise it folds like name matching. At 2M synthetic entries: `size:>1mb` 0.9 ms, `dm:2020..2021-06` 1.5 ms, `ext:jpg;png;gif` 5.7 ms p50 (BENCHMARKS.md).
- **Refinement.** A number term narrows another of the same property when its value set is a subset (`size:>10mb` after `size:>1mb`).
- **A file list replaces the index for searching only (M3.7c, D-058).** `Core` holds an opened list next to the index; searches run on it while it is open, the live index keeps changing underneath without rerunning the search, and closing it searches the index again. The File List Editor (`filelist::Editor`) keeps rows, not a store, so the order and repeats of a list survive editing; formats other than EFU go through a store read back from those rows.
- **Not built in this part.** Date parts (`dmyear:` ...), durations, `metric:`, named-size thresholds from the INI, `size-on-disk:`, and every function on names and the tree (`len:`, `depth:`, `parent:`, `child-count:` ...), properties beyond the indexed columns, and the property catalog from the ES headers: the later parts of M3.1 (PROGRESS.md).

#### Decisions made in M3.1 (second part: names and the tree)

Code: `Node::Stem`, `Node::Relation` and the derived `NumberProperty` kinds in `query::parse`; `Prep::Relation`, `Prep::Derived`, `PNode::Bits`, `PNode::Derived`, `PNode::Stem` in `query::plan`; `related`, `counted` and `direct` in `query::eval`.

- **Text functions are text terms with a fixed target.** `name:` is a name term even with a `\` in the text, `full-path:` a path term; `stem:` matches the name before the last `.` (folders: the whole name). A stem match is a name match without the end anchor, so the plan scans the names first (`stem:report` 4.4 ms instead of 16.5 ms at 2M).
- **Tree functions are relations over an inner term.** `parent:`, `location:`, `parent-name:` → Parent; `ancestor:`, `ancestor-name:` → Ancestor; `child*:`, `descendant*:`, `sibling*:` → Child, Descendant, Sibling over a whole-name term (with `file:` or `folder:` for the `-file` and `-folder` forms). Values: PARITY D-043. The inner term can be any node, so later parts can widen it (`child:<a|b>`, `$stem:`) without new evaluation code.
- **A relation is a pass before the scan.** The plan builds the inner node, then a `Prep::Relation`; `eval::run` evaluates the inner node over the whole store (it may use earlier passes), turns the match bitset into a related-entries bitset, and the scan ANDs its domain with it (cost class 2). Parent: a parallel bit test of the parent. Ancestor: one pass over the folders parents-first marks the folders at or below a match. Child: each match sets its parent's bit. Descendant: each match walks up until it meets a set bit, so every folder is set once. Sibling: matching children per folder, capped at 2, then a parallel test that subtracts the entry's own match. With `within` (refinement) the inner term still runs over every entry, because related entries need not be among the previous results.
- **Derived numbers.** Name length, full-path length, depth and file ids are computed per tested entry (UTF-16 units from the WTF-8 bytes; depth and path length by walking up the parents; the file reference number from the MFT record and sequence columns), so `depth:4 report` tests depth only on the `report` matches (3.0 ms). Child and descendant counts need the whole tree: a `Prep::Derived` pass counts live children by parent and, for descendants, adds the folder counts children-first (`descendant-count:>1000` 8.7 ms at 2M). Files have unknown counts. `root:` is depth 0, `empty:` a child count of 0. Values are plain numbers, decimal or `0x` hex, with the comparison syntax of M3.1a.
- **Live changes.** Nothing is cached between searches: every search computes its passes from the current store, so moves, renames and deletions are reflected at once (test `query::tests::tree_functions_follow_edits`). Caching the counts per store generation is possible if they ever matter.
- **Refinement.** The new nodes are only narrowed by identical terms (the generic rule); a derived number term narrows another of the same property when its values are a subset, like a column.

#### Decisions made in M3.1 (third part: the rest of the value syntax)

Code: `query::value::parts` (`DatePart`, `LocalOffsets`, `wildcard_date`), `query::value::duration`, `parse_size_with`; `Node::DatePart` and `PNode::DatePart`; `gf_winapp::date_locale`.

- **Date parts are per-entry tests on the date column** (`dmyear:`, `dcdow:`, `datime:` ...). The value is read once per query into a `ValueSet` of part values (years, months, days, weekdays with Sunday = 0, hours, ticks since midnight, days since 1601); each entry's FILETIME is moved to local time and split. Values: PARITY D-044.
- **Local time without a zone lookup per entry.** The plan builds a `LocalOffsets` table per date-part node: the zone's offsets from 1900 to 2200 from `jiff`'s transitions, with a bucket index of about ten days, so an entry costs one array read, at most a step or two, and 64-bit day arithmetic. Outside the table, `jiff` is asked. A test checks the table against `jiff` every 37 hours from 1850 to 2230 under Central European rules. At 2M: `dmyear:2015..2018` 7.9 ms, `dmdow:saturday;sunday dmtime:9pm..11pm` 5.4 ms p50 (on battery, BENCHMARKS.md); 14 to 17 ms with a `jiff` lookup and 128-bit arithmetic per entry.
- **Cost class.** A date part costs more than a name scan (class 22 against 20), so `dmyear:2020 report` tests the year only on the `report` matches.
- **Wildcard dates** (`dm:*-12-25`) resolve to an AND of date parts, so they need no evaluator of their own; a `;` list ORs its items.
- **Locale.** `SearchOptions` carries `first_day_of_week` and `date_order`; `Query::parse` builds the system `DateContext` with them. The app reads them once from `GetLocaleInfoEx` (`LOCALE_IFIRSTDAYOFWEEK` and the order of `d`, `M`, `y` in `LOCALE_SSHORTDATE`) in `gf-winapp`, so the engine stays free of Win32 code.
- **`metric:`** is a modifier like `case:` (`Settings::metric`), read by size values only.
- **Durations** have a parser (`value::parse_duration`, a public `ValueSet` in 100 ns ticks) and tests, but no property yet: `length:` and the other media durations come with the property catalog (M3.1e).
- **Not built in this part.** Named-size thresholds from the INI (SIZE-006, with the Options in M3.6) and `size-on-disk:` (SIZE-007, FN-011: needs the allocation size, a property to gather in M3.1e/M3.7).

#### Decisions made in M3.1 (fourth part: modifiers, entities, macros, regex options)

Code: `query::text` (`Folding` with `ignore_punctuation` and `ignore_whitespace`, `Syntax`, `Words`, `Token::Digit`, `Token::Class`, `LITERAL_MARK`), `query::lex` (`scan_entity`, `Macro`, the new `ModifierKind`s), `query::parse` (`TextSpec::folding`, `words`, `syntax`, `pattern`; `macro_extensions`; the precedence pass), `plan::build(node, reorder)`.

- **One `TextSpec`, one compiled pattern.** The new text settings are fields of `TextSpec` (`prefix`, `suffix`, `ignore_punctuation`, `ignore_whitespace`, `extended_wildcards`, `star_all`, the regex flags, `no_highlight`), and `TextSpec::pattern()` compiles them, so the planner, `stem:`, the highlighter and the refinement test read a term the same way. The naive evaluator does not use `Pattern`: it builds its own regex from the text (`pattern_regex`, `class_regex`).
- **Ignored characters are a fold.** `ignore-punctuation:` and `ignore-whitespace:` make `fold_char` drop characters, in the name (or path) and in the term alike, so every matcher and the highlighter work unchanged on folded text. Folded text can then be shorter than the raw name even when it is ASCII: the name scan looks for the rarest byte of the literal instead of the whole literal (every raw name that matches contains it; `nopunc:report` finds `re-port`), tests those names on their folded text, and `fold_bytes_into` has a byte loop for ASCII names. `\` is never punctuation, so paths keep their separators.
- **Word edges per side.** `Words { start, end }` replaces the whole-word flag: whole words is both, `prefix:` the start, `suffix:` the end.
- **Extended wildcards** (`#`, `[...]`) need an explicit `wildcards:`, so a `#` or `[` in an ordinary term stays literal. A class matches one character but `\`. `\` outside a class is the path separator, not an escape (D-045).
- **Entities become literal characters in the lexer.** `&vert:` and the others are replaced while the term text is read, so they never act as operators. `&ast:`, `&quest:` and a `#`, `[` or `]` from `&#n:` are written after a `LITERAL_MARK` (NUL, which no typed text or name contains), and every pattern compiler takes the next character literally; regex terms drop the marks.
- **Macros are functions.** `audio:` and the other five resolve to `ext:` with the built-in lists of 1.5.0.1424b (FLT-003), ANDed with their value. ASCII extension lists are looked up by binary search (`AsciiExtensions`): `audio:` has 41 extensions.
- **Precedence and reordering are query-wide.** `?and-precedence:`/`?or-precedence:` can stand anywhere, so `parse` reads the globals and parses again when they ask for the other precedence. `?no-reorder:` reaches the planner through `plan::build(node, reorder)`, which then keeps each AND and OR in written order; results never depend on it.
- **Accepted modifiers.** `ascii:`, `utf8:`, `global:` and `no-fast-regex:` (and their `no-` forms) are `ModifierKind::Accepted`: a query written for Everything parses the same, with no effect.
- **Not built in this part.** `$stem:` substitution and `no-substitute:` (FN-040, MOD-034), `$0:` captures (RX-008), the global regex toggle (OPT-009, RX-002), user filters and macros with `and-filter:`/`or-filter:` (FLT-004 to FLT-008, MOD-037, MOD-038; with the Options in M3.6), content modifiers, `::` (SYN-017) and the 1.5 `len:` modifier form (MOD-020).

#### Decisions made in M3.1 (fifth part: the property catalog)

Code: `gf_engine::props` (`catalog.rs` generated, `generate`, `Column`, `Template`), `examples/gen_props.rs`; `query::lex::lookup_function`, `Function::Property`, `Node::SiblingTemplate`, `Prep::SiblingTemplate`.

- **The catalog is generated and committed.** `gen_props` reads `Everything3.h` and `property_name_to_id_macro.h` of ES 1.1.1.40 (MIT, credited in the file header) from a folder given on the command line and writes `props/catalog.rs`: 418 properties (id, header constant, display name, value type, kind) and the 572 names as sorted search keys (lower case, no `-`), which are all distinct. The headers are local reference data, so the generated file is committed; a test regenerates it when the headers are present and fails if the committed file differs.
- **Kinds from the value type and the name** (D-046). 64-bit values are dates when the constant starts with `DATE_`, durations for `LENGTH` and `TOTAL_EDITING_TIME`, sizes when the name has `SIZE`; other integers are numbers, the fixed-point types decimals, blobs and 128-bit values bytes (hashes), strings text. The kind decides how a value is read (`size-on-disk:>1mb`, `length:>3m`, `date-taken:2024`).
- **Every name is a function.** `lookup_function` tries the function table, then the catalog. A catalog name of a property the engine computes maps to the engine's own function (`stem:`, `long-name:` = `name:`, `parent-path:` = `location:`, `folder-depth:` = `depth:`); three new derived numbers come with it: the name and full-path length in UTF-8 bytes and the sibling counts (`sibling-count:`, `sibling-file-count:`, `sibling-folder-count:`; roots have none). Modifiers are read first, so `path:` stays the modifier; one-character names (`c:` is the column C, `0:` a regex capture) stay drive letters and text.
- **Properties without values.** The other properties are not gathered yet (M3.7), so their value is unknown for every entry. Their terms resolve when the query is parsed: `width:unknown` is every entry, any other readable value nothing, as is a value the kind cannot read or a text property. Gathering will replace this with real values without changing the syntax.
- **A column per property.** `props::Column` reads one property for any entry (computed text, a number column, a derived number; counts take one pass over the store when the column is made) and sorts ids by it: unknown values last, text ignoring case, equal values by name. It is the engine side of COL-003; the app's columns come with the results view (M3.4).
- **`$property:` substitution in `sibling:`** (FN-040). A value with `$stem:` (or another catalog name followed by `:`) becomes a `Template`; properties without a value for the entry (not gathered, counts that need a pass) expand to nothing; its literal parts decide the settings, the expansions are literal (`LITERAL_MARK` before wildcard characters, as with entities). A per-query pass puts every live entry of the wanted kinds into a table sorted by a fast hash of (parent, folded name); the term is then a per-entry test in the parallel phase, so only the entries the other terms leave are expanded, each looking up its expansion in the table (`ext:jpg sibling:$stem:.raw`: one pass in O(n log n), then the JPEGs). Only names that start and end with the template's literal ends go into the table. With wildcards in the template (`sibling:$stem:.*`) the pass sorts the entries by (parent, folded name) instead; each entry looks up the siblings that start with its expansion's text before the first wildcard and compiles the expansion only when there is one (a list of children per folder was quadratic in large folders). The planner runs the term last in an AND. With `regex:` the `$` is an anchor and nothing is substituted.
- **Not built in this part.** Gathering property values (M3.7), `$0:` captures (RX-008) and substitution in other functions (`exists:`, FN-049), `no-substitute:` (MOD-034), the 1.5 `len:` modifier form, and the app's property columns (M3.4).

#### Decisions made in M3.3 (search features)

Code: `gf_engine::lists` (`Table`, `Filters`, `Bookmarks`, `UserMacros`, `SearchHistory`, `RunHistory`, `macro_table`), `query::macros`, `query::advanced`, `Query::filtered`, `SearchOptions::regex`, `results::{markup, MAX_HIGHLIGHT}`, `Highlighter::filename_only`; in the app `settings.rs`, `userdata.rs`, `userapi.rs` and the `Core` methods for the run history; in the UI `MenuBar`, `Dialogs`, `keys.ts`, `nav.ts`.

- **Macros are text, expanded before parsing.** `Macros::expand` replaces `name:` and `name:value` with a `<group>` of the macro's search (`$param:` replaced, or the value ANDed), so a macro behaves exactly as if its text had been typed and every later stage (precedence, refinement, highlighting) needs nothing new. The table is rebuilt when a list changes; a search without any macro name returns the text borrowed. Built-in macros stay functions (M3.1d); a user macro of the same name wins, `::` keeps the built-in (D-051).
- **A filter is a second query.** The filter's text is parsed with its own match settings and ANDed with the user's query by `Query::filtered`, which plans the combined node and keeps the user's node for highlighting, so filter terms are never highlighted. Refinement works across keystrokes because the filter part is the same on both sides of `narrows`. An empty search with a filter is the filter alone.
- **The global regex toggle is a parse option.** `SearchOptions::regex` makes `parse` read the text as `regex*:<text>`: one regex, the rest of the syntax off. It is part of the options hash, so a toggle never refines.
- **Lists in Everything's CSV format** (D-050), read by column name so 1.4 and 1.5 files and files with columns Glass Finder does not use load; bookmarks keep those columns and write them back.
- **Run history by path, looked up per store generation.** The run history is keyed by the lower-cased full path. `RunHistory::entries` finds the store's entries for the recorded paths in one pass over the names (only names of the recorded lengths are expanded) and the app caches the map per store generation and history change, so rows carry `runCount` and `dateRun` and `top_run_row` (Enter in the search box, HIST-008) is one scan of the view's rows with a set lookup.
- **Settings in an INI with Everything's keys.** `settings.rs` reads `[Glass Finder]` `key=value` lines; unset keys read as defaults and only keys that were set are written. M3.3 uses the history and highlighting keys; the Options dialog (M3.6) adds the rest to the same file.
- **The UI holds copies.** The lists and settings are fetched once and after each save; dialogs edit a copy and save the whole list, so the CSV files are written once per OK. Shortcuts of filters and bookmarks are stored as text and matched against key events by physical key (`Ctrl+Shift+1` works on any keyboard layout).
- **Not built in this part.** Filter bar and sidebars (FLT-008, BM-004; with the layout in M3.4), `bookmark_remember_*` (M3.6), `and-filter:`/`or-filter:` (MOD-037, MOD-038; not found in the 1.5 binary), the run count and date run as columns and functions (M3.4), sessions (HIST-010), `-bookmark` (M3.8).

#### Decisions made in M3.4 (results view)

Code: `gf_engine::results::{SortSpec, SortKey, ExtraValues, NoExtra}` (`results/spec.rs`), `SortedResults::with_spec`, `props::TextSource::Type`; in the app `columns.rs` and the `Core` methods `rows_with`, `selection_summary`, `find_row`; in the UI `columns.ts`, `selection.ts`, `keymap.ts`, `ResultsList`, `MenuBar`, `Dialogs`.

- **Saved orders stay the fast path.** A sort by one column that has a saved order (name, path, size, date modified, as in 3.6) still reads it; nothing about the snapshot format or the delta changed. Everything else is a `SortSpec` of up to three keys and `mix`, sorted over the result ids. Each key is turned into one vector per result first (ranks from a saved order, numbers, or collation keys with the raw bytes), so the comparator reads arrays and never the store. A small result set (under 1/32 of the store) is ranked by sorting it with the saved order; otherwise one pass over the whole order fills a rank table. This keeps a typed search with an unusual sort at a few milliseconds and a sort of all 2M entries under a second.
- **Unknown last, ties by name.** Unknown values (no size, a property not gathered) sort last in both directions, like Everything's empty cells; ties go by the name order, then the entry id, so a sort is always total and stable across runs (D-052).
- **Values kept outside the store are an `ExtraValues`.** The run count and date run live in the app's run history, not the store; `RunValues` gives them to the sort and to the cells by entry id. Property gatherers (P5) will plug in the same way.
- **Rows carry only the columns asked for.** `get_rows` takes the value columns of the layout; name, path, size, date modified, run count and date run keep their own fields. The row cache is reset when the value columns change.
- **A selection is ranges, sizes are summed in the core.** The UI holds sorted row ranges with an anchor and a focus, so Ctrl+A over 2M rows is one range; the status bar asks the core for the count and size of those ranges (`selection_summary`), which reads the store and never ships rows.
- **Shortcuts are commands with ids.** The window's keys go through one table (`keymap.ts`) of commands, scopes and default keys; changes are stored by command id (D-053). Menus read their key text from the same table, so a changed key shows everywhere.
- **Not built in this part.** Sort progress for slow properties (SORT-007, with P5), shell type names (D-052), the status bar's item details and format tokens (SB-002, SB-003; M3.6), the other views, sidebars and tabs (P4), and with them the filter bar and the filter and bookmark sidebars that M3.3 left for this part (FLT-008, BM-004, VIEW-008). The run count and date run are columns and sort keys; as search functions they wait for the property work (HIST-006).

#### Decisions made in M3.5 (file actions)

Code: `gf_engine::efu::{export, ExportFormat, ExportColumn, write_efu_entries}`; `gf_winapp::dropfiles` and `gf_winapp::shell` (feature `shell`); in the app `fileops.rs` (name checks, rename rules, plans, renames with swaps, the undo history), `actions.rs` (actions over a `Shell`), `Core::{paths, export, undo}` and the commands in `app.rs`; in the UI the file actions of `store.ts`, `RenameBox` in `ResultsList`, `AdvancedRename` and `UndoHistory` in `Dialogs`.

- **The shell does the work.** Copy, move and delete use `SHFileOperationW`, so conflicts, progress, confirmations and the Recycle Bin behave exactly as in Explorer, and Explorer's own undo sees them. The index follows the changes through the journal or the watcher like any other change; no action edits the index itself.
- **Actions over a `Shell` trait.** `actions.rs` decides what is recorded and what undo does without calling Windows; `app.rs` plugs in the real shell, the tests a fake one on a temporary folder. That keeps the undo rules (D-054) tested on every platform.
- **Undo is conservative.** An action records only items whose target did not exist before; a rename batch is undone by renaming back, a move by moving back as pairs (`FOF_MULTIDESTFILES`), a copy by moving the copies to the Recycle Bin. A delete is listed but not undone.
- **Renames are planned, then run.** Every new name is checked (Windows characters and reserved names, two items to one name, a name taken by an item that stays) before anything is renamed; swaps and chains go through temporary names. Renames in place use `std::fs::rename`, not the shell, so they are atomic per item and need no window.
- **Windows that need the UI thread run there.** The context menu, drag out, the folder picker and Save As run on the main thread through `run_on_main_thread` (OLE is initialised there and the menu needs the window's messages); the file operations and the clipboard run on blocking threads with COM. The context menu forwards `WM_INITMENUPOPUP`, `WM_DRAWITEM`, `WM_MEASUREITEM` and `WM_MENUCHAR` to `IContextMenu3` through a window subclass while it is open, so Send To and Open With fill in.
- **COM bindings only for the app.** `gf-winapp` uses `windows-sys` for the console programs and the `windows` crate (already in the tree through Tauri, no new crates) behind its `shell` feature, which only the app enables.
- **Export writes raw values** in the engine (`efu::export`), with the columns and their kinds from the app, so the same code serves the window, the command line (M3.8) and IPC (M3.9).
- **Not built in this part.** Everything's per-item context menu settings and `custom_open_commands` (M3.6), the command-line rename and copy forms (M3.8), restoring from the Recycle Bin, reading properties on demand (P5).

#### Decisions made in M3.6 (Options)

Code: `options.rs` in the app (`OPTIONS`, `PAGES`, `check`, `describe`, `exported`, `import`, `restore_page`, `syntax`, `typed_text`), the commands `get_options`, `set_options`, `export_settings`, `import_settings` and `set_zoom`, `gf_winapp::shell::open_file`; in the UI `components/Options.tsx` and `appearance.ts`.

- **One list describes the dialog.** Each setting has its key, page, label, kind (on or off, number with a range, text, choice, hotkey), and, when Glass Finder does not act on it yet, the milestone that will; the UI draws the pages from it, so a setting is added in one place. A test keeps the list and the defaults in `settings.rs` in step.
- **Checked twice, saved once.** The dialog checks values as they are typed and the server checks them again; one invalid value saves nothing. OK saves and closes, Apply saves; Restore Defaults fills the page's defaults for OK to save.
- **Most settings apply at once.** The window reads the settings it already loads, so search as you type, the delay, the view, the theme and the scale change at once; the syntax settings reach the engine through `options::syntax` on every search. The tray, background and hotkeys are read when the app starts (they are set up once), and the dialog says so.
- **The look is CSS variables.** The theme sets `.dark` on the root (Tailwind's dark variant is class-based now), the accent colour and the row font size are variables, and the row height follows the font; the scale is the WebView's zoom, and the context menu's position is scaled with it.
- **Import takes known keys only.** Import applies keys that have a default and a valid value, names the rest, and leaves the lists and the history alone (they have files of their own, as Everything's wizard leaves them out).

#### Decisions made in M3.7 (indexing options)

Code: `gf_engine::index::exclude` (`Exclusions`, `apply`, `graft`, `delete_roots`, `limit_depth`, `wildcard`, `split_list`); `gf_winapp::drives`; `gf_winapp::watch` (M3.7b); in the app `sources.rs` (sources, schedules, rereads, M3.7b); in the app `filelist.rs` (opened lists and the File List Editor, M3.7c); in the app `journal.rs` (the index journal, M3.7d); in the app `indexing.rs` (the plan from the settings), `Core::{set_extras, extras}` with `IndexExtras` and `FolderRoot`, and the commands `index_drives`, `drive_choice`, `pick_folder`, `pick_file_list`.

- **One plan per indexing run.** The app turns the settings and the drives into the volumes to index and the extras (folder indexes, file lists, exclusions, columns) before each run; a changed index setting starts a run. The core does not read the settings itself, so it stays testable with fake sources.
- **Served volumes first, the rest grafted.** The volumes the service serves are read from the MFT and followed through their journals; the volumes it does not serve (FAT, ReFS, network, NTFS without the service), the folder indexes and the file lists are crawled into a store of their own, which is grafted into the served store as more roots before the sort data is built. Without the service everything is one crawl. After a journal replay the saved extra roots are dropped and read again, so a folder that changed while Glass Finder was closed is current.
- **Exclusions are deletions.** They run on a built store (delete, then compact, then remap the record maps) rather than inside each builder, so every source gets the same rules; a journal change for an excluded item becomes a removal, so it never enters the live index. Leaving out hidden or system items needs the attributes, so the build then keeps the attributes column.
- **Each extra source owns its roots (M3.7b, D-057).** The live index keeps, per folder index, file list and crawled drive, the ids of its roots (remapped on compaction). A watcher, a schedule or Rescan Now marks a source; one rescan thread reads it outside the lock, then deletes its old roots and grafts the new ones under the lock, and the publisher sends the delta as for journal changes. A crawled index with such sources becomes a live index with no volumes followed. On replay every root that is not a served volume's is dropped by id (a file list may hold a root named like a volume) and the sources are read again.
- **Recent changes and the journal come from applied changes (M3.7d, D-059).** The follower compares the apply counts before and after each change to name it (create, delete, rename, move, modify); the journal (`journal.rs`) keeps those with paths up to its size, and the live index keeps a date recently changed per entry, remapped on compaction and published with the store for the views and sorts (`RunValues` carries it next to the run history). Pausing keeps applying and only stops the publisher.
- **Not built in this part.** Saving recent changes and the journal, searching `rc:` (FN-005), property indexing (P5, PARITY 2.7).


### 3.4 Memory budget and the WebView2 caveat

The 150 MB idle target fits the engine process with 2 million entries and default columns (about 130 MB index plus about 15 MB of code and caches). WebView2 runs in separate processes that use roughly 80 to 120 MB while a window exists. That cannot fit inside the same 150 MB, so it is measured and reported separately. Two settings bound it:

- **Keep window ready** (default on): the window is hidden, not destroyed, so the hotkey shows it in under 50 ms.
- **Release UI memory when hidden**: destroys the WebView after N minutes hidden; the next show takes about 300 to 500 ms.

### 3.5 Persistence

One snapshot file per instance: `%LOCALAPPDATA%\GlassFinder\<instance>\Index.gfdb`, plus `Index.backup.gfdb`.

- Header: magic, format version, writer version, flags, entry count, a table of sections (id, offset, length, xxh3-64 checksum), and one record per volume (serial number, volume GUID path, file system, USN journal id, checkpoint USN, MFT record count, last scan time).
- Sections: one per column, the name pool, the rank columns. (M1.7 saves the MFT record numbers as a column instead of the per-volume maps; see below.) Each can be zstd-compressed (`db_compress`), which trades CPU for disk.
- Writing: to `Index.gfdb.tmp`, flush, then atomic rename over the old file, keeping the previous one as the backup. Saved on exit, daily, and after large changes.
- Loading: sequential reads straight into the column vectors (about 130 MB takes under 100 ms on NVMe), checksum verify, then per volume: query the USN journal; if the journal id matches and the checkpoint is still inside the journal, replay from the checkpoint; otherwise rescan only that volume. Crawled sources are rescanned after an unclean shutdown; NTFS needs no journal of our own, because the USN journal is the journal.

#### Decisions made in M1.7 (first part)

Code: `gf_engine::index::snapshot`; the app uses it in `src-tauri/src/core.rs`. Measured on C: with 1.3 million entries (PROGRESS.md, M1.7): 90 MB file, loaded in 80 ms, saved in 110–170 ms.

- **Format version 1** as above, without compression (the `flags` bit is reserved) and without MFT maps and rank columns, which do not exist yet. The sections are the store's columns and the interim sort data (`results::SortIndex`: name order, name ranks, path order), so a loaded index sorts without the 0.4 s rebuild. Unknown section ids are skipped, so later columns need no new version. (M1.4 moved the sort data to sections 30 to 34, see 3.6.)
- **Derived data is recomputed**, not saved: live count, roots, parent-order breaks; the children index stays unbuilt (lazy). The load checks every checksum and every column against the others (lengths, name slots inside the pool, parent ids, sort ids and ranks in range), so a damaged file is an error, never a store that panics later.
- **Reading** goes section by section into the column vectors through one reused buffer (the name pool straight into its own vector), in safe code: no memory mapping or byte casts. Peak extra memory is the largest column (about 10 MB at 1.3M entries).
- **Crawled roots, or the service.** Without the service the app shows the saved index at once and then crawls every root again in the background, replacing the index when the crawl ends and saving the result (stale-while-revalidate). With the service (M1.6) it reads the MFTs instead and saves each volume's USN journal id and checkpoint in the volume records; at the next start it replays the journals from there (below).
- **When it is saved:** after every finished crawl (start, Rebuild index) and every read through the service; a followed index also every 5 minutes when it changed and on exit (M1.7, below). Saves are serialised; the previous file becomes `Index.backup.gfdb`, which the load falls back to.
- **Where:** `%LOCALAPPDATA%\GlassFinder\Default\Index.gfdb` (instance `Default`); the setup and `install.ps1 -Uninstall` delete that folder.

#### Decisions made in M1.7 (replay)

Code: `Store::mft_record`, `source::ntfs::entries::VolumeMap::from_store`, and `replay`, `go_live` and `save_current` in `src-tauri/src/core.rs`. Measured on C: with 1.54 million entries (PROGRESS.md, M1.7 replay): searchable and followed 0.43–0.51 s after start, against 2.6 s with an MFT read.

- **A record number column, not saved maps.** The plan above saved the per-volume maps as sections. Instead the store keeps each entry's MFT record number as one more plain column (`u32`, 0 for none: record 0 is `$MFT`, never an entry), and the maps are rebuilt from it after a load. Why: the store then describes itself, so any copy of it (the published clone, a compacted store) can be saved without saving maps that must match its ids; and rebuilding is one pass over the store (the volume of an entry is the root above it, matched to the volume records by root name; hard-link secondaries by their flag). Cost: 4 bytes per entry in every copy of the store, about 6 MB for C:, which keeps the measured 58 bytes per entry (M1.5) at about 62, inside the 66-byte budget of 3.2. 32 bits suffice: NTFS on Windows holds at most 2^32 - 1 files; a larger number would be kept as 0 (not found by number). Packing record and sequence into one `u64` would cost 8 bytes instead of 6.
- **When it replays.** Only at the first start with a loaded snapshot (Rebuild index always reads again), and only when every check holds: the volume source serves the same drives in the same order as the volume records, each record has a journal id, the source reports the same journal id now, and the journal still holds the checkpoint (first USN to next USN), and the store has the record column. Otherwise the app reads all volumes again, as before; the reason goes to stderr. A `JournalGone` while following (the journal wrapped between the check and the read) also reads all volumes again. The plan said "rescan only that volume": one store holds every volume, and a partial rescan would need a merge of stores, so the whole set is read again (about 2 s per million entries); later work if volumes other than C: make that slow.
- **Replaying is following.** No separate replay step: the followers of M1.6 start at the checkpoints instead of the scan's end, and the backlog arrives as the first batches. Replaying changes the index already includes is harmless: the service sends each changed record's current state, an upsert of an unchanged state changes nothing, and a removal under another sequence number is ignored (section 4). So a checkpoint may lag behind the content, never run ahead of it.
- **Checkpoints and saves.** Each follower stores the USN after every batch it applied next to the writable store, under the same lock. The publisher copies the checkpoints together with the store, so a published index carries the checkpoints its content includes, and only published indexes are saved: every 5 minutes when it changed (skipped while typing, like publishing) and when the app exits (`RunEvent::Exit`, about 0.1–0.2 s). An index that did not change since its last save is not written again. Changes held back from publishing at exit are not lost: the saved checkpoint is older and the next start replays them.
- **Status.** `IndexStatus::replay` marks such a start; `elapsed_ms` is then the time from the start of indexing until the volumes are followed (snapshot load included).

### 3.6 Sorting

- Each fast-sort column keeps a **rank** per entry (the entry's position in that order). Sorting a result set is a radix sort of its ids by rank: linear time, about 10 ms for 2 million results and far less for typical result sizes. Switching the sort column therefore never re-compares strings.
- Name order is decided once and recorded as D-018 in PARITY.md after comparing with the reference copy (ordinal case-insensitive vs numeric-aware).
- Changes go to a small **delta** (new or renamed entries with a sort key, tombstones for deletions). A result sort merges base ranks with the sorted delta. When the delta passes about 1% of entries, a background task rebuilds the ranks and swaps them in.
- Non-indexed properties sort by gathering the values for the result set first (with progress), as in Everything.

#### Decisions made in M1.4

Code: `gf_engine::results` (`sort.rs`, `highlight.rs`, `mod.rs`) and `gf_engine::index::store::ChangeLog` (`changes.rs`); the app uses them in `src-tauri/src/core.rs`. There is no separate `sort` module: the sort data is `results::SortIndex`. Measured with 2M synthetic entries (BENCHMARKS.md): every sort switch of every entry about 1 ms, the empty search with the largest delta 5 to 12 ms, a delta update 2 ms, a merge 40 ms, a build 0.5 s.

- **An order per column instead of rank columns and a radix sort.** For name, path, size and date modified the sort data holds the live ids in that order (4 bytes per entry each), plus each entry's name rank (4 bytes). A large result set (at least 1/32 of the entries) filters the precomputed order through its bitset: linear and parallel, about 1 ms for 2M entries in any column. A small one sorts its ids by an integer key, the name rank or (value, name rank): under 1 ms for 17 000 results. A radix sort by rank would only pay off for large sets, which the filter already covers; a rank column for path (4 more bytes) would only serve small path sorts, which filter instead. 20 bytes per entry, 12 before M1.4: the store and sort data take 64.9 bytes per entry, inside the 66 of 3.2 (stores from NTFS add 6).
- **Total orders as the secondary keys.** Name: folders first, then `results::collate` (Everything's collation, measured in M3.2c, D-018: hyphens and marks ignored, numbers by value, symbols before digits before letters, scripts in Everything's order), the folder path (Everything's default "Name, then Path", SORT-002), the bytes, then the id. `collate` compares ASCII names byte by byte with a table and expands non-ASCII characters into folded units only when it meets them. `results::collation_key` turns a name into a byte string whose byte order is exactly `collate`'s order (a proptest checks this on random names of several scripts, digits, hyphens, marks and emoji): each unit that is not ignored becomes a self-delimiting code (an ASCII symbol or `a` to `z` one byte, other units a class or script byte plus the code point), and a digit run becomes a header with the count of its significant digits followed by those digits, so runs compare by value and leading zeros drop out. Path: the folder path folder by folder (each folder name in name order, a folder before what is below it), then the name. Size and date modified: the value (unknown is the largest value, so last), then the name order. Every order is total, so a sort is deterministic and a delta merged into it gives exactly a fresh build's order (tested on random stores). The name order reproduces Everything's order of all 20 089 oracle entries (D-018, D-038); the ties of the other columns are not compared yet. Secondary and tertiary sorts chosen by the user (SORT-004, a 1.5 feature) wait for the column options.
- **Building.** The names are sorted once: each live entry's collation key is written to temporary buffers (about a byte per character), and the entries are sorted by (the key's first 8 bytes as an integer, the whole key, the bytes). A walk over that order gives each entry two ranks: the collated rank (names equal in the collation share it) and the exact rank (the collation, then the bytes). Every further sort compares integers only: the folders by (parent, exact rank) for a depth-first walk that numbers them in path order, all entries by (folders first, collated rank, folder path number, exact rank, id) for the name order, by (folder path number, exact rank, id) for the path order, and two sorts of contiguous (value, name rank) keys. The keys and ranks are freed before the build returns, so the stored sort data is unchanged (20 bytes per entry). 0.3 s at 1M, 0.5 s at 2M before M3.2c; 1.2 s at 2M in M3.2c, when every comparison folded both names; 0.4 s at 2M with collation keys (BENCHMARKS.md).
- **Rebasing.** The name and path orders are merged in parallel; the size and date orders then break ties by the new name ranks (integers) instead of comparing names. 24 / 38 ms at 2M for 1 000 / 11 908 changed entries (28 to 31 / 48 to 49 ms before, measured alternately).
- **A delta instead of rebuilding on every change.** The store keeps a change log (`Store::track_changes`): one bit per entry for "placed" (inserted, deleted, renamed, moved: its place in every order may have changed) and one for "value" (its size or date changed, folder sizes above a changed file included). The store's own mutations set the bits, so no caller can miss one. `SortIndex::updated` keeps the last build's orders (the base, shared behind an `Arc`) and sorts only the marked live entries per column by comparing their current values (placed entries for name and path, placed or value entries for size and date). A sort filters the base order without the marked entries and inserts the delta's entries with a galloping search, using the same comparison as the build. Why: a file write changes a size and the folder sizes above it, the most frequent USN change; before M1.4 the app rebuilt the sort data (0.4 to 0.5 s) on every publish with an insert, delete, rename or move.
- **When the delta ends.** Past `delta_limit` marks (4096 plus 1/256 of the entries, 11 900 at 2M) the publisher merges the delta into new sort data in linear time (`rebased`, 40 ms at 2M) and restarts the log from the copy it publishes. Renaming or moving a folder that existed at the base, and a compaction, set `restructured`: everything below such a folder moves in path order (possibly millions of entries), so the sort data is built again. The decision is taken under the live store's lock, the work outside it; a log only describes the base whose store generation it started from, otherwise the sort data is built.
- **Snapshot.** The sort sections moved to ids 30 to 34 (name, rank, path, size and date order), because the name order changed (ties by path). A file from before M1.4 loads without sort data, and the app builds it once. Sort data with a delta is merged before it is saved.
- **Highlighting** (HL-001, D-039). A `Highlighter` is made per query from its resolved terms and applied only to the rows a window fetches (at most 1000 per `get_rows`), so it costs nothing per result. Ranges are UTF-16 code units, which the UI uses to slice its strings directly; empty lists are left out of the JSON. The list shows matched text in bold, like Everything.

### 3.7 Concurrency

- One writer thread applies source and watcher changes in batches (every 50 ms or when idle). Queries take a read lock for the few milliseconds they run, so the writer simply waits between batches.
- Long work (content search, property gathering, sorting by unindexed properties, duplicates) runs on a background pool with low thread priority and its own cancellation.
- The UI thread never blocks on the engine: Tauri commands run on the async runtime, and heavy calls move to the rayon pool.

## 4. Privileged service (`crates/service`)

- `GlassFinderService.exe` runs as LocalSystem, start type automatic, installed by the installer or by `GlassFinder.exe -install-service` (admin). One service can be shared by several instances through `service_pipe_name`, like Everything.
- **What it does**: enumerate volumes; read the MFT sequentially (raw `$MFT` data runs over a volume handle) and send compact record batches (file reference, parent, name, size, dates, attributes, security id); follow each volume's USN journal with blocking `FSCTL_READ_USN_JOURNAL` and send change batches; re-read single MFT records for changed files (`FSCTL_GET_NTFS_FILE_RECORD`) so sizes and dates stay current. ReFS uses `FSCTL_ENUM_USN_DATA` with 128-bit file ids plus per-file metadata queries.
- **What it never does**: read file contents, write anything to a volume, run commands, or accept paths to open.
- **Pipe**: `\\.\pipe\GlassFinder Service`, created with `FILE_FLAG_FIRST_PIPE_INSTANCE` and a DACL allowing SYSTEM, Administrators and interactive users.
- **Mutual authentication**:
  - The service checks the client: `GetNamedPipeClientProcessId`, then the image path, then its Authenticode signer must match the service's own signer. Unsigned development builds instead use a SHA-256 allowlist stored in an admin-only registry key that the installer writes.
  - The client checks the service: `GetNamedPipeServerProcessId`, the image must be the installed service binary running as LocalSystem. This defeats pipe squatting.
  - This replaces the brief's "signed IPC messages". Per-message signatures would need a shared key that any process of the same user could read; checking both process identities protects the same thing without a secret. Recorded as deviation X-4.
- **ACL-aware results** (brief: honour ACLs): NTFS stores a security id per file. The service impersonates the client (`ImpersonateNamedPipeClient`), runs `AccessCheck` once per distinct security descriptor (there are usually only a few thousand) for list-directory rights, and drops entries below folders the user cannot list. A setting, "Show all files (like Everything)", turns filtering off. The service reads `$Secure` for the descriptors.
- **Wire format**: frames of `u32 length, u8 kind, payload`. Control messages are encoded by hand (M1.6 decided against `postcard`, see below). Record batches use a fixed columnar layout (arrays plus a name block) so 2 million records cross the pipe without per-record serialisation.


#### Decisions made in M1.6

- **Wire format without serde.** The plan named `postcard` for control messages. There are a dozen small messages, so they are written by hand in `gf-protocol` (little-endian fields, `u32`-length strings) and the crate has no dependencies. Record batches put each field in its own array (record, sequence, flags, size, three dates, attributes, name counts, then parent references, name lengths and the WTF-8 names back to back). Every decoder checks every length against the bytes it has and never allocates more than the input can fill.
- **What crosses the pipe is the record state**, not raw MFT records or USN records: a file or folder as the MFT describes it now (record, sequence, folder, size, dates, attributes, all listed names with their parent references). A scan sends one per record; following sends `Upsert(state)` or `Remove(file reference)`. The service reads every record the journal names again (each once per read, in journal order, so a new folder comes before the files created in it) and sends its current state; the app does not interpret USN reasons. A removal names the sequence number, and the app ignores one whose sequence differs from the index's, so a reused record is never deleted by a stale message.
- **Single records come from `FSCTL_GET_NTFS_FILE_RECORD`**, not from reading the volume: NTFS writes MFT changes through its own cache, so a read of `\\.\C:` can see an old record for seconds. That control code returns the copy in memory, with the update sequence fixups possibly applied already; the parser takes a stride end without the update sequence number as fixed up in that case (`ParseOptions::fixups_may_be_applied`). For a record not in use it returns the nearest lower one, which the service detects by its number.
- **Polling, not blocking reads.** The service reads the journal without waiting (`BytesToWaitFor` 0) every 0.5 s while it is quiet and continuously while there is a backlog. A blocking read cannot be interrupted when the client goes away; this way a follower notices a closed pipe at the latest with the empty batch it sends after 10 quiet seconds.
- **One connection per follow.** A session ends with the follow it starts; the app opens one connection per volume (one thread each). Scans use their own connection too.
- **Client check: a hash allowlist.** The service hashes the client's executable (SHA-256 through `BCryptHash`, path from `QueryFullProcessImageNameW`) and looks it up in `HKLM\SOFTWARE\Glass Finder\Service\AllowedClients`, which only administrators can write. Authenticode checks come with signed builds. Known gap: the check hashes the file at the process's image path when the client connects; a process started from a file that was then renamed away and replaced by a genuine `GlassFinder.exe` would pass. That needs a user who can already write to that folder and only reveals file names, which the ACL filter (not built yet) is meant to limit anyway.
- **Server check: the SCM's process id.** The client asks the service control manager (any user may) for the running service's process id and compares it with `GetNamedPipeServerProcessId` before sending anything. Only administrators can install or change services, so a squatting process cannot pass. `-console` serves for debugging and only clients that skip the check (`service_probe --any-server`) accept it.
- **The pipe** has a DACL of SYSTEM and administrators (all) and interactive users (read and write data and attributes, read control, synchronize: `0x120183`), which leaves out `FILE_CREATE_PIPE_INSTANCE`, so no user process can add an instance. The first instance uses `FILE_FLAG_FIRST_PIPE_INSTANCE`; if the name is taken, the service stops with an error in its log. Instances reject remote clients. Clients open the pipe with exactly those rights and allow only identification (`SECURITY_IDENTIFICATION`), not impersonation.
- **Installed copy.** A LocalSystem service must not run an executable users can replace, so `-install` copies `GlassFinderService.exe` to `%ProgramFiles%\Glass Finder` and registers that copy, never the one in `target`. Updating stops the service, replaces the file and starts it again.
- **Several volumes in one store.** Store keys are `record | link << 48 | volume << 58` (10 bits for the link: NTFS allows 1024 hard links; 6 bits for up to 64 volumes). `NtfsBuilder` takes the states of all volumes and returns one store and one `VolumeMap` per volume. The volume index flag bits (3.2) stay unused: the map knows the volume of every entry it can change, and nothing else needs it yet.
- **Live updates in the app**: the followers apply changes to a writable store under a mutex (`VolumeMap::apply`: insert, rename, move, metadata, hard-link flag, delete; a reused record or a changed kind is a delete and an insert). A publisher thread clones the store at most once a second when it changed, builds the sort data for the clone (or keeps the last one when only sizes, dates or attributes changed: name and path order do not depend on them) and swaps it in like any new index. It holds back while the user typed a search in the last 1.5 s and spends at most a fifth of the time publishing: the first live test on C:, which changes every second, had typing latency at 116 ms p95 without that (39–49 ms with it, as in Phase 2); then the last search runs again and the UI gets `results_changed`. The price is a second copy of the store in memory and a full sort per publish (about 0.4 s for 1.5 million entries); an incremental sort index is later work (M1.4). (Since M1.4 a publish sorts only the changed entries as a delta and merges it in linear time when it grows; a full build only after a folder of the base was renamed or moved, or a compaction: 3.6.) Ids are compacted when an eighth of them are dead; the maps follow through the `IdMap`.
- **Fallbacks.** No service, a service that does not list a root drive, or a failed scan: the app crawls, as before M1.6. A volume without a journal is read but not followed. When the journal no longer holds the checkpoint (deleted, recreated, wrapped), the app reads the volumes again.
- **What the service still does not do** (planned in this section): ACL filtering per client, ReFS, volumes without a drive letter, removable drives, volume arrival and removal, and sharing one service between several instances through `service_pipe_name`.

## 5. Everything compatibility endpoints (`crates/ipc-server`)

- **IPC v1/v2**: a hidden top-level window of class `EVERYTHING_TASKBAR_NOTIFICATION` on its own thread. It must be top-level, not message-only, because the SDK uses plain `FindWindow`. It handles `EVERYTHING_WM_IPC` commands and `WM_COPYDATA` queries; replies are sent with `SendMessage(WM_COPYDATA)` to the caller's reply window, laid out byte-for-byte as in `everything_ipc.h` (packed structs, QUERY2 fields in request-bit order). Posts `EVERYTHING_IPC_CREATED` at start. Uses `ChangeWindowMessageFilterEx` when the app runs elevated.
- **IPC v3**: named pipe `\\.\PIPE\Everything IPC Session <session-id>`, created before the window like Everything 1.5, protocol per PARITY IPC-019.
- **Coexistence (D-008)**: at startup, if another process already owns the window class or the pipe, Glass Finder leaves both alone and the status bar says so. Setting: auto (default), always, never.
- **Glass Finder's own pipe** (`\\.\pipe\GlassFinder <session> (<instance>)`) carries the richer API used by `gf.exe`: everything in IPC v3 plus tags, content search, duplicates and JSON output.
- **Shim `Everything64.dll`**: deferred (D-015). Tools ship voidtools' own DLL, which already speaks the IPC above.

## 6. Servers (`crates/servers`)

All servers share one tokio runtime inside `GlassFinder.exe`, are off by default, and bind to `127.0.0.1` by default (D-011).

| Server | Stack | Notes |
|---|---|---|
| HTTP (Everything-compatible) | hyper + axum | Query keys, HTML defaults and JSON format exactly as in PARITY section 10. Classic HTML page kept for tests; the default page is the glass web client |
| ETP/FTP | custom tokio state machine | Command set, reply texts and the `EVERYTHING` extension exactly as in PARITY section 11. Read-only. Data connections are checked against the control connection's IP |
| Remote API | axum, rustls, tokio-tungstenite | REST plus WebSocket under `/api/v1`. API keys (argon2-hashed), optional user/password, per-folder allow-lists, read-only default, rate limiting (`governor`), optional mDNS (`mdns-sd`). Self-signed certificate via `rcgen` or a user certificate. Secrets live in Windows Credential Manager |

Path safety for every server: a request path is resolved against the index (it must be an indexed entry inside an allowed root), never joined to the file system directly, so `..` and alternate encodings cannot escape.

## 7. Extra features

| Crate | Design |
|---|---|
| `crates/content` | tantivy index per instance. Extractors: plain text, code, Markdown, CSV, JSON, XML, HTML; docx, xlsx, pptx, odt (zip plus XML); PDF text; .eml and basic .msg; subtitles; Windows IFilters as a fallback (which is also how Everything's `content:` works). Optional OCR through `Windows.Media.Ocr`. A background worker at idle priority (`THREAD_MODE_BACKGROUND_BEGIN`) pauses on battery and while the user is active (`GetLastInputInfo`). Without the content index, `content:` falls back to reading files, exactly like Everything |
| `crates/analyzers` | Duplicates: group by size from the index (instant), then xxh3 of the first and last 64 KB, then full BLAKE3 in parallel with memory-mapped reads; keep rules; Recycle Bin by default; undo log. Disk usage: folder sizes aggregated from the index in one pass; squarified treemap and sunburst layout computed in Rust, drawn on a canvas in the UI. Tags: SQLite (`rusqlite`, bundled) keyed by volume serial plus file id so tags survive renames and moves, with optional mirroring to an NTFS alternate data stream |
| UI only | Command palette (Ctrl+K), action system (built-in actions plus user actions in TOML), batch rename with live preview, preview pane. User scripts run in a sandboxed JS context with no file system access except through declared actions |
| `crates/servers` | Optional natural-language adapter: sends the sentence to a user-configured local endpoint (Ollama or llama.cpp) or an API the user supplies, and always shows the generated query for confirmation before running it |

## 8. Desktop shell (`src-tauri`)

- Tauri 2. Window: no native decorations, custom title bar, Mica on Windows 11 with Acrylic or solid fallback, rounded corners from DWM.
- Windows 11 snap layouts need the maximize button to answer `WM_NCHITTEST` with `HTMAXBUTTON`. The window procedure is subclassed for that, using the button rectangle the UI reports.
- Commands are thin wrappers over engine calls: `search`, `get_rows`, `get_status`, `open`, `context_menu`, and so on. Events: `results_changed`, `index_status`, `task_progress`.
- Shell icons and thumbnails are served through custom URI schemes (`gficon://`, `gfthumb://`) answered asynchronously from a cache filled by `IShellItemImageFactory`, so image loading never touches the command channel and never blocks the list.
- The native Explorer context menu (`IContextMenu`, including shell extensions) is shown with Win32 `TrackPopupMenuEx` at the cursor and merged with Glass Finder's items.
- Tray icon, global hotkeys (`RegisterHotKey`; optional double-Ctrl through a low-level keyboard hook), single-instance forwarding of command lines, multiple windows, per-monitor DPI v2.

#### Decisions made in Phase 2

Code: `src-tauri` (package `glass-finder`, binary `GlassFinder`). Phase 2 came before M1.4 to M1.8, so the app indexes with the folder crawler (`gf_engine::source::crawler`) at every start (since M1.7 behind the saved index, 3.5) and sorts with `gf_engine::results` (interim until M1.4: name and path orders, no delta).

- **Core and shell are separate.** `core.rs` holds the index, searches, views and indexing and has no Tauri dependency, so it builds and is tested on Linux; `app.rs` (Windows only) is the thin Tauri layer. Tauri and its plugins are `cfg(windows)` dependencies.
- **Immutable index, swapped whole.** Searches always run on an immutable `Index` (store plus `SortIndex`) behind an `Arc`; indexing builds a new one and swaps it in, and searches in flight finish on the old one. During the first crawl, partial stores (from a clone of the builder) are swapped in at growing intervals, so search works within a second of starting. Live updates (M1.6) go to a separate writable store; a publisher clones it, sorts the clone and swaps it in at most once a second while changes arrive.
- **Views by id.** A finished search becomes a view with a new id; `get_rows(view_id, start, count)` reads that view only and answers `stale` for any other. The UI accepts only replies with a larger view id for the request it currently shows, so out-of-order replies cannot show wrong rows. After an index swap the shell re-runs the last request and sends `results_changed`.
- **Search on the blocking pool.** `search` is an async command that runs the engine call with `spawn_blocking`; searches are serialised by one lock, and each one first bumps the `SearchEpoch` so the one still running stops at its next chunk.
- **The window is created in code**, hidden until the UI reports ready (no white flash), with its WebView2 data under `%LOCALAPPDATA%\GlassFinder\WebView2`. Native decorations stay for now; the frameless glass window is Phase 4.
- **Release builds embed the UI** through the `custom-protocol` feature; debug builds load the Vite dev server, so `cargo clippy` and `cargo test` never need `ui/dist`. `tauri-build` embeds the icon, version information and manifest (instead of `gf-build`, whose resources would clash).
- **Hotkey and single instance** use `tauri-plugin-global-shortcut` and `tauri-plugin-single-instance`. The hotkey is registered after start-up; if another program owns it, the app runs without it and says so.

## 9. Frontend (`ui`)

- React 19, TypeScript strict, Vite, Zustand for state, Tailwind v4 with CSS variables for tokens, Motion (Framer Motion) for springs, honouring reduced motion.
- **Results list**: a custom fixed-row-height virtualizer (row height 36 or 44, or the classic dense table). The list keeps a cache of row windows keyed by result epoch and index, requests missing windows with a short debounce, and draws placeholders meanwhile. `backdrop-filter` is used only on a few large surfaces, never per row.
- **Design system**: tokens and components (buttons, pills, toggles, sliders, menus, dialogs, tabs, toasts, empty states) on a hidden `/#/design` route, in dark and light, with Playwright screenshot tests per component.
- **Remote mode**: the same bundle served by the remote API, talking to `/api/v1` instead of Tauri commands through a small transport interface.

#### Decisions made in Phase 2

Code: `ui/src` (`api.ts`, `store.ts`, `rowCache.ts`, `virtual.ts`, `components/`). Motion and the design system are Phase 4.

- **Row height 22 px** (Everything's dense table). The scrollable height is capped at 8 million pixels and scroll positions are scaled onto the full list, because Chromium caps an element's height (about 33.5 million pixels, under 1.6 million rows at 22 px). Rows are drawn in a sticky viewport inside the spacer.
- **Row-window cache**: blocks of 128 rows per view, the visible blocks requested first plus one block on each side, at most 96 blocks kept (the farthest from the visible ones dropped). When the index changes under the same search, the old rows stay on screen until their block is refetched, so the list does not flicker during indexing.
- **Every keystroke searches**; there is no debounce, because the shell cancels the previous search and the engine refines. Replies to older requests are dropped by a sequence number.
- **Measurements built in**: the status bar shows keystroke-to-paint latency (last, p50, p95), and `--benchmark=<file>` runs a fixed typing and scrolling script inside the window and writes JSON (PROGRESS.md, Phase 2).

## 10. Configuration and data

| Data | Location | Format |
|---|---|---|
| Settings | `%APPDATA%\GlassFinder\GlassFinder[-<instance>].ini`, or next to the exe in portable mode | INI, with Everything's key names where a setting exists in both, so the Advanced page can mirror Everything's |
| Index | `%LOCALAPPDATA%\GlassFinder\<instance>\Index.gfdb` | Section 3.5 |
| Filters, bookmarks, search and run history | `%APPDATA%\GlassFinder\` | CSV, compatible with Everything's files so users can import them |
| Tags, duplicate undo log | `%LOCALAPPDATA%\GlassFinder\<instance>\` | SQLite |
| Content index | `%LOCALAPPDATA%\GlassFinder\<instance>\content\` | tantivy |
| Secrets | Windows Credential Manager | |

## 11. Testing

| Layer | How |
|---|---|
| Parser and evaluator | Unit tests per grammar rule; a corpus of 500+ queries run over a deterministic synthetic tree; proptest comparing the optimised evaluator with a naive reference evaluator; fuzzing of the parser (cargo-fuzz on a Linux runner, since the query modules are platform-independent) |
| Everything as oracle | The corpus's expected results come from the reference Everything 1.5 copy: a test tool loads the synthetic tree into a separate named Everything instance, runs every corpus query over IPC, and writes golden files that are committed. CI then needs no Everything. Any difference is either a bug or a recorded decision in PARITY.md |
| MFT and USN parsing | Recorded fixtures (raw FILE records and USN buffers, including attribute lists, hard links, fixup errors) |
| Live indexing | Admin-only integration tests: create and mount a VHDX, format NTFS, create, rename and delete files, assert the index follows via USN. Run locally with elevation and in an elevated CI job |
| IPC, HTTP, ETP | Byte-level tests against the formats in PARITY; the voidtools SDK DLL from the reference copy is used as a real client in a test |
| UI | Vitest for components and stores; Playwright against the Tauri WebView through `tauri-driver`; screenshot tests for the design system |
| Performance | criterion benchmarks on 1M and 5M synthetic entries (build rate, bytes per entry, query latency percentiles for 10 queries, sort switch); results in `docs/BENCHMARKS.md`. CI fails on a regression over 10% measured on the same runner type |

### 11.1 The oracle harness (M3.2)

Code: `gf_testkit::oracle` (`ipc`, `client`, `tree`, `corpus`, `golden`), `crates/engine/examples/oracle.rs`, `crates/engine/tests/oracle.rs`; data in `crates/testkit/oracle/`.

- **IPC3 over the named pipe.** Everything 1.5 answers searches on `\\.\PIPE\Everything IPC Session <n> (<instance>)`. `oracle::ipc` writes and reads the messages of ES 1.1.1.40's `ipc3.c` (MIT, credited in the module): an 8-byte header (command or response code, payload size), variable-length sizes (one byte below 255, then 2, 4 or 8 bytes after 0xFF escapes), a search request with the search flags, the text, offset 0, all results, one sort (name, ascending) and one property (the full path), and a reply split over messages (100 more data, 200 done). `oracle::client` finds the pipe by listing `\\.\pipe\` for a name that starts with `Everything IPC` and ends with the instance in parentheses, and opens it like a file, so the harness needs no Win32 calls and no `unsafe`. Only the client is `cfg(windows)`; the format is tested on every platform.
- **The oracle tree is a file list.** `oracle::tree` is the 20 000-entry synthetic tree (`SynthSpec::new(20_000)`, the default seed) and 88 probe entries under a root `P:` whose names test the decisions marked VERIFY: Turkish dotted and dotless i, the Kelvin sign, `ß` and `ẞ`, final sigma, title-case digraphs, full-width letters (D-023), `ø`, `æ`, `ł`, combining accents, Hangul and kanji (D-024), punctuation and white space, names with wildcard and operator characters, dots and extensions, siblings and stems, deep and empty folders. Both go into one EFU file list; Everything indexes it as its only content and the engine reads the same bytes with its EFU reader, so both see the same names, sizes, dates and attributes. Golden files name results by row (the index in the list) and record the list's FNV-1a hash.
- **The corpus is a text file.** `oracle/corpus.txt`: one query per line as typed, optionally after the Search menu toggles in braces (`{case,path} Report`), 660 queries: the synthetic vocabulary, operators and quoting, the wildcard, path, regex, function and modifier lists of the `query_model` test, every modifier on a word, a wildcard and a path, the global toggles, and queries aimed at the probes. Queries that depend on the clock or on the locale's date order are left out; the golden header records the time zone and the clock of the run anyway, and the comparison reads dates in that zone.
- **The runner** (`cargo run -p gf-engine --example oracle -- --everything <Everything.exe>`) writes the file list and a fresh `Everything.ini` (no volumes, no update check, no history, no tray icon; size, both dates and attributes indexed, since the defaults leave out date created and attributes) to `target/oracle/`, starts Everything as the separate instance `gf-oracle` with `-config`, `-db` and `-filelists`, waits until the pipe answers and the index holds every row, runs the corpus and writes `oracle/golden.txt`, then closes the instance with `-exit`. The user's own Everything is another instance and is not touched. Nothing is run from `reference/` without the user's approval (PLAN checkpoint M3.2).
- **The comparison** (`tests/oracle.rs`) parses each corpus line with the toggles as `SearchOptions` (the global regex toggle as `regex*:`, SYN-016), searches the store read from the same file list and compares the result rows as sets with the golden file. A difference must be listed in `oracle/differences.txt` with its reason (a PARITY decision, `BUG`, or `OPEN-<topic>` while it has not been worked through), otherwise the test fails; a listed line whose query is gone fails too. The test writes every difference to `target/oracle/report.txt`. Everything's order stays in the golden file for the sort decisions (D-018, D-038). A listed line whose query now matches Everything fails too, so the list only holds live differences. A third test compares the engine's name order with the order of the empty search. Without a golden file the comparison passes and says so; a second test runs every corpus line on the probes after a 400-entry synthetic tree and checks the optimised evaluator against the naive one.
- **M3.2c.** The 149 differences of the first run came down to 13, all recorded as decisions (D-046, D-049): the folding (D-023, D-024), the empty operands of `|` and `!` (D-033), wildcard path patterns that start at any path component, `wildcards:` with `\` escapes and whole names (D-045), function values (D-041, D-043, D-048).
- **A compact golden file.** Everything returned every result in one total name order: each result is a part of the empty search's list in the same order. So the empty search's rows are written once, and every other result as gaps between positions in that order, with runs (`~ 5 1+3 2`); a result out of that order would be written as rows. 660 queries take 790 KB instead of 4.6 MB.

## 12. Repository layout

```
/crates
  engine/        index store, sources, watchers, query, sort, results, EFU, history
  protocol/      wire types shared by the service, the app and gf.exe          (added, X-1)
  service/       GlassFinderService.exe                                         (added, X-1)
  ipc-server/    Everything IPC v1/v2 window, IPC v3 pipe, Glass Finder pipe
  servers/       HTTP, ETP/FTP, remote API, NL adapter
  content/       extractors, tantivy index
  analyzers/     duplicates, disk usage, tags
  testkit/       synthetic trees, golden-file harness, Everything oracle client (added, X-1)
  build/         build-script helper: icon, version info, manifest for the .exe files
  winapp/        Windows desktop helpers shared by the executables
/src-tauri       desktop shell: GlassFinder.exe (core.rs engine side, app.rs Tauri, cli.rs switches)
/ui              React app (Vite; npm project, not a Cargo member)
/cli             gf.exe
/assets/icon     glassfinder.svg (source), .ico and .png built by build-icon.ps1
/installer       Inno Setup script and build-installer.ps1 (interim setup until M6.2)
/scripts         install.ps1 (one-command build-from-source install)
/docs
/reference       local only, git-ignored: voidtools reference copy and sources
```

## 13. Main dependencies

Rust: `windows` (Win32 and WinRT), `rayon`, `memchr`, `aho-corasick`, `regex` with `fancy-regex` fallback, `parking_lot`, `crossbeam-channel`, `serde` and `postcard`, `xxhash-rust`, `blake3`, `zstd`, `tantivy`, `rusqlite` (bundled), `tokio`, `axum`, `rustls`, `rcgen`, `tokio-tungstenite`, `governor`, `mdns-sd`, `argon2`, `tauri` 2; tests: `proptest`, `criterion`, `insta`.

UI: `react`, `react-dom`, `zustand`, `tailwindcss` 4, `motion`, `clsx`; later `pdfjs-dist` for PDF preview and a syntax highlighter; tests: `vitest`, `@testing-library/react`, `@playwright/test`.

Each dependency is pinned in the lock file; licences are checked with `cargo-deny` and listed in `THIRD_PARTY_NOTICES.md`.

## 14. Deviations from the brief (for review)

| ID | Brief says | Plan | Why |
|---|---|---|---|
| X-1 | Five crates under `/crates` | Adds `protocol`, `service`, `testkit` | The service needs its own binary; shared wire types avoid drift; the oracle harness is shared by several test suites |
| X-2 | Idle RAM under 150 MB for the whole app | Under 150 MB for the engine process with 2M files and default columns; WebView2 measured separately and releasable (3.4) | WebView2 alone uses most of that budget |
| X-3 | Shim `Everything64.dll` | Deferred, low priority (D-015) | Third-party tools ship voidtools' DLL, which works against Glass Finder's IPC unchanged |
| X-4 | Signed IPC messages | Mutual process authentication on the service pipe | No shared secret to protect; see section 4 |
| X-5 | Everything's `es:` protocol and "Search Everything" label | `gf:` protocol and "Search with Glass Finder" (D-009) | Avoids taking over or impersonating an installed Everything |
| X-6 | Tag search as `tag:` | `gftag:` (D-014) | `tag:` is already an Everything function for Windows tags |
| X-7 | Settings format unspecified | INI with Everything-compatible keys | Lets the Advanced page and import from Everything work |

## 15. Risks

| Risk | Mitigation |
|---|---|
| Raw MFT parsing edge cases (attribute lists, huge fragmented MFTs, compressed or sparse files, corrupt records) | Fixture corpus, fuzzing of the record parser, `FSCTL_ENUM_USN_DATA` fallback per volume |
| Matching Everything's exact behaviour where it is undocumented | Oracle tests against the reference copy; every intentional difference recorded in PARITY.md |
| Name sort order | Decide with the oracle before building fast-sort ranks (D-018) |
| WebView2 memory and first-show latency | Keep-ready window by default; measure in Phase 2 |
| Snap layouts and Mica with a frameless WebView window | Native subclass for `WM_NCHITTEST`; solid fallback |
| CI cost: Windows runners use private-repo minutes at twice the Linux rate | Platform-independent tests and fuzzing on Linux runners; Windows jobs only for Windows code |
| Code signing (needed for the service's client check and for SmartScreen) | Hash allowlist for unsigned builds; signing hooks documented for when a certificate exists |
