# Glass Finder: Everything Parity Checklist

Every user-visible feature of voidtools Everything that Glass Finder must match, one checkbox each.
This file is the contract for "1:1 parity". Each item gets a test ID once it is implemented.

## Legend

| Mark | Meaning |
|---|---|
| `[ ]` | not started |
| `[~]` | partly done |
| `[x]` | done and covered by a test |
| **1.5** | documented as "Requires Everything 1.5". Untagged items exist in 1.4 and 1.5 |
| **VERIFY** | the source was a summary, forum post, header comment or memory, not verbatim docs. Re-check before implementing |
| **N/A** | not implemented on purpose. Reason given in section 16 |
| **GF** | Glass Finder extension, not an Everything feature. Listed only where it shares a name with one |
| P1 to P6 | target phase (see the master plan) |

Item IDs (`SYN-001` and so on) stay fixed once assigned, so tests and commits can cite them.

## Parity target (confirmed 2026-12-06)

The voidtools site now documents **Everything 1.5** (current build 1.5.0.1424b, beta). Many features there are tagged "Requires Everything 1.5".
Target: **all 1.4 behavior, plus every 1.5 feature listed here**.
Where 1.4 and 1.5 disagree (for example Ctrl+T, `len:`, the Picture/Image filter), the 1.5 behavior wins and the 1.4 form is kept as an alias where possible. Section 15 lists each case.

## Sources (read 2026-12-06)

- Search: [searching](https://www.voidtools.com/support/everything/searching/), [search_syntax](https://www.voidtools.com/support/everything/search_syntax/), [search_modifiers](https://www.voidtools.com/support/everything/search_modifiers/), [search_functions](https://www.voidtools.com/support/everything/search_functions/), [properties](https://www.voidtools.com/support/everything/properties/)
- Settings: [options](https://www.voidtools.com/support/everything/options/), [indexes](https://www.voidtools.com/support/everything/indexes/), [folder_indexing](https://www.voidtools.com/support/everything/folder_indexing/), [file_lists](https://www.voidtools.com/support/everything/file_lists/), [ini](https://www.voidtools.com/support/everything/ini/) (verbatim to about 55%, the rest from a summary)
- Service and instances: [everything_service](https://www.voidtools.com/support/everything/everything_service/), [multiple_instances](https://www.voidtools.com/support/everything/multiple_instances/)
- UI: [keyboard_shortcuts](https://www.voidtools.com/support/everything/keyboard_shortcuts/), [using_everything](https://www.voidtools.com/support/everything/using_everything/), [results](https://www.voidtools.com/support/everything/results/), [run_history](https://www.voidtools.com/support/everything/run_history/), [search_history](https://www.voidtools.com/support/everything/search_history/), [FAQ](https://www.voidtools.com/faq/)
- Interfaces: [command_line_options](https://www.voidtools.com/support/everything/command_line_options/), [command_line_interface (es.exe)](https://www.voidtools.com/support/everything/command_line_interface/), [http](https://www.voidtools.com/support/everything/http/), [etp](https://www.voidtools.com/support/everything/etp/), [sdk](https://www.voidtools.com/support/everything/sdk/) and its function pages, [ipc](https://www.voidtools.com/support/everything/sdk/ipc/), [ipc_c_example](https://www.voidtools.com/support/everything/sdk/ipc_c_example/)
- IPC header (MIT): [voidtools/ES src/everything_ipc.h](https://github.com/voidtools/ES)
- Reference copy (local only, in git-ignored `reference/`): Everything 1.5.0.1424b x64 portable (SHA-256 checked against voidtools' published list) and Everything-SDK.zip. Used for the built-in Search Syntax help text, the default filter definitions and the SDK's `Everything.c` reply reader
- voidtools source code, MIT licensed (local only, in `reference/`): HTTP Server plugin 1.0.5.6 (`http_server.c`), ETP Server plugin 1.0.2.5 (`etp_server.c`), ES 1.1.1.40 (`es.c`, `ipc3.c`, `ipc3.h`, `Everything3.h`, `property_name_to_id_macro.h`). Used for wire formats and the property catalog. Any table derived from them is credited in `THIRD_PARTY_NOTICES.md`
- Returned 404: `/support/everything/filters/`, `/support/everything/bookmarks/`
- Not read yet (needed in Phase 3): result_omissions, recent_changes, index_journal, find_duplicates, everything_server, plugins, customizing, language_ids, the tail of the INI page, the remaining SDK function pages, the ES source for IPC v3

---

## 1. Search syntax

### 1.1 Grammar and operators (P3)

- [~] SYN-001 Term form `[!][modifier:]...[function:]text`. M1.3: `[!][modifier:]text` with any number of modifiers; functions come with M3.1 (an unknown `name:` is literal text until then). Tests `query::parse::tests::*`, `tests/query_model.rs`
- [x] SYN-002 Space = AND. M1.3. Tests `query::parse::tests::syn_002_space_is_and`, `query::tests::syn_002_and`
- [x] SYN-003 `|` = OR. Spaces around `|` are ignored. M1.3. Tests `query::parse::tests::syn_003_bar_is_or_and_spaces_around_it_are_ignored`, `query::tests::syn_003_or`
- [x] SYN-004 `!` = NOT, applies to the next term or group. M1.3; `!!x` = `x`, a dangling `!` is ignored (D-033). Tests `query::parse::tests::syn_004_not`, `query::tests::syn_004_not`
- [~] SYN-005 `< >` grouping. Also a sub-expression inside a function value (`content:<abc 123>`). M1.3: groups done (a missing `>` closes at the end, D-033); function values wait for M3.1. Tests `query::parse::tests::syn_005_groups`, `query::tests::syn_005_groups`
- [x] SYN-006 `" "` makes text literal (spaces, operators, wildcards). M1.3: quotes escape spaces and operators but not wildcards, per the built-in help (D-027). Tests `query::parse::tests::syn_006_quotes`, `query::tests::syn_006_quotes`
- [x] SYN-007 Default precedence: OR binds tighter than AND (`a b | c` = `a AND (b OR c)`). M1.3. Tests `query::parse::tests::syn_007_008_precedence`, `query::tests::syn_007_008_precedence`
- [x] SYN-008 Option: AND binds tighter than OR (Options > Search; INI `operator_precedence` 0 = OR first, 1 = AND first). M1.3: `SearchOptions::precedence`. Same tests as SYN-007
- [x] SYN-009 Per-query `?and-precedence:` and `?or-precedence:` **1.5** M3.1d: as `?` globals anywhere in the text, the last one wins; the text is parsed again with that precedence. On a term or group they do nothing (D-045). Tests `query::modifier_tests::*`, `query_model`
- [x] SYN-010 "Allow literal operators": `AND`, `OR`, `NOT` words act as operators. Quotes escape them. M1.3: uppercase whole words only (D-034). Tests `query::parse::tests::syn_010_literal_operators`, `query::tests::syn_010_literal_operators`
- [x] SYN-011 Terms are reordered so the cheapest run first. `no-reorder:` turns this off **1.5** M3.1d: the planner runs the cheapest terms of an AND or OR first; `?no-reorder:` keeps the written order (D-045). Tests `query::modifier_tests::*`, `query_model`
- [x] SYN-012 `no-!:` treats `!` as a literal character **1.5**. M1.3: per term, per group and as `?no-!:`. Tests `query::parse::tests::syn_012_no_excl`, `query::tests::syn_012_no_excl`
- [ ] SYN-013 "Replace forward slashes with backslashes" option (default VERIFY)
- [x] SYN-014 Entities `&sp: &vert: &excl: &lt: &gt: &quot: &#n: &#xn: &quest: &ast:` **1.5** M3.1d: in term text and function values, also in quotes; names ignore case; `&#0:`, surrogates and unknown names stay literal. The characters are literal: `&vert:` is no OR, `&ast:` and `&quest:` (and `#`, `[`, `]` from `&#n:`) are no wildcards (D-045). Tests `query::lex::tests::entities`, `query::modifier_tests::entities`, `query_model`
- [~] SYN-015 Function and modifier names are case-insensitive, and their dashes are optional (`date-modified:` = `datemodified:`). M1.3: modifier names (case-insensitive, dashes optional); function names come with M3.1. Tests `query::lex::tests::names_ignore_case_and_dashes`, `query::parse::tests::syn_015_019_modifier_names`
- [x] SYN-016 `*` after a modifier or function name makes the rest of the query literal (`regex*:`, `wildcards*:`) **1.5**. M1.3: works after any modifier. Tests `query::parse::tests::syn_016_star_makes_the_rest_literal`, `query::tests::syn_016_star_literal`
- [x] SYN-017 `::` prefix forces the built-in meaning when a user macro has the same name **1.5** M3.3: `query::macros::Macros::expand` drops the `::` and leaves the term to the parser. Test `lists::tests::macros_from_the_lists_search_like_their_filters`
- [x] SYN-018 `?` prefix makes a modifier apply to the rest of the query **1.5**. M1.3: applies to the whole query, terms before it included (D-028). Tests `query::parse::tests::syn_018_global_modifiers`, `query::tests::syn_018_global_modifiers`
- [x] SYN-019 `no-` prefix disables a modifier (`no-case:`). 1.4 spellings without the dash also work (`nocase:`). M1.3; `no` works on every modifier (D-036). Tests `query::parse::tests::syn_015_019_modifier_names`, `query::tests::syn_015_019_modifier_spelling`
- [x] SYN-020 Modifiers apply to `< >` groups as well as single terms. M1.3: text modifiers are inherited, `file:`/`folder:` filter the group (D-031). Tests `query::parse::tests::syn_020_modifiers_on_groups`, `query::tests::syn_020_modifiers_on_groups`
- [x] SYN-021 Empty search shows every indexed item (unless "Hide results when search is empty" is on). M1.3 (engine side; the hide option is UI). Test `query::tests::syn_021_empty_search_shows_everything`

### 1.2 Wildcards (P3)

- [x] WC-001 `*` matches zero or more characters, but not `\`. M1.3. Tests `query::text::tests::wildcards`, `query::tests::wildcards`
- [x] WC-002 `**` matches zero or more characters, including `\` **1.5**. M1.3. Same tests
- [x] WC-003 `?` matches exactly one character, but not `\`. M1.3. Same tests
- [x] WC-004 A wildcard term must match the whole filename: `foo*` = starts with foo, `*foo*` = contains foo ("Match whole filename when using wildcards", default on). M1.3: anchors both ends of the name, or of the full path for a path term (D-037). M3.2c: a path pattern may start at any path component (`*\docs\*` = the children of every `docs` folder, `path:*.txt` = the `.txt` files), as in Everything. Same tests
- [x] WC-005 With that option off, wildcard terms match anywhere in the name. M1.3: `SearchOptions::match_whole_filename_with_wildcards`. Test `query::tests::wildcards`
- [x] WC-006 `wildcards:` extended set: `#` digit, `[abc]`, `[!abc]`, `\` C-style escapes **1.5** M3.1d: `#` (an ASCII digit), `[abc]`, `[a-z]`, `[!abc]` with an explicit `wildcards:`; a class never matches `\`, its members fold like the text. M3.2c: `\` escapes the next character (`\\` is the path separator), and `wildcards:` matches the whole name even without a wildcard (D-045, measured). Tests `query::text::tests::extended_wildcard_set`, `query::modifier_tests::extended_wildcards`, `query_model`
- [x] WC-007 `no-wildcards:` makes `*` and `?` literal. INI `wildcards` (default 1). M1.3: `SearchOptions::wildcards` and `no-wildcards:`. Test `query::tests::wildcards`
- [x] WC-008 `star-all:` (`starall:`) lets `*` also match `\` and `/` **1.5** M3.1d: `*` becomes `**`. Tests `query::text::tests::star_all_and_literal_marks`, `query::modifier_tests::star_all`, `query_model`

### 1.3 Path matching (P3)

- [x] PATH-001 A term containing `\` is matched against the full path (`\downloads`). M1.3. Test `query::tests::path_terms`
- [~] PATH-002 Trailing `\` = folders only, exact folder (`C:\windows\media\`). M1.3: implemented as a substring of the full path, so the trailing `\` gives what is inside the folder (`C:\windows\media\` matches `C:\Windows\Media\chord.wav`, not the folder itself), as the PATH-003 wording implies (D-029, VERIFY). Test `query::tests::path_terms`
- [x] PATH-003 Without a trailing `\`, a path term also matches longer names (`C:\windows\media` matches `C:\Windows\Media2`). M1.3. Test `query::tests::path_terms`
- [x] PATH-004 Match Path toggle (Ctrl+U), and `path:` / `\:` / `no-path:` per term. M1.3 (engine side: `SearchOptions::match_path`, the modifiers; the key binding comes with the UI). Tests `query::tests::path_terms`, `query::parse::tests::resolve_paths_and_drives`
- [x] PATH-005 A drive term `d:` limits results to that drive. `d:|e:` and `!e:` work too. M1.3: `X:` alone is the root named `X:` and everything below it (D-030). Test `query::tests::path_terms`
- [ ] PATH-006 UNC paths (`\\server\share\`)
- [x] PATH-007 Quoted paths with spaces (`"c:\program files\"`). M1.3. Test `query::tests::path_terms`
- [ ] PATH-008 Filename parts that can be targeted: full path, name, path, stem, extension

### 1.4 Matching options: toggles, modifiers and defaults (P3)

Each option exists as a menu toggle, a status bar indicator, a Home default, a filter or bookmark setting, an IPC flag and a modifier.

- [x] OPT-001 Match case: Ctrl+I, `case:` / `no-case:`. Default off. M1.3 (engine side: `SearchOptions::match_case`; the key binding comes with the UI). Case folding: D-023. Test `query::tests::match_options_and_modifiers`
- [x] OPT-002 Match whole word: Ctrl+B, `whole-words:` / `ww:` / `no-whole-words:` (1.4: `wholeword:`, `nowholeword:`, `noww:`). M1.3 (engine side: `SearchOptions::match_whole_word`). Word rule: D-025. Tests `query::text::tests::whole_words`, `query::tests::match_options_and_modifiers`
- [x] OPT-003 Match path: Ctrl+U. M1.3 (engine side: `SearchOptions::match_path`). Test `query::tests::path_terms`
- [x] OPT-004 Match diacritics: Ctrl+M, `diacritics:` / `diac:` / `no-diacritics:`. M1.3 (engine side: `SearchOptions::match_diacritics`). Folding: D-024. Tests `query::text::tests::folding`, `query::tests::match_options_and_modifiers`
- [~] OPT-005 Match prefix (start of words): `prefix:` / `no-prefix:` **1.5** M3.1d: `SearchOptions::match_prefix` and the modifiers (MOD-008); the menu item waits for M3.6. Tests `query::modifier_tests::*`, `query_model`
- [~] OPT-006 Match suffix (end of words): `suffix:` / `no-suffix:` **1.5** M3.1d: `SearchOptions::match_suffix` and the modifiers (MOD-009); the menu item waits for M3.6. Tests `query::modifier_tests::*`, `query_model`
- [~] OPT-007 Ignore punctuation: `ignore-punctuation:` / `nopunc:` **1.5** M3.1d: `SearchOptions::ignore_punctuation` and the modifiers (MOD-003); which characters count: D-045; the menu item waits for M3.6. Tests `query::modifier_tests::*`, `query_model`
- [~] OPT-008 Ignore white-space: `ignore-whitespace:` / `nows:` **1.5** M3.1d: `SearchOptions::ignore_whitespace` and the modifiers (MOD-004); the menu item waits for M3.6. Tests `query::modifier_tests::*`, `query_model`
- [x] OPT-009 Regex (global toggle): Ctrl+R. When on, all normal syntax is off and the whole search is one regex M3.3: see RX-002
- [x] OPT-010 Wildcards on or off (INI `wildcards`). M1.3: `SearchOptions::wildcards`. Test `query::tests::wildcards`
- [ ] OPT-011 Pinyin (INI `pinyin`, default 0)

### 1.5 Search modifiers (P3)

Syntax: `modifier:[function:]text`.

Text and name matching
- [x] MOD-001 `case:` / `no-case:`. M1.3. Test `query::tests::match_options_and_modifiers`
- [x] MOD-002 `diacritics:` (`diac:`) / `no-diacritics:`. M1.3. Test `query::tests::match_options_and_modifiers`
- [x] MOD-003 `ignore-punctuation:` (`nopunc:`) / `no-ignore-punctuation:` **1.5** M3.1d: punctuation folds away in the name and the term (D-045). Tests `query::modifier_tests::*`, `query_model`
- [x] MOD-004 `ignore-whitespace:` (`nows:`) / `no-ignore-whitespace:` **1.5** M3.1d: white space folds away in the name and the term. Tests `query::modifier_tests::*`, `query_model`
- [x] MOD-005 `file:` (files only). 1.4 aliases `files:`, `nofileonly:`. M1.3: `file:`, `files:`, `fileonly:`; `nofileonly:` disables it (D-036). Tests `query::parse::tests::resolve_kind_filters`, `query::tests::match_options_and_modifiers`
- [x] MOD-006 `folder:` (folders only). 1.4 aliases `folders:`, `nofolderonly:`. M1.3: `folder:`, `folders:`, `folderonly:`; `nofolderonly:` disables it (D-036). Same tests
- [x] MOD-007 `path:` (`\:`) / `no-path:` (1.4 `nopath:`). M1.3: an explicit `path:`/`no-path:` wins over the `\` rule (D-032). Tests `query::tests::path_terms`, `query::parse::tests::resolve_paths_and_drives`
- [x] MOD-008 `prefix:` / `no-prefix:` **1.5** M3.1d: a match starts at a word edge. Tests `query::modifier_tests::*`, `query_model`
- [x] MOD-009 `suffix:` / `no-suffix:` **1.5** M3.1d: a match ends at a word edge. Tests `query::modifier_tests::*`, `query_model`
- [x] MOD-010 `whole:` (`wfn:`, `whole-filename:`, `entire:`) / `no-whole:` (1.4 `wholefilename:`, `nowfn:`, `nowholefilename:`). M1.3. Tests `query::parse::tests::resolve_anchors_and_wildcards`, `query::tests::match_options_and_modifiers`
- [x] MOD-011 `whole-words:` (`ww:`) / `no-whole-words:`. M1.3 (D-025). Tests `query::text::tests::whole_words`, `query::tests::match_options_and_modifiers`
- [x] MOD-012 `start-with:` (`^:`, 1.4 `startwith:`). M1.3. Tests `query::text::tests::substrings_and_anchors`, `query::tests::match_options_and_modifiers`
- [x] MOD-013 `end-with:` (`$:`, 1.4 `endwith:`). M1.3. Same tests
- [ ] MOD-014 `multi-string:` / `no-multi-string:` (how multi-value properties are matched)
- [ ] MOD-015 `all-strings:` (every value of a multi-value property must match)

Content matching
- [ ] MOD-016 `each-line:` (`eachline:`). Match per line, stop at the first matching line
- [ ] MOD-017 `binary:` (byte stream, `\xNN` escapes)
- [ ] MOD-018 `hex:` (two-digit hex pairs become bytes)

Search mode
- [x] MOD-019 `regex:` / `no-regex:`. Per term, normal syntax stays on elsewhere. `regex:` consumes `|`. M1.3: `|` and `<` belong to the pattern; it ends at white space or a group-closing `>` (D-033); an invalid pattern is literal text (D-026). Tests `query::parse::tests::mod_019_regex_consumes_bar`, `query::tests::match_options_and_modifiers`
- [ ] MOD-020 `len:` (match by UTF-16 length). See decision D-002 for the 1.4 `len:` function
- [x] MOD-021 `wildcards:` / `no-wildcards:`. M1.3: `wildcards:` / `no-wildcards:` switch `*`, `?` and `**` per term; the extended set (WC-006) waits for M3.1. Test `query::tests::wildcards` M3.1d: an explicit `wildcards:` also turns on the extended set (WC-006). Tests `query::modifier_tests::*`, `query_model`
- [ ] MOD-022 `pinyin:` (`py:`), `pinyin-jian:` (`pyj:`), `pinyin-quan:` (`pyq:`)
- [ ] MOD-023 `soundex:` (SQL soundex, prefix, A to Z only)
- [ ] MOD-024 `to-string:`, `to-integer:`, `to-number:` (`#:`)
- [ ] MOD-025 `hex-to-number:`
- [x] MOD-026 `metric:` / `no-metric:` (1 KB = 1000 instead of 1024) M3.1c: `k`, `kb` ... `eb`; `kib` ... `eib` stay binary, named sizes keep their thresholds (D-044). Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [x] MOD-027 1.4 modifiers `ascii:` / `noascii:` and `utf8:` (VERIFY meaning; accept them at minimum) M3.1d: accepted with no effect (names are Unicode; VERIFY the 1.4 meaning). Tests `query::modifier_tests::*`, `query_model`

Result management
- [ ] MOD-028 `enable-result-omissions:` / `disable-result-omissions:` **1.5**
- [ ] MOD-029 `enable-temp-result-omissions:` / `disable-temp-result-omissions:` **1.5**
- [x] MOD-030 `no-highlight:` M3.1d: the term is not highlighted (HL-003). Tests `query::modifier_tests::highlighting`
- [ ] MOD-031 `search-current-results:` / `no-search-current-results:` (default on) **1.5**
- [ ] MOD-032 `from-disk:` (`fromdisk:`). Read values from disk, not from the index
- [ ] MOD-033 `notindexed:` (match properties that are not indexed) **1.5**
- [ ] MOD-034 `no-substitute:` (turn off `$property:` expansion)

Parsing, filters and menus
- [x] MOD-035 `and-precedence:`, `or-precedence:` **1.5** M3.1d: see SYN-009. Tests `query::modifier_tests::*`, `query_model`
- [x] MOD-036 `no-!:`, `no-reorder:` **1.5**. M1.3: `no-!:` done (SYN-012); `no-reorder:` not yet (the planner always orders by cost) M3.1d: `no-reorder:` as a global (SYN-011). Tests `query::modifier_tests::*`, `query_model`
- [ ] MOD-037 `and-filter:`, `or-filter:` (how a filter combines with the search; default OR) **1.5**
- [ ] MOD-038 `menu-break:`, `menu-separator:` (layout of filter and bookmark menus) **1.5**

Regex flags
- [x] MOD-039 `dot-all:` (`dotall:`), `global:`, `multi-line:` (`multiline:`), `ungreedy:`, `no-fast-regex:` M3.1d: `dot-all:`, `multi-line:`, `ungreedy:` set the regex flags; `global:` and `no-fast-regex:` are accepted with no effect (D-045). Tests `query::modifier_tests::regex_flags`, `query_model`

Undocumented, found in the 1.5.0.1424b parser's keyword table
- [ ] MOD-040 `literal:`, `!literal:`, `eval:`, `column-<n>:`, entity forms `&\;:` `&\|:` `quot:` `apos:` `amp:` `lt:` `gt:` (VERIFY behaviour against the reference copy; implement only what can be observed)

### 1.6 Comparison and range syntax (P3)

- [x] CMP-001 `f:value` = equal within the value's precision (`size:1kb` = 1024 to 2047 bytes) M3.1a: sizes and dates. Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [x] CMP-002 `f:=value` and `f:==value` = exact M3.1a.
- [x] CMP-003 `f:<v`, `f:<=v`, `f:>v`, `f:>=v` M3.1a: for sizes against the written value (`size:>1kb` = more than 1024 bytes), for dates against the period (`dm:>2024` = from 2025) (D-040).
- [x] CMP-004 `f:!=v` = not exactly. `f:!v` = not within precision M3.1a: neither matches unknown values (D-040).
- [x] CMP-005 Ranges `f:a..b` and `f:a-b` (inclusive) M3.1a: reversed ends are swapped; `a-b` when the whole text is not one value (`dm:2023-2024`).
- [x] CMP-006 `f:unknown` = value not indexed or not gathered M3.1a: also every value of a column that is not indexed.
- [x] CMP-007 `f:` with an empty value = any non-zero number or non-empty text M3.1a.
- [x] CMP-008 `;` lists are OR (`width:1920;3840`) M3.1a: each item may carry its own operator (`size:<10;>100`).
- [x] CMP-009 `!f:value` negation M3.1a: unlike `f:!v`, it also matches unknown values.

### 1.7 Size syntax (P3)

- [x] SIZE-001 Plain bytes (`size:65536`) M3.1a.
- [x] SIZE-002 Units `KB MB GB TB`, case-insensitive, 1 KB = 1024 M3.1a: also `B`, `bytes`, single letters `k m g t p e`, and `PB`, `EB`; decimals need a unit (`1.5mb` = 1.5 MB to 1.6 MB minus one byte).
- [x] SIZE-003 `metric:` makes units 1000-based M3.1c (MOD-026).
- [x] SIZE-004 Ranges `size:20mb..30mb` and `size:20mb-30mb` M3.1a.
- [x] SIZE-005 Named sizes (from the built-in Search Syntax help, 1.5.0.1424b): M3.1a: fixed thresholds (SIZE-006 not yet).
  `empty` = 0 bytes · `tiny` = 0 KB < size ≤ 10 KB · `small` = 10 KB < size ≤ 100 KB · `medium` = 100 KB < size ≤ 1 MB · `large` = 1 MB < size ≤ 16 MB · `huge` = 16 MB < size ≤ 128 MB · `gigantic` = size > 128 MB · `unknown`
- [ ] SIZE-006 INI thresholds for named sizes (`size_tiny` .. `size_huge`) (VERIFY)
- [ ] SIZE-007 `size-on-disk:` uses the same units, rounded to cluster size M3.1e: the function reads size values; the allocation size is not gathered yet, so only `unknown` matches (D-046, M3.7). Tests `props::tests::*`, `query_model`
- [~] SIZE-008 IEC prefixes `ki mi gi ti pi ei` (`KiB` ...): present in the parser's unit table, so accepted, 1024-based (VERIFY exact spellings) M3.1a: `kib` to `eib` accepted (other spellings VERIFY).

### 1.8 Date and duration syntax (P3)

- [x] DATE-001 Constants: `today`, `yesterday`, `mtd`, `ytd`, `qtd`, `unknown` M3.1a: also `tomorrow` and `now`; `mtd`, `qtd`, `ytd` run from the start of the period to now.
- [x] DATE-002 Month names, full and 3-letter (`january`, `jan` ...) M3.1a: the month of the current year (D-042).
- [x] DATE-003 Weekday names, full and 3-letter (`monday`, `mon` ...) M3.1a: the most recent such day, today included (D-042).
- [~] DATE-004 Relative keywords, exactly as in the built-in Search Syntax help (1.5.0.1424b): M3.1a: every form of the help and the hyphenated, `in-the-last-`, `hrs` and `yrs` spellings; meanings in D-042; ordinal suffixes only in day values (`dmday:25th`, M3.1c; VERIFY where else Everything reads them).
  - `<last|current|this|coming|next><year|month|week>` (`thisweek`, `lastmonth`)
  - `<last|coming|next><x><years|months|weeks|days|hours|minutes|mins|seconds|secs>` (`last2weeks`, `next3days`)
  - `past[x]<year[s]|month[s]|week[s]|day[s]|hour[s]|minute[s]|min[s]|second[s]|sec[s]>` (`pastweek`, `past3days`)
  - `<prev|previous>[x]<year[s]|month[s]|week[s]>` (`prevmonth`, `previous2weeks`)
  - Also in the parser's token table, not in the help: `tomorrow`, `now`, `qtd`, hyphenated prefixes `last-`, `past-`, `prev-`, `previous-`, `next-`, `coming-`, `this-`, `current-`, `in-the-last-`, unit spellings `hrs`, `yrs`, ordinal suffixes `st nd rd th` (VERIFY each against the reference copy)
- [x] DATE-005 Relative `N<unit>`: years, months, weeks, days, hours, minutes, seconds, meaning "within the last N" (`dm:7days`) M3.1a: from now minus N units to now.
- [x] DATE-006 `MM/YYYY` and `YYYY/MM` M3.1a.
- [x] DATE-007 `DD/MM/YYYY`, `YYYY/MM/DD`, `MM/DD/YYYY`, ordered by the user's locale M3.1a: `/`, `.` and `-` separators. M3.1c: the app reads the order from the Windows short date format and the week start from the locale (`gf_winapp::date_locale`, `SearchOptions::date_order`, `first_day_of_week`; D-042).
- [x] DATE-008 ISO 8601 extended `YYYY[-MM[-DD[Thh[:mm[:ss[.sss]]]]]]`, with `*` wildcards M3.1a: a space works like `T` (quoted). M3.1c: `*` for any field (`dm:2024-*-25`, `dm:*-12-25T10`) fixes the other fields as date parts; not with comparisons (D-044). Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [x] DATE-009 ISO 8601 basic `YYYYMMDD[Thh[mm[ss[.sss]]]]` M3.1a.
- [x] DATE-010 `YYMMDD`, `YYYY`, `YY` (current century) M3.1a: `YY` = 20YY.
- [x] DATE-011 Excel serial dates (10000 to 99999) M3.1a.
- [x] DATE-012 FILETIME (9 or more digits, or `0x` hex) M3.1a.
- [x] DATE-013 Ranges with `..` and comparisons (`dm:>2024`, `dm:2024-01..2024-03`) M3.1a.
- [x] DATE-014 Precision: a value covers its whole period (`dm:2024` = all of 2024) M3.1a: down to fractions of a second.
- [x] DATE-015 Date-part values: `day:25`, `day-of-week:monday`, `hour:>12`, `month:december`, `time:10am..2pm`, `time:17:30..18:30`, `year:2000..2010` M3.1c: as the values of `dmday:` ... (D-044). Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [~] DATE-016 Durations: unit form `[nh][nm][ns]` (`hours|hour|h`, `minutes|minute|mins|min|m`, `seconds|second|secs|sec|s`) M3.1c: the value parser (`query::value::parse_duration`, test `durations`); no duration property yet (`length:`, M3.1e).
- [~] DATE-017 Durations: clock form `[[[days:]hours:]minutes:]seconds[.ms]` M3.1c: parser (DATE-016).
- [~] DATE-018 Durations: ISO 8601 (`P[n]Y[n]M[n]DT[n]H[n]M[n]S`, `P[n]W`, `PYYYYMMDDThhmmss`, `P[YYYY]-[MM]-[DD]T[hh]:[mm]:[ss]`); unit form also accepts `d|day|days` M3.1c: parser (DATE-016); a year is 365 days, a month 30 (D-044).
- [~] DATE-019 Duration constants (for `length:` and other durations): `very-short` (under 1 minute), `short` (1 to 5 minutes), `medium` (5 to 30 minutes), `long` (30 to 60 minutes), `very-long` (over 60 minutes), `unknown` M3.1c: parser (DATE-016).

### 1.9 Attributes (P3)

- [x] ATTR-001 Letters: A archive, C compressed, D directory, E encrypted, H hidden, I not content indexed, L reparse point, M recall on data access, N normal, O offline, P pinned, R read-only, S system, T temporary, U unpinned, V integrity stream, X no scrub data M3.1a: letters in any case.
- [x] ATTR-002 Every listed letter must match (`attrib:RASH`) M3.1a: `!` in front negates; `attrib:` alone = any attribute set.
- [x] ATTR-003 Decimal or `0x` hex value (`attrib:0x200` = sparse) M3.1a: the value's bits must all be set.
- [x] ATTR-004 Aliases `attributes:`, `attrib:`, `attr:` M3.1a.

### 1.10 Search functions

Syntax `[modifier:]function:value`. Empty value = any non-zero or non-empty value.

**Authoritative catalog.** `Everything3.h` (ES 1.1.1.40) defines 418 built-in property IDs (0 to 417), each with a value type. `property_name_to_id_macro.h` maps 572 accepted names and aliases to those IDs. Phase 3 generates the engine's property table from these two files, so every property below, and any the website omits, gets a function, a column and a sort key. M3.1e: done in the engine (`props`, D-046): every name of the catalog is a function and every property an engine column; properties that are not gathered yet are unknown for every entry, and the catalog names of computed properties (`stem:`, `long-name:`, `parent-path:`, `folder-depth:`, the UTF-8 lengths, `sibling-count:` and its file and folder forms) work now. The lists below are the documented subset, kept for readability.
Functions marked † need the property system (Windows Property System, then built-in handlers, then `.metadata.efu`, then ADS; see IDX-060). Target: core functions P3, † functions P3 to P5.

**Dates**
- [x] FN-001 `date-modified:` (`dm:`) + parts `-date -day -day-of-week -hour -month -time -year` (`dmdate: dmday: dmdow: dmhour: dmmonth: dmtime: dmyear:`) M3.1a: `dm:`, `date-modified:`. M3.1c: the parts, long (`date-modified-year:`) and short, also `dmdayofweek:` (D-044). Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [x] FN-002 `date-created:` (`dc:`) + the same parts (`dcdate:` ... `dcyear:`) M3.1a: `dc:`, `date-created:`. M3.1c: the parts. The column is off by default, so without it every value is unknown.
- [x] FN-003 `date-accessed:` (`da:`) + the same parts (`dadate:` ... `dayear:`) M3.1a: as FN-002. M3.1c: the parts.
- [ ] FN-004 `date-changed:` (NTFS change time)
- [ ] FN-005 `date-recently-changed:` (`rc:`). Needs recent-changes indexing. M3.7d: the values exist (IDX-047) and sort; searching them needs the query to read values kept outside the store, which comes with FN-006 and FN-017
- [ ] FN-006 `date-run:` (1.4 `dr:`, VERIFY). Needs run history
- [ ] FN-007 `date-deleted:` (Recycle Bin items)
- [ ] FN-008 † `date-taken:`, `date-acquired:`, `date-encoded:` (`date-media-created:`), `date-released:`, `date-content-created:`, `date-printed:`, `date-saved:`, `date-received:`, `date-sent:`, `digital-signature-timestamp:`

**Size and counts**
- [x] FN-010 `size:` M3.1a: folder sizes for folders. Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [ ] FN-011 `size-on-disk:` M3.1e: a catalog function with size values, unknown until gathered (D-046, M3.7).
- [x] FN-012 `name-length:` (`namelen:`) M3.1b: the name in UTF-16 units; also `len:` (D-002). Tests `query::tests::fn_*`, `query_model`
- [x] FN-013 `full-path-length:` (`fullpathlen:`) M3.1b: UTF-16 units of the full path (`C:` has 2). Tests `query::tests::fn_*`, `query_model`
- [x] FN-014 `child-count:`, `child-file-count:`, `child-folder-count:` (1.4 `childcount:` ...) M3.1b: files have no count (D-043). Tests `query::tests::fn_*`, `query_model`
- [x] FN-015 `descendant-count:`, `descendant-file-count:`, `descendant-folder-count:` M3.1b (D-043). Tests `query::tests::fn_*`, `query_model`
- [x] FN-016 `parent-count:` (`depth:`, 1.4 `parents:`) M3.1b: 0 for a drive. Tests `query::tests::fn_*`, `query_model`
- [ ] FN-017 `run-count:` (1.4 `runcount:`)
- [ ] FN-018 `hard-link-count:`
- [ ] FN-019 `alternate-data-stream-count:` (`adscount:`)
- [ ] FN-020 † `rating:` (1 to 5)
- [ ] FN-021 † `container-file-count:` (archives)

**Names, paths and hierarchy**
- [x] FN-030 `name:` M3.1b: a text term on the name, also when the text has a `\`. Tests `query::tests::fn_*`, `query_model`
- [x] FN-031 `stem:` (files: name without extension; folders: full name) M3.1b: the name before the last `.`. Tests `query::tests::fn_*`, `query_model`
- [x] FN-032 `full-path:` M3.1b: a text term on the full path. Tests `query::tests::fn_*`, `query_model`
- [x] FN-033 `location:` (`loc:`). Parent path contains the text; the folder itself is excluded M3.1b. Tests `query::tests::fn_*`, `query_model`
- [x] FN-034 `parent:` (exact absolute parent path) M3.1b: a trailing `\` is ignored, so `parent:C:\` finds the drive's top level; wildcards allowed (D-043). Tests `query::tests::fn_*`, `query_model`
- [x] FN-035 `parent-name:` M3.1b: the parent's whole name (D-043). M3.2c: a part of the name, as in Everything. Tests `query::tests::fn_*`, `query_model`
- [x] FN-036 `ancestor:` (absolute path, any depth), `ancestor-name:` M3.1b (D-043). M3.2c: `ancestor-name:` matches a part of the name. Tests `query::tests::fn_*`, `query_model`
- [x] FN-037 `root:` = items with no parent folder (built-in help) M3.1b: the drives; the value is ignored. Tests `query::tests::fn_*`, `query_model`
- [x] FN-038 `child:`, `child-file:`, `child-folder:` (direct children match) M3.1b: `child:` alone = folders with children (D-043). M3.2c: a part of the child's name, as in Everything. Tests `query::tests::fn_*`, `query_model`
- [x] FN-039 `descendant:`, `descendant-file:`, `descendant-folder:` (any depth) M3.1b (D-043). M3.2c: a part of the name. Tests `query::tests::fn_*`, `query_model`
- [x] FN-040 `sibling:`, `sibling-file:`, `sibling-folder:` (supports `$stem:` and wildcards) M3.1b: wildcards and whole names, the entry itself excluded. M3.1e: `$stem:` and the other `$property:` references, expanded per entry as literal text; literal expansions are looked up by hash (D-046). M3.2c: the reference build finds nothing for these; Glass Finder keeps them (D-049). Tests `query::tests::fn_*`, `props::tests::stem_substitution_in_sibling`, `query_model`
- [x] FN-041 `empty:` (empty folders, from the index) M3.1b: folders without live children. Tests `query::tests::fn_*`, `query_model`
- [x] FN-042 `ext:` (`;` list; leading `.`, `*` and `*.` are stripped; wildcards allowed; `ext:` alone = no extension) M3.1a: folders have no extension; `.gitignore` has `gitignore` (D-041). With `case:`, `diacritics:` and `no-wildcards:`. Tests `query::value::tests::*`, `query::function_tests::*`, `query_model`
- [x] FN-043 `extension:` (single value) M3.1a.
- [ ] FN-044 `type:` (registry type name; slow)
- [ ] FN-045 † `kind:` (multi-value), `perceived-type:`
- [x] FN-046 `file-id:` (`frn:`; decimal or `0x` hex), `parent-file-id:` (`parentfrn:`) M3.1b: the 64-bit reference (sequence number in the top 16 bits, D-043); unknown outside NTFS indexes. Tests `query::tests::fn_*`, `query_model`
- [ ] FN-047 `filelist:`, `filelist-filename:`, `filelist-full-path:` (`;` lists, wildcards)
- [ ] FN-048 `shortcut-target:` (.lnk), `url:` (.url)
- [ ] FN-049 `exists:`, `file-exists:`, `folder-exists:` (with `$1:` substitution)
- [~] FN-050 1.4 `fsi:` (file system index, VERIFY), `len:` (see D-002) M3.1b: `len:` = name length; `fsi:` open.
- [ ] FN-051 `hard-link-filenames:` (`hardlink-filename:`), `alternate-data-stream-names:` (`adsnames:`, `adsname:`)

**Attributes and status**
- [~] FN-060 `attributes:` (`attrib:`, `attr:`) M3.1a: on the indexed attributes column (off by default, as in Everything). Everything reads attributes from disk when the column is not indexed; Glass Finder treats them as unknown until property gathering (M3.7).
- [ ] FN-061 `online:`, `offline:`, † `offline-availability:`, † `offline-status:`, † `status:` (sync state)
- [ ] FN-062 † `owner:`, † `shared-with:`, † `computer:`, `volume-label:`
- [ ] FN-063 `network-index-host:` (only meaningful with network indexes, see N/A-06)

**Content and hashes** (slow; always evaluated last)
- [ ] FN-070 `content:` (plain text plus IFilters)
- [ ] FN-071 Encoding-forced variants `ansicontent:`, `utf8content:`, `utf16content:`, `utf16becontent:` (all four names are still in the 1.5.0.1424b keyword table)
- [ ] FN-072 `content-type:` (from the extension), `file-signature:` (from the file header)
- [ ] FN-073 `character-encoding:` (ANSI, UTF-8, UTF-16 (BE), UTF-16 (LE))
- [ ] FN-074 `crc32:` (`crc:`), `crc64:`, `md5:`, `sha1:`, `sha256:` (also SHA384 and SHA512 from `.metadata.efu`)
- [ ] FN-075 `system-index:` (`si:`, Windows Search AQS). See N/A-09

**Duplicates and distinct**
- [ ] FN-080 `dupe:` (by name by default; `dupe:size;sha256` style property lists)
- [ ] FN-081 `dupe-count:`, `dupe-min:`, `dupe-max:`
- [ ] FN-082 `dupe-from:` (folder, including subfolders; wildcards)
- [ ] FN-083 `distinct:` (`distinct:path;ext`), `distinct-sort:`, `unique:`
- [ ] FN-084 1.4 forms as aliases: `sizedupe:`, `dmdupe:`, `attribdupe:` (still in the 1.5 keyword table); `dcdupe:`, `dadupe:` (VERIFY); `namepartdupe:` (absent from 1.5, keep for 1.4 parity)

**Regex captures and substitution**
- [ ] FN-090 `regular-expression-match0:` to `9:` (`regmatch0:` to `regmatch9:`)
- [~] FN-091 `$0:` to `$9:` capture substitution; `$property-name:` substitution per item M3.1e: `$property:` in `sibling:` values (FN-040); `$0:` to `$9:` and substitution in other functions open.

**Audio** †
- [ ] FN-100 `album:`, `album-artist:`, `artist:` (multi), `composer:`, `conductor:`, `genre:`, `mood:`, `period:`, `subtitle:`, `title:`, `year:`, `track:`, `part-of-set:`, `part-of-a-compilation:` (boolean), `initial-key:`, `beats-per-minute:` (`bpm:`)
- [ ] FN-101 `length:` (`duration:`), `audio-bitrate:`, `total-bitrate:`, `audio-bits-per-sample:`, `audio-channels:`, `audio-format:`, `audio-sample-rate:`, `audio-track-count:` M3.1e: `length:` and `duration:` read durations (`length:>3m`), unknown until gathered (D-046).
- [ ] FN-102 `encoded-by:`, `protected:` (DRM, boolean), `publisher:`, `producer:`, `software:`, `parental-rating:`, `parental-rating-reason:`, `copyright:`, `comment:`, `description:`, `authors:` (`author:`, multi), `tags:` (`tag:`)
- [ ] FN-103 1.4 `bitrate:` alias (VERIFY)

**Video** †
- [ ] FN-110 `width:` (`wide:`), `height:` (`high:`), `dimensions:` (`WIDTHxHEIGHT`), `aspect-ratio:`, `frame-count:`, `frame-rate:` (`fps:`)
- [ ] FN-111 `video-bitrate:`, `video-format:`, `video-track-count:`, `subtitle-track-count:`, `director:` (multi), `writer:` (multi), plus the audio properties above

**Image** †
- [ ] FN-120 `bit-depth:` (`bpp:`, 1.4 `bitdepth:`), `orientation:`, `horizontal-resolution:`, `vertical-resolution:`
- [ ] FN-121 `camera-maker:` (`cameramake:`), `camera-model:`, `lens-model:`, `aperture:`, `f-stop:`, `max-aperture:`, `focal-length:`, `35mm-focal-length:`
- [ ] FN-122 `exposure-bias:`, `exposure-program:`, `exposure-time:`, `iso-speed:`, `flash-mode:`, `metering-mode:`, `white-balance:`, `light-source:`
- [ ] FN-123 `saturation:`, `contrast:`, `brightness:`, `exif-version:`, `latitude:`, `longitude:`, `altitude:`, `people:`, `subject:`, `subject-distance:`

**Document** †
- [ ] FN-130 `page-count:`, `word-count:`, `line-count:`, `slide-count:`, `total-editing-time:`
- [ ] FN-131 `last-author:`, `category:`, `company:`, `content-status:`, `document-content-type:`

**Email** †
- [ ] FN-140 `from:`, `to:`, `subject:`, `date-received:`, `date-sent:`

**Executable** †
- [ ] FN-150 `version:`, `product-name:`, `product-version:`, `company:`, `language:`, `trademarks:` (`trademark:`)
- [ ] FN-151 `digital-signature-name:`, `digital-signature-timestamp:`
- [ ] FN-152 `is-running:` (no value)

**Archives** †
- [ ] FN-160 `container-filenames:`

**Sort and result control**
- [ ] FN-170 `sort:` (any property; `-ascending` / `-descending` suffix; quotes for names with spaces), `sort-ascending:`, `sort-descending:`
- [ ] FN-171 `sort-mix:` / `no-sort-mix:` (mix files and folders)
- [ ] FN-172 `folders-first:` / `no-folders-first:`, `folders-first-ascending:`, `folders-first-descending:`
- [ ] FN-173 `count:` (limit results)
- [ ] FN-174 `max-threads:` (0 = one per CPU)

**UI overrides** (apply only while the search is active) **1.5**
- [ ] FN-180 `details:`, `thumbnails:` (optional size)
- [ ] FN-181 `columns:` (`;` list or JSON), `add-columns:` (`addcol:`, `addcolumn:`; optional `:index`), `remove-columns:` (`remove-column:`)
- [ ] FN-182 `layout:`, `add-layout:`, `remove-layout:` (items: preview, folders, filters, filterbar, menu, fullscreen-menu, statusbar, header)
- [ ] FN-183 `preview:` / `no-preview:`, `folders-sidebar:`, `filters-sidebar:`, `bookmarks-sidebar:` (and `no-` forms)
- [ ] FN-184 `on-top:` / `no-on-top:`, `alternate-row-color:` / `no-alternate-row-color:`

**Not in the Everything docs** (requested in the brief, kept out of parity)
- [ ] FN-190 GF `top:` (alias of `count:`), GF `isdupe:`, GF `tag:` for Glass Finder tags. Note that `tag:` is already an Everything alias of `tags:` (Windows tags property). See D-014

### 1.11 Macros and filters (P3)

- [x] FLT-001 Default filters: Everything, Audio, Compressed, Document, Executable, Folder, Image (1.4 name: Picture), Video M3.3: `lists::Filters::defaults`, with the macros of FLT-002; a `Filters.csv` with the 1.4 resource names (`EVERYTHING`, `PICTURE`, ...) reads as these. Tests `lists::tests::default_filters_are_everythings`, `lists::tests::filters_round_trip_and_read_everything_14`
- [x] FLT-002 Default macros: `audio:`, `zip:`, `doc:`, `exe:`, `image:` (1.4 `pic:`, kept as an alias), `video:`. Folder filter = `folder:` M3.1d: the six macros are built in (`audio:` ... `video:`, `pic:` too), with a value they AND it (`audio:song`). M3.3: a filter's, a bookmark's or a `Macros.csv` macro of the same name overrides them (D-051). Tests `query::modifier_tests::*`, `query_model`, `lists::tests::macros_from_the_lists_search_like_their_filters`
- [x] FLT-003 Default filter search text, exactly as built into 1.5.0.1424b: M3.1d: the macros use these lists verbatim (`query::parse::macro_extensions`). Tests `query::modifier_tests::*`, `query_model`
  - Audio: `ext:aac;ac3;adt;adts;aif;aifc;aiff;amr;ape;au;cda;dts;ec3;fla;flac;lpcm;m1a;m2a;m3u;m3u8;m4a;m4b;m4p;mid;midi;mka;mp2;mp3;mpa;mpc;oga;ogg;opus;ra;rmi;snd;wav;wax;weba;wma`
  - Compressed: `ext:7z;ace;arj;bz2;cab;gz;gzip;jar;r00;r01;r02;r03;r04;r05;r06;r07;r08;r09;r10;r11;r12;r13;r14;r15;r16;r17;r18;r19;r20;r21;r22;r23;r24;r25;r26;r27;r28;r29;rar;tar;tgz;z;zip`
  - Document: `ext:asm;c;cc;chm;cpp;cs;css;csv;cxx;doc;docm;docx;dot;dotm;dotx;efu;epub;h;hpp;htm;html;hxx;ini;java;js;json;lua;md;mht;mhtml;mobi;odp;ods;odt;ofd;pdf;php;pl;potm;potx;ppam;pps;ppsm;ppsx;ppt;pptm;pptx;ps1xml;pssc;pub;py;rtf;sldm;sldx;sql;tsv;txt;vb;vsd;wpd;wps;wri;xlam;xls;xlsb;xlsm;xlsx;xltm;xltx;xml;xsl`
  - Executable: `ext:bat;cmd;exe;msi;msp;msu;ps1;scr;vbs`
  - Image: `ext:ani;apng;avif;avifs;bmp;bpg;cur;dds;gif;heic;heics;heif;heifs;hif;ico;jfi;jfif;jif;jpe;jpeg;jpg;jxl;jxr;pcx;png;psb;psd;svg;tga;tif;tiff;wdp;webp;wmf`
  - Video: `ext:3g2;3gp;3gp2;3gpp;amv;asf;asx;avi;bdmv;bik;d2v;divx;drc;dsa;dsm;dss;dsv;evo;f4v;flc;fli;flic;flv;hdmov;ifo;ivf;m1v;m2p;m2t;m2ts;m2v;m4v;mkv;mod;mov;mp2v;mp4;mp4v;mpe;mpeg;mpg;mpls;mpv2;mpv4;mts;ogm;ogv;ogx;pss;pva;qt;ram;ratdvd;rm;rmm;rmvb;roq;rpm;smil;smk;swf;tod;tp;tpr;ts;tts;uvu;vob;vp6;webm;wm;wmp;wmv;wmx;wvx`
  - Folder: `folder:`. Everything: no filter
- [x] FLT-004 Filter fields: name, search text, macro, keyboard shortcut, match case, whole word, path, diacritics, regex (plus prefix, suffix, punctuation and white-space **1.5**) (VERIFY, the filters page is 404) M3.3: all of them (`lists::Filter`, `MatchFlags`); the column names are read from the 1.5 binary (D-050). The match flags apply to the filter's own text only. Tests `lists::tests::*`, `userapi::tests::filters_macros_and_regex_in_searches`
- [x] FLT-005 Organize Filters dialog (Ctrl+Shift+F): add, edit, remove, reorder, restore defaults M3.3: `ui/src/components/Dialogs.tsx` (`OrganizeFilters`); an empty list saved restores the defaults. Test `userapi::tests::filters_macros_and_regex_in_searches`
- [~] FLT-006 Filter is applied without changing the search box text. It combines with the search by OR unless `and-filter:` is used M3.3: applied without changing the text, ANDed with the search (`Query::filtered`, D-051); an empty search with a filter lists the filter's matches. The OR and `and-filter:` part could not be confirmed (VERIFY: no such string in the 1.5 binary). Tests `lists::tests::a_filter_restricts_the_search_and_is_not_highlighted`, `userapi::tests::filters_macros_and_regex_in_searches`
- [x] FLT-007 Search menu > Add to filters... M3.3: the current search and its match settings become a new filter (`actions.addSearchAsFilter`)
- [~] FLT-008 Filter bar, filters sidebar, filter dropdown **1.5** M3.3: the dropdown right of the search box and the filters in the Search menu; the bar and the sidebar wait for M3.4 (layout)
- [x] FLT-009 Macros combine (`audio:|video:`) M3.1d: macros are function terms, so they combine like any term. Tests `query::modifier_tests::*`, `query_model`
- [x] FLT-010 Status bar shows the active filter. Double-click it to clear M3.3: `StatusBar.tsx` (`Indicators`)
- [x] FLT-011 Saved to `Filters.csv` M3.3: in `%APPDATA%\GlassFinder` (D-050). Tests `lists::tests::filters_round_trip_and_read_everything_14`, `userdata::tests::lists_are_saved_and_loaded_again`

### 1.12 Regex (P3)

- [~] RX-001 Perl-compatible syntax (implementation: `regex` crate, falling back to `fancy-regex` for look-around and back-references; differences recorded here as found). M1.3: `regex` crate only (no look-around or back-references yet); an invalid pattern is literal text (D-026)
- [x] RX-002 Global toggle: whole search is one regex, normal syntax off M3.3: `SearchOptions::regex`, the same as `regex*:` before the text; Ctrl+R, the Search menu and the `.*` button. The oracle's regex rows now use it. Tests `lists::tests::global_regex_toggle_makes_the_text_one_regex`, `oracle`, `query_model`
- [x] RX-003 `regex:` per term; `regex*:` makes the rest literal; patterns with spaces need quotes. M1.3: `regex:` per term and `regex*:` done; the global toggle is RX-002 (M3.3)
- [x] RX-004 Matches the name by default, the full path when Match Path is on or the pattern contains `\\` (VERIFY). M1.3: rule as written (D-032). Test `query::tests::path_terms`
- [x] RX-005 `case:` applies (`case:regex:content:^FOO`). M1.3 for names and paths (`case:regex:^Song`); `content:` comes later. Test `query::tests::match_options_and_modifiers`
- [ ] RX-006 `regex:content:` matches file contents
- [x] RX-007 Flags `dot-all:`, `global:`, `multi-line:`, `ungreedy:`, `no-fast-regex:` M3.1d: see MOD-039. Tests `query::modifier_tests::regex_flags`
- [ ] RX-008 Captures feed `regmatch0..9` columns and `$0:..$9:` substitution

### 1.13 Bookmarks (P3) (VERIFY, the bookmarks page is 404)

- [~] BM-001 Bookmark = search text plus remembered settings: case, whole word, path, diacritics, regex, sort, view, filter, index (each controlled by `bookmark_remember_*`) M3.3: search, the nine match settings, filter, sort and order; columns Glass Finder does not use yet (view, index, file list, host, columns) are kept as they were read (D-050). The `bookmark_remember_*` settings wait for M3.6. Tests `lists::tests::bookmarks_round_trip_and_keep_unknown_columns`, `userapi::tests::bookmarks_keep_unknown_columns_and_sort_names`
- [x] BM-002 Add to Bookmarks (Ctrl+D), Organize Bookmarks (Ctrl+Shift+B), the Bookmarks menu M3.3: `Dialogs.tsx`, `MenuBar.tsx` (folders as headings)
- [x] BM-003 A bookmark can have a macro keyword and a keyboard shortcut M3.3: the macro searches the bookmark's text (D-051); the shortcut applies the bookmark. Tests `userapi::tests::bookmarks_keep_unknown_columns_and_sort_names`, `ui/src/keys.test.ts`
- [ ] BM-004 Bookmarks sidebar **1.5**
- [ ] BM-005 `-bookmark <name>` on the command line

### 1.14 Search history and run history (P3)

- [x] HIST-001 Search history: off by default; a search is recorded on Enter or when an action is taken on a result M3.3: `search_history_enabled` (default 0). Test `userapi::tests::search_history_needs_the_setting`
- [x] HIST-002 Keep for N days or forever; "Clear Now" M3.3: `search_history_keep_forever`, `search_history_days_to_keep` (pruned when a search is recorded); History options dialog, Clear Now in the history window. Test `lists::tests::search_history_records_prunes_and_suggests`
- [x] HIST-003 Suggestions: Ctrl+Space; "Always show search suggestions" option; dropdown with Alt+Up / Alt+Down M3.3: entries that start with the typed text first, then the ones that contain it, most recent first (`SearchHistory::suggestions`, `search_history_suggestion_max` 8). Test `userapi::tests::search_history_needs_the_setting`
- [~] HIST-004 Show all history (Ctrl+H / Ctrl+Shift+H), sorted by search, count or date M3.3: Ctrl+H opens the window, sorted by search, count or date; Ctrl+Shift+H is not bound yet (its meaning is not documented, VERIFY)
- [x] HIST-005 Stored in `Search History.csv` M3.3: Everything's columns `Search,Search Count,Last Search Date` (FILETIME). Test `userdata::tests::lists_are_saved_and_loaded_again`
- [x] HIST-006 Run history: each open increments the run count and sets the date run. Stored in `Run History.csv` M3.3: `run_history_enabled` (default 1); rows carry `runCount` and `dateRun`; columns `Filename,Run Count,Last Run Date`. The columns in the results list and `runcount:` / `daterun:` come with M3.4. Tests `userapi::tests::run_history_marks_rows_and_picks_the_top_one`, `lists::tests::run_history_finds_its_entries`
- [x] HIST-007 "Set Run Count..." on the context menu. Keep N days or forever. Clear Now M3.3: 0 removes the record. Test `userapi::tests::run_history_marks_rows_and_picks_the_top_one`
- [x] HIST-008 Enter in the search box focuses the result with the highest run count M3.3: `Core::top_run_row` (ties: the more recently run, then the higher row); the first row when nothing was run. Test `userapi::tests::run_history_marks_rows_and_picks_the_top_one`
- [x] HIST-009 Navigation history: Back (Alt+Left, mouse back), Forward (Alt+Right), Home (Alt+Home) M3.3: a typed search is recorded after 0.8 s without typing, any other change at once (`ui/src/nav.ts`). Test `ui/src/nav.test.ts`
- [ ] HIST-010 Session store: restore previous session, recently closed tabs and windows (24 each), save delay 15 s **1.5**

### 1.15 Highlighting (P3)

- [x] HL-001 Highlight matched text in name and path columns (default on). M1.4: engine `results::Highlighter` and the results list (bold); name terms mark the name, path terms both columns; every occurrence of each term's literal text outside a NOT (D-039). M3.3: `highlight_search_terms` turns it off; a filter's terms are not highlighted. Tests `results::highlight::tests::*`, `results::tests::rows_carry_path_size_date_and_highlights`
- [~] HL-002 "Highlight filename only" option; max highlight length 4096; max OR paths 65536 M3.3: `highlight_filename_only` and the 4096 limit (`MAX_HIGHLIGHT`); the OR-path limit has nothing to limit yet (Glass Finder highlights the literal text of every path term). Tests `results::highlight::tests::filename_only_keeps_path_terms_out_of_the_path_column`, `marks_stop_at_the_maximum_length`
- [x] HL-003 `no-highlight:` per term M3.1d: also as a global or on a group. Tests `query::modifier_tests::highlighting`
- [~] HL-004 Highlighting for regex matches and text functions. M1.4: regex matches; M3.3: `stem:` marks the name; the other text functions wait for their columns (M3.4). Tests `results::highlight::tests::regex_matches_are_marked`, `stem_terms_mark_the_name`
- [~] HL-005 IPC and SDK highlighted fields use `*text*` markup, with `**` for a literal `*` M3.3: `results::markup`; used by IPC in M3.9. Test `results::highlight::tests::markup_stars_ranges_and_doubles_literal_stars`

### 1.16 Multi-value properties

- [ ] MS-001 Multi-value properties (artist, authors, tags, ADS names ...) display as `;` lists and match if any value matches
- [ ] MS-002 `all-strings:` requires every value to match; `no-multi-string:` matches the joined string; `whole:` matches a single value exactly

---

## 2. Indexing

### 2.1 NTFS and ReFS volumes (P1)

- [ ] IDX-001 Read the MFT directly for the initial index
- [ ] IDX-002 Follow the USN change journal for live updates; handle journal wrap, journal re-creation and deletion
- [~] IDX-003 Auto-include new fixed volumes (NTFS default on), removable volumes (default off) M3.7a: `auto_include_fixed_volumes` (on) and `auto_include_removable_volumes` (off) decide at each indexing run (start, a changed setting, Rebuild); a volume that appears while Glass Finder runs joins at the next run (no device notifications yet)
- [~] IDX-004 Auto-remove offline volumes (NTFS default on) M3.7a: a volume that is not there is not indexed at the next run, so its entries leave the index (no setting; Everything's `auto_remove_offline_*` keys are not read)
- [ ] IDX-005 Detect moved volumes (drive letter changed; `auto_move_ntfs_volumes` default on)
- [~] IDX-006 Per volume: include in database, include only (`;` folder list), monitor changes (default on) M3.7a: include or leave out per drive (`ntfs_volume_paths` with `ntfs_volume_includes`, D-056). M3.7b: monitor changes per crawled drive (`*_volume_monitors`, on), from the drive table's Monitor column; NTFS drives the service serves follow their journal instead (D-057); include only per volume comes later
- [ ] IDX-007 Per volume: enable USN journal; maximum size (typical 32768 KB); allocation delta (typical 8192 KB; ReFS always 0)
- [ ] IDX-008 "Load recent changes from USN journal" (default off)
- [ ] IDX-009 Hard links indexed under every name. Deleted hard links need a rebuild (same limitation as Everything)
- [ ] IDX-010 Folder junctions are not followed on NTFS. Reparse loops are never followed
- [ ] IDX-011 Mount points (`find_mount_points_on_removable_volumes`, `scan_volume_drive_letters`)
- [~] IDX-012 ReFS options mirror NTFS (auto-include defaults off for ReFS) M3.7a: `auto_include_fixed_refs_volumes` and `auto_include_removable_refs_volumes` (both off) and a choice per drive; ReFS volumes are crawled (the service reads NTFS only)
- [ ] IDX-013 `-create-usn-journal <vol> <max> <delta>`, `-delete-usn-journal <vol>`

### 2.2 FAT, exFAT and network drives (P1 crawler, P3 options)

- [~] IDX-020 FAT/FAT32/exFAT: auto-include fixed or removable, auto-remove offline (all default off) **1.5** M3.7a: `auto_include_fixed_fat_volumes` and `auto_include_removable_fat_volumes` (both off) and a choice per drive; FAT, FAT32 and exFAT volumes are crawled at each run; auto-remove as IDX-004
- [~] IDX-021 Include only, monitor changes with `ReadDirectoryChangesW` (default on), buffer size (default 64 KB), rescan on full buffer (default off) M3.7b: monitored folder indexes, file lists and crawled drives are watched with `ReadDirectoryChangesW` (overlapped, 64 KB buffer); a change reads the source again after a second of quiet and at least four times its last read's duration. A full buffer always reads it again (D-057); include only, the buffer size and its option come later
- [~] IDX-022 Rescan schedule: every day at a time (default 03:00), every N hours or minutes, or never. A missed rescan runs at the next start M3.7b: per folder index: never, every day at a time (default 03:00) or every N minutes or hours (`folder_update_types`, `_ats`, `_intervals`, `_interval_types`, D-057); a missed rescan is covered because every start reads the folder indexes again. Schedules for crawled drives come later
- [~] IDX-023 Rescan Now (per volume) and Rescan All Now M3.7b: Rescan Now per folder index (Options > Folders) and Rescan All Now (Indexes and File Lists pages) read the sources again in place; without a live index, or for a served NTFS drive, they index again. A Rescan menu entry comes with MENU-007 M3.7d: Rescan All Now is also in the Index menu
- [~] IDX-024 Network drives: auto-include mapped drives, auto-remove, buffer max 64 KB **1.5** M3.7a: `auto_include_remote_volumes` (off) includes mapped network drives, crawled at each run (their file system is not asked, so a disconnected drive does not hold up the list)
- [ ] IDX-025 Fast rescan: only rescan folders whose date modified changed (needs date modified indexing; default off)
- [ ] IDX-026 Mapped drives are not visible to an elevated process: handle and explain this

### 2.3 Folder indexes (P1 crawler, P3 options) **1.5**

- [~] IDX-030 Add a folder (local, UNC share, mapped drive, cloud folder); Add Custom (virtual paths); Remove M3.7a: Options > Folders adds a folder (the folder picker, a typed path, a UNC path) and removes one; each becomes a root named by its full path (D-056); Add Custom comes later
- [~] IDX-031 Per folder: index subfolders (default on), monitor changes (default on), buffer size, rescan on full buffer, fast rescan (NTFS only), schedule M3.7a: index subfolders (`folder_subfolders`, on; off keeps the first level). M3.7b: monitor changes (`folder_monitor_changes`, on) and the schedule; buffer size, rescan on full buffer and fast rescan come later
- [x] IDX-032 Works without admin or the service M3.7a: folder indexes are crawled by the app itself, without the service or administrator rights
- [x] IDX-033 `folder_update_rescan_asap` (run a missed rescan at startup) M3.7b: every start reads the folder indexes and file lists again, so a missed rescan never waits (D-057)

### 2.4 File lists (P3)

- [x] EFU-001 EFU read: UTF-8 (BOM optional), CSV, header line required, `Filename` column required. M1.2: `gf_engine::efu::read_efu`; tests `efu::tests::header_is_required`, `optional_unknown_and_repeated_columns`, `efu::csv::tests::*`
- [~] EFU-002 Optional columns: `Size`, `Date Modified`, `Date Created`, `Attributes` (plus property columns in 1.5). M1.2: the four columns (and `Date Accessed`) are read; other columns are ignored and listed in the report. Property columns wait for the property system (P5). Tests `voidtools_example`, `optional_unknown_and_repeated_columns`
- [~] EFU-003 Filenames: absolute; relative to the EFU folder; `.` and `..`; a leading `\` = root of the list; a trailing `\` or `/` = folder; URLs allowed. M1.2: absolute (drive and UNC), relative to a given base folder, `.` and `..`, leading `\` (D-022), trailing separator, plus the directory attribute; missing parents become reconstructed folders. Not done: URLs (split on `/` like paths, no URL root). Tests `relative_dot_and_root_relative_names`, `folders_by_trailing_separator_or_attribute`, `read::tests::path_forms`
- [x] EFU-004 Dates as FILETIME or ISO 8601. Attributes in decimal or `0x` hex. M1.2; ISO 8601 without an offset is UTC (D-020). Tests `efu::date::tests::*`, `read::tests::attribute_and_number_cells`
- [x] EFU-005 CSV quoting: values with `,` or `"` are quoted; `""` inside quotes. A repeated column or filename: the last one wins. M1.2; filenames compared case-insensitively (D-022). Tests `quoting_commas_and_non_ascii`, `duplicates_last_wins_case_insensitively`, `optional_unknown_and_repeated_columns`
- [x] EFU-006 EFU write (export): same format, round-trips. M1.2: `gf_engine::efu::write_efu`, es.exe's format (D-021). Tests `writes_es_export_format`, `reconstructed_folders_are_not_written_and_round_trip`, `synth_roundtrip::round_trip_50k` (and `round_trip_1m`, ignored: byte-identical output and identical store for the 1M synthetic tree)
- [ ] EFU-007 Other inputs: TXT (one path per line), CSV, Everything `.db` / `.backup.db` (not planned for `.db`; see N/A-07)
- [~] EFU-008 Open file list (Ctrl+O, double-click an `.efu`), Close file list (or double-click its name in the status bar), status bar shows the list name M3.7c: File > Open File List (Ctrl+O) searches the list in place of the index until File > Close File List or a double-click on the list's name in the status bar (D-058). Double-clicking an `.efu` in Explorer comes with the file association (M3.11)
- [x] EFU-009 Options > File Lists: include lists in the index; monitor changes (default on) M3.7a: Options > File Lists adds and removes lists (`filelists`); their entries join the index at each run, next to the volumes (an entry in a list and on a volume shows twice, as in Everything). M3.7b: a changed list is read again (`filelist_monitor_changes`, on)
- [~] EFU-010 File List Editor: new, open, save, import (merge), remove duplicates, update (rescan, drop missing), export (CSV, EFU, M3U, M3U8, TXT, TSV) M3.7c: File > File List Editor: New, Open, Save, Save As, Import (adds another list's rows), Add File, Add Folder (with everything below it), Remove, Remove Duplicates (the last row of a path kept), Update (sizes, dates and attributes read again, rows no longer there dropped), Export (EFU, CSV, TSV, TXT, M3U, M3U8), Search This List (D-058)
- [ ] EFU-011 `-create-file-list <out.efu> <paths>` with include-only/exclude folder and file filters, `-no-subfolders`, `-no-folders`, `-no-files` (filters **1.5**)
- [ ] EFU-012 File list behaviour keys: `filelist_hide_reconstructed_folders`, `filelist_fast_*_sort`, `filelist_index_folder_size`, `filelist_icons`, `filelist_thumbnails`, `filelist_properties`, `filelist_preview`, `filelist_context_menu`
- [ ] EFU-013 `.metadata.efu` sidecar files supply property values (Rating, Tags, Comment, hashes, media properties); looked up from the item's folder up to the root; take priority over the Windows Property System; F5 refreshes, Ctrl+F5 refreshes indexed values **1.5**

### 2.5 Exclusions (P3)

- [x] EXC-001 Exclude hidden files and folders; exclude system files and folders M3.7a: `exclude_hidden_files_and_folders` and `exclude_system_files_and_folders` (both off); a left-out folder takes its contents with it; the attributes are read for this even when the attributes column is off
- [x] EXC-002 Exclude folders: paths and filters, including `regex:` filters M3.7a: `exclude_folders`: paths, `*` `?` filters and `regex:` filters; a filter with `\` is matched against the full path, one without against the name (D-056); `include_only_folders` keeps only those folders (and their parents)
- [x] EXC-003 Include only files (`;` wildcard list, `regex:` allowed); exclude files (`;` list) M3.7a: `include_only_files` and `exclude_files` (`;` lists of wildcards or `regex:`); the same rules apply to journal changes, so a new excluded file stays out
- [~] EXC-004 Changing exclusions triggers a quick reindex M3.7a: changing an exclusion (or any index setting) indexes again at once; a quick reindex that keeps unaffected volumes comes with IDX-051
- [ ] EXC-005 Result omissions: hide results without reindexing (VERIFY, page not read) **1.5**

### 2.6 Index contents and fast sorts (P1 engine, P3 options)

Name and path are always indexed and always fast-sorted.

- [~] IDX-040 Index file size (default on; +8 bytes per file) and fast size sort M3.7a: `index_size` (on) in Options > Indexes; fast sorts are always built (D-019)
- [ ] IDX-041 Index folder size (+8 bytes per folder; excludes excluded files)
- [~] IDX-042 Index date created, date modified (default on), date accessed (+8 bytes each) and their fast sorts M3.7a: `index_date_modified` (on), `index_date_created` and `index_date_accessed` (off) in Options > Indexes
- [~] IDX-043 Index attributes (+4 bytes) and fast attributes sort M3.7a: `index_attributes` (off) in Options > Indexes
- [ ] IDX-044 Fast extension sort
- [ ] IDX-045 Run count, date run and date recently changed are always fast-sorted
- [ ] IDX-046 Fast sorts for Home defaults: only fast sorts are restored from the last value
- [~] IDX-047 Index recent changes (separate database) **1.5** M3.7d: `index_recent_changes` (on): each create, rename, move or change the live updates apply sets the item's Date Recently Changed, shown and sorted as a column (D-059). Kept in memory for the running index, not saved, and not set by rereads of folder indexes and lists
- [~] IDX-048 Index journal: log of changes, max size in KB, Index > Index Journal viewer **1.5** M3.7d: `journal` (on) logs each change the live updates apply (File or Folder Create, Delete, Rename, Move, Modify, with the path) up to `journal_max_size` KB (1024); Index > Index Journal shows it newest first with an action filter, a search box, Open Path, Copy Full Path, Export (CSV) and Clear (D-059). In memory only; the source date changed column and the log file come later
- [x] IDX-049 Pause updates / Update indexes (Index menu; monitoring continues while paused) M3.7d: Index > Pause Updates (`monitor_pause`, saved): changes are still applied, only the results stop changing; Index > Update Indexes publishes them once; the status bar says when updates are paused
- [~] IDX-050 Force rebuild (Options > Indexes, `-reindex`) M3.6: Force Rebuild in Options > Indexes; `-reindex` comes with M3.8
- [ ] IDX-051 Quick reindex: reuse existing indexes when volumes, folders, properties or exclusions change

### 2.7 Property indexing (P5) **1.5**

- [ ] IDX-060 Property sources in priority order: user values, `.metadata.efu`, alternate data streams, Windows Property System, Summary Information, built-in handlers
- [ ] IDX-061 Options > Properties: add a property; include folders and files; include-only and exclude folders; include-only and exclude file filters; exclude not-content-indexed; exclude recall-on-data-access (no cloud downloads); maximum size (0 = no limit); fast sort
- [ ] IDX-062 Background gathering with a progress bar; right-click the bar to pause or resume
- [ ] IDX-063 Unindexed properties are gathered on demand for visible rows (Ctrl+E reads them for the selection)

### 2.8 Database (P1)

- [ ] DB-001 Index kept in memory; saved daily and on exit; plus a backup copy (`.backup.db` equivalent)
- [ ] DB-002 Default location `%LOCALAPPDATA%\<App>`; Browse to change; next to the exe when portable
- [ ] DB-003 Multi-user filename `<name>.<Computer>.<User>.db`
- [ ] DB-004 Optional compression of the database (`db_compress`)
- [ ] DB-005 `-db <file>`, `-read-only`, `-no-db`, `-load-delay <ms>`, `-local`, `-save-db`, `-save-db-now`

### 2.9 Service and elevation (P1 skeleton, P3 options)

- [ ] SVC-001 Elevated service gives NTFS indexing and monitoring to a standard user; it only provides filenames (cannot read or change files)
- [ ] SVC-002 Installed by default; starts on install and at boot; the app starts it when needed **1.5**
- [ ] SVC-003 Named pipe, default name per instance; access controlled by a security descriptor (`ipc_pipe_security_descriptor`)
- [ ] SVC-004 Only the signed client may talk to the service (Glass Finder: verify the client binary signature, or the client hash in development builds)
- [ ] SVC-005 Install or uninstall from Options > General; `-install-service`, `-uninstall-service`, `-start-service`, `-stop-service`, `-service-pipe-name`, `-svc`, `-svc-pipe-name`, `-svc-security-descriptor`
- [ ] SVC-006 Alternative: "Run indexing process as administrator" (separate elevated process, UAC at start) **1.5**
- [ ] SVC-007 Alternative: "Run as administrator" (whole app elevated; no service needed)
- [ ] SVC-008 About 1 MB of RAM and no noticeable CPU when idle

### 2.10 Multiple instances (P3)

- [ ] INST-001 Single instance by default; a second launch passes its command line to the running instance
- [ ] INST-002 `-instance <name>`: separate settings and data (`<App>-<NAME>.ini` style naming), one process per name
- [ ] INST-003 Instance name shown in the window caption and the tray tooltip
- [ ] INST-004 Each instance installs its own service by default; `service_pipe_name` lets instances share one
- [ ] INST-005 `instance_name`, `version_instance`, `path_instance`, `parent_name_instance` INI keys

---

## 3. Results view

### 3.1 Columns (P2 basic, P3 full)

- [x] COL-001 Core: Name, Path, Size, Extension, Type, Date Modified, Date Created, Date Accessed, Attributes, Date Recently Changed, Run Count, Date Run, File List Filename M3.4: all thirteen are columns (`src-tauri/src/columns.rs` `CORE`); Type falls back to Explorer-like names ("File folder", "PDF File") until shell types are read (D-052); File List Filename is empty until file lists (M3.7). Tests `columns::tests::the_column_list_starts_with_the_core_columns`, `columns::tests::views_sort_by_any_column_and_rows_carry_values`
- [~] COL-002 Folder size shown in the Size column for folders when indexed M3.4: the Size column shows a folder size when the store has one; folder sizes are gathered with the indexing options (M3.7)
- [x] COL-003 Every property in section 1.10 is available as a column (Add Columns dialog, "Show advanced properties") M3.1e: the engine side, `props::Column` (a value for any entry and a sort key, unknown last) for all 418 properties; the dialog comes with M3.4. Tests `props::tests::columns_read_and_sort` M3.4: View > Columns... and the header menu's More Columns... list every property; ones with no values yet only with "Show properties not gathered yet". Rows carry the values of the extra columns (`Core::rows_with`). Tests `columns::tests::views_sort_by_any_column_and_rows_carry_values`
- [x] COL-004 Show, hide, reorder, resize; auto-fit (Ctrl+Plus); widths saved M3.4: drag the header edge to resize, drag a header to move it, double-click the edge or Ctrl+Plus to auto-fit, header menu to show and hide; saved as `columns=name:280,path:400,...` (D-052). Tests `ui/src/columns.test.ts`
- [~] COL-005 Header right-click: Add column(s), Search &lt;property&gt;... (appends that function), Find &lt;property&gt; Duplicates **1.5** M3.4: More Columns, Remove, Size Columns to Fit, Search &lt;column&gt;... (appends `&lt;column&gt;:` and focuses the search box). Find Duplicates comes with duplicate mode (P4)
- [x] COL-006 Size display: standard JEDEC / IEC / Metric; format Auto / Bytes / KB / MB M3.4: `size_standard` (JEDEC, IEC, Metric) and `size_format` (Auto, Bytes, KB, MB; KB by default, D-052) in the INI, set on the View page of Options (M3.6). Tests `ui/src/columns.test.ts`
- [~] COL-007 Date, time, duration, bitrate, sample rate, GPS, aspect ratio and file ID display formats (INI `*_format`) M3.4: dates in the system locale, durations as h:mm:ss, attributes as letters, numbers grouped; the `*_format` INI keys come with the Options dialog (M3.6)

### 3.2 Sorting (P2 basic, P3 full)

- [x] SORT-001 Click a header to sort; click again to reverse; animated indicator M3.4: any header; an arrow shows the primary order, hollow arrows the secondary and tertiary. No animation (D-052)
- [~] SORT-002 Default sort: Name, then Path. M1.4: the name order breaks ties by the folder path; size and date break ties by that name order (D-038). M3.2c: Everything's name order (folders first, D-018), checked against all oracle entries. The UI default is Name. Tests `results::sort::tests::equal_names_sort_by_folder_path`, `size_and_date_sort_with_unknown_last_and_name_ties`
- [x] SORT-003 "Sort date descending first", "Sort size descending first" M3.4: `size_descending_first` and `date_descending_first`, both on by default (VERIFY Everything's defaults); they apply to every size and date column
- [x] SORT-004 Secondary and tertiary sorts **1.5** M3.4: Shift+click sets the secondary sort, the old secondary becomes the tertiary; View > Clear Secondary Sort; saved with Everything's keys (`secondary_sort`, `tertiary_sort`, `*_ascending`). Tests `results::spec::tests::secondary_and_tertiary_keys`
- [x] SORT-005 Folders first (ascending/descending) and sort-mix M3.4: folders first in the name order (M3.2c), View > Mix Files and Folders (`sort_mix`) mixes them. Folders first applies to the name order only (D-052). Tests `results::spec::tests::extra_keys_and_mixed_folders`
- [x] SORT-006 Sort shortcuts Ctrl+1 to Ctrl+9 (section 4) M3.4: Ctrl+1 to Ctrl+9 (KEY-036), editable
- [~] SORT-007 Sort by any property; non-indexed properties are gathered then sorted, with progress M3.4: any column sorts; a column with a saved order reads it, any other sort compares the values (`SortSpec`, `results::spec`), unknown values last in both directions. A property not gathered yet sorts as unknown: gathering with progress comes with property indexing (P5). Tests `results::spec::tests::*`

### 3.3 Views (P2 details, P4 thumbnails)

- [x] VIEW-001 Details view (default) M3.4: the details view with any columns
- [ ] VIEW-002 Thumbnails: medium 64, large 128 (default), extra large 256; min 32, max 256; Ctrl+Alt+Plus/Minus to grow or shrink
- [ ] VIEW-003 Large icons view
- [ ] VIEW-004 Ctrl+mouse wheel changes the view; Ctrl+Shift+1/2/3/6 shortcuts
- [ ] VIEW-005 Shell icons and thumbnails loaded asynchronously and cached; overlay icons; offline items drawn faded (`offline_alpha`)
- [ ] VIEW-006 Alternate row colour; row mouseover; full row select; single-click open with hover select; underline titles
- [ ] VIEW-007 Preview pane (Alt+P), resizable **1.5**
- [ ] VIEW-008 Folders sidebar, filters sidebar, bookmarks sidebar, filter bar (left or right) **1.5**
- [ ] VIEW-009 Tabs: new tab, open searches in tabs, switch to new tab, recently closed tabs **1.5**
- [ ] VIEW-010 Full screen (F11); always on top (never / always / while searching)
- [ ] VIEW-011 Window size presets Alt+1 (512×398), Alt+2 (640×497), Alt+3 (768×597), Alt+4 (auto-size)
- [ ] VIEW-012 UI zoom (Ctrl+Plus/Minus/0; steps 25% to 500%)
- [ ] VIEW-013 Dark and light themes; accent colour; per-item fonts and colours
- [ ] VIEW-014 Duplicate grouping lines and colours (`dupe_lines`, `dupe_group_colors`)

### 3.4 Selection and navigation (P2)

- [x] SEL-001 Click, Shift, Ctrl, Ctrl+Shift selection with all navigation keys (section 4.2) M3.4: click, Shift+click, Ctrl+click, Ctrl+Shift+click, and the keys of KEY-015; a selection is a list of row ranges (`ui/src/selection.ts`), so selecting millions of rows costs nothing. Tests `ui/src/selection.test.ts`
- [x] SEL-002 Select all (Ctrl+A); Space selects, Ctrl+Space toggles M3.4: Ctrl+A in the list (in the search box it selects the text), Space, Ctrl+Space; Edit > Invert Selection
- [~] SEL-003 Type-ahead "jump to" with Backspace M3.4: letters typed in the list within a second jump to the next row whose name starts with them, a repeated letter cycles (`Core::find_row`). Backspace in the jump text does not (VERIFY how Everything edits it). Tests `columns::tests::views_sort_by_any_column_and_rows_carry_values`
- [~] SEL-004 "Clear selection on search" option (default on); keep focus options M3.4: `clear_selection_on_search` (on by default); the focus options come with M3.6
- [ ] SEL-005 Auto-scroll when dragging past the edge

### 3.5 Status bar (P2 basic, P3 full)

- [x] SB-001 Result count; selection count; total size (selection, or all results) M3.4: "N objects · M selected · size"; the size of the selection comes from the core over the row ranges (`Core::selection_summary`), folders only with `include_selected_folder_size_in_statusbar`. Tests `columns::tests::views_sort_by_any_column_and_rows_carry_values`
- [ ] SB-002 Selected item details (format `statusbar_selected_item_format`)
- [ ] SB-003 Format tokens `$f $n $p $s $e $t $m $c $a $b $d $r $u $l $o $x $y $z $$`
- [~] SB-004 Indicators for active options (for example `CASE`) and the active filter; double-click to turn off M3.3: the options that are on and the filter; double-click clears the filter. Double-click on an option indicator comes with the status bar of M3.4
- [ ] SB-005 `DUPE` indicator in duplicate mode; double-click restores
- [ ] SB-006 Progress bar for slow queries; double-click or change the search to cancel
- [ ] SB-007 Jump-to text while typing in the list
- [ ] SB-008 File list name; double-click to close the list
- [ ] SB-009 Window title format tokens `$s $a $d $f $t $v $i` with `$s?{text}` conditionals

### 3.6 File actions (P2 open/copy, P3 the rest)

- [x] ACT-001 Open (Enter, double-click); "Close window on execute" M3.5: Enter opens the selection (several rows through `open_rows`), double-click opens; `close_on_execute` hides the window after opening
- [x] ACT-002 Open path (Ctrl+Enter); open path with double-click in the path column M3.5: Ctrl+Enter opens the folders of the selection with the item selected (Phase 2: double-click in the path column)
- [~] ACT-003 Explore and open-path commands configurable (`open_*_command2`, `explore_*_command2`) for third-party file managers M3.5: `open_file_command2`, `open_folder_command2` and `open_path_command2` run instead of the shell when set, as `$exec(...)` or a plain command line with `%1` (D-054). `explore_command2` and `explore_path_command2` are read with the Options (M3.6). Tests `actions::tests::paste_folders_and_open_commands`
- [~] ACT-004 Custom open commands (`custom_open_commands` JSON) M3.5: the command line part (`actions::command_line`); the `custom_open_commands` JSON list and its menu items come with the Options (M3.6)
- [x] ACT-005 Copy files (Ctrl+C / Ctrl+Insert), cut (Ctrl+X), paste into the selected folder (Ctrl+V / Shift+Insert) M3.5: Ctrl+C, Ctrl+Insert and Ctrl+X put the files on the clipboard as Explorer does (`CF_HDROP` and `Preferred DropEffect`); Ctrl+V and Shift+Insert paste into the selected folder, or the folder of the selected file, through the shell (its progress and conflict dialogs; a copy into the item's own folder gets " - Copy"); a pasted cut is pasted once. Tests `dropfiles::tests::paths_round_trip`, `shell::tests::copies_moves_and_deletes_files`, `actions::tests::copies_and_moves_record_only_new_items`
- [x] ACT-006 Copy full path as text (Ctrl+Shift+C); "Double quote copy as path" M3.5: Ctrl+Shift+C copies the paths of all selected rows, one per line; `double_quote_copy_as_path` quotes them
- [x] ACT-007 Delete to Recycle Bin (Delete); permanent delete (Shift+Delete) with confirmation M3.5: Delete to the Recycle Bin, Shift+Delete permanently, both through the shell with its own confirmation (and its warning when an item is too big for the bin). Tests `actions::tests::deletes_renames_and_undo`, `shell::tests::copies_moves_and_deletes_files` (permanent delete only: the tests do not touch the Recycle Bin)
- [x] ACT-008 Rename (F2); "Do not select extension when renaming" M3.5: F2 edits the name in place; Enter or leaving the box renames, Escape cancels; the name is checked first (characters, reserved names, a name taken); `rename_select_filepart_only` (on) selects the name without its extension. Tests `fileops::tests::names_follow_windows_rules`, `fileops::tests::plans_catch_clashes`
- [x] ACT-009 Multi-file rename (F2 with several selected): text changes, extension changes, find and replace, edit all names in one box M3.5: F2 with several selected opens Advanced Rename: old and new format (`*` and `?` captured as `%1` to `%9`), find and replace, regex, case, numbering, edit all names, with a preview of every new name and its problem; a batch with a problem does not run; swaps (a to b, b to a) work. Tests `fileops::tests::rules_make_new_names`, `fileops::tests::renames_swap_and_undo`
- [~] ACT-010 Advanced Rename, Copy To, Move To dialogs; `-rename`, `-copyto`, `-moveto`, `-rename-list`, `-copy-to-list`, `-move-to-list` **1.5** M3.5: Advanced Rename, Copy To and Move To (a folder picker, then the shell) in the Edit menu. The command-line forms (`-rename`, `-copyto`, ...) come with M3.8
- [x] ACT-011 Properties (Alt+Enter) M3.5: Alt+Enter and Edit > Properties; one window for several items (`SHMultiFileProperties`)
- [~] ACT-012 Shell context menu (`IContextMenu`) with shell extensions; Shift for extended verbs; `context_menu_remove_verbs` M3.5: right-click shows the Explorer context menu of the selection with its shell extensions and submenus (Send To, Open With: `IContextMenu3` messages are forwarded), Shift+right-click the extended verbs, Shift+F10 and the Menu key at the focused row; Rename runs Glass Finder's own rename. `context_menu_remove_verbs` comes with the Options (M3.6). `allow_context_menu=0` shows Glass Finder's own menu
- [~] ACT-013 Everything's own context items: Open, Open Path, Copy Full Path, Set Run Count..., Search &lt;property&gt;..., Find &lt;property&gt; Duplicates, Read Extended Information; each shown / shown with Shift / hidden; each can run a command (`%1`, `$openpath("%1")`) **1.5** M3.5: Open Path, Copy Full Path, Copy Name and Set Run Count... are inserted at the top of the Explorer menu; their visibility and commands per item come with the Options (M3.6)
- [x] ACT-014 Drag and drop out to Explorer and other apps M3.5: pressing a row and moving 5 pixels drags the selection out (a press on a selected row keeps the selection) (`DoDragDrop` with the shell's data object), copy, move or link as the target and keys choose
- [~] ACT-015 Undo (Ctrl+Z) and Undo History for rename, move and delete **1.5** M3.5: Ctrl+Z and Edit > Undo undo the last rename, move or copy; Edit > Undo History lists the last 100. Only items whose target did not exist before are recorded, so undo never touches a file that was there before (D-054). A delete to the Recycle Bin is listed but restored from the bin (VERIFY whether Everything 1.5 restores it). Tests `actions::tests::*`, `fileops::tests::renames_swap_and_undo`
- [~] ACT-016 Read extended information (Ctrl+E): gather size, dates, attributes for the selection M3.5: not built; reading properties on demand comes with property indexing (P5)
- [~] ACT-017 Reload icons, sizes, dates and attributes (F5) M3.5: F5 runs the search again, which reads sizes and dates from the index; reloading icons waits for the icons of P4
- [x] ACT-018 Export results (Ctrl+S): EFU, CSV, TXT, TSV, JSON, HTML, M3U, M3U8; "export selection only" M3.5: File > Export (Ctrl+S) and Export Selection: the Save As dialog with EFU, CSV, TXT, TSV, JSON, HTML, M3U and M3U8; CSV, TSV, JSON and HTML write the shown columns with raw values (D-054). Tests `efu::export::tests::*`, `columns::tests::views_sort_by_any_column_and_rows_carry_values`
- [~] ACT-019 Warnings when opening or pasting to many items (`open_many_files_warning_threshold` 32, `paste_many_destinations_warning_threshold` 32) M3.5: `open_many_files_warning_threshold` (32) asks before opening more items. Paste has one destination in Glass Finder, so `paste_many_destinations_warning_threshold` does not apply

### 3.7 Advanced Search dialog (P3) (VERIFY: the docs only show a screenshot)

- [x] ADV-001 Word fields: all of these words, any of these words, none of these words, exact phrase M3.3: `query::advanced::AdvancedSearch`, the Advanced Search dialog. Tests `query::advanced::tests::*`
- [x] ADV-002 Match case, whole word, diacritics, regex M3.3: as modifiers on the word group
- [x] ADV-003 In folder (with or without subfolders) M3.3: `"C:\x\"` with subfolders, `parent:"C:\x"` without
- [x] ADV-004 File type: filter or custom extensions M3.3: the filter's macro, or its search in a group when it has none; `ext:a;b`. Test `userapi::tests::advanced_text_uses_the_filter_macro`
- [x] ADV-005 Content text with its own options M3.3: `[case:][ww:]content:"..."`; `content:` itself is M3.7
- [x] ADV-006 Size condition (any, is, less than, more than, between) M3.3: `size:`, `size:<`, `size:>`, `size:a..b`
- [~] ADV-007 Date condition (modified, created, accessed, run; any, today, ..., between) M3.3: `dm:`, `dc:`, `da:`, `daterun:` with the typed value; a list of the date keywords instead of a text box waits for M3.6
- [x] ADV-008 Attributes M3.3: `attrib:` for those set, `!attrib:` for those not set
- [x] ADV-009 Produces normal search text in the search box M3.3: the dialog shows the text while it is filled in and puts it in the search box. Tests `query::advanced::tests::*`

---

## 4. Keyboard shortcuts (P2 core, P3 all; every binding editable)

Scopes: Global, Search Edit, Result List (Options > Keyboard). M3.4: the commands of the window, with Everything's default keys, are editable in Tools > Keyboard Shortcuts and saved as `keyboard_shortcuts` (D-053); the movement keys of KEY-015 and KEY-016 are fixed. Tests `ui/src/keymap.test.ts`.

### 4.1 Search box

- [ ] KEY-001 Ctrl+A select all text · Ctrl+Backspace delete previous word · double-click word, triple-click all
- [x] KEY-002 Ctrl+Space complete from search history M3.3: opens the suggestions for the typed text (HIST-003)
- [x] KEY-003 Enter focuses the list and selects the highest run count result M3.3: and records the search (HIST-001, HIST-008)
- [ ] KEY-004 Up / Down focus the result list
- [x] KEY-005 Alt+Up / Alt+Down show the search history dropdown M3.3: Alt+Down opens it, Alt+Up and Escape close it, Up and Down move in it

### 4.2 Result list

- [x] KEY-010 F2 rename (multi-rename when several selected) M3.5 (ACT-008, ACT-009)
- [x] KEY-011 Delete recycle · Shift+Delete permanent M3.5 (ACT-007)
- [ ] KEY-012 Left / Right scroll horizontally · Ctrl+Left / Ctrl+Right scroll a page
- [x] KEY-013 Enter open · Ctrl+Enter open path · Alt+Enter properties M3.5: Alt+Enter Properties
- [x] KEY-014 Ctrl+Plus auto-fit columns M3.4 (Ctrl+Plus and Ctrl+=)
- [x] KEY-015 Up, Down, Page Up, Page Down, Home, End move focus and selection; with Shift extend; with Ctrl move focus only; with Ctrl+Shift extend and keep M3.4: in the search box the keys select one row
- [~] KEY-016 Space select focused · Ctrl+Space toggle focused · Escape cancel M3.4: Space and Ctrl+Space; Escape clears the search or hides the window (Phase 2)
- [x] KEY-017 Ctrl+A select all · Ctrl+C / Ctrl+Insert copy · Ctrl+X cut · Ctrl+V / Shift+Insert paste M3.4: Ctrl+A; copy, cut and paste of files come with M3.5 M3.5: Ctrl+C, Ctrl+Insert, Ctrl+X, Ctrl+V and Shift+Insert copy, cut and paste files
- [~] KEY-018 Ctrl+Shift+C copy full path · Ctrl+E read extended information Phase 2: Ctrl+Shift+C; Ctrl+E with property indexing (P5)
- [x] KEY-019 Shift+F10 / Menu key context menu M3.5
- [~] KEY-020 Printable characters jump to name; Backspace edits the jump text M3.4: see SEL-003

### 4.3 Global (any search window)

- [ ] KEY-030 Escape or Ctrl+W close window · F1 help · Ctrl+F1 about
- [x] KEY-031 F3, Ctrl+F, Alt+D focus and select the search box M3.4
- [~] KEY-032 F5 reload · F11 full screen · Ctrl+` debug console M3.5: F5 runs the search again; F11 and the debug console with the views (P4)
- [ ] KEY-033 Ctrl+Tab / Ctrl+Shift+Tab cycle windows or tabs · Tab / Shift+Tab move between search box and list
- [ ] KEY-034 Alt+1/2/3/4 window size presets · Alt+P preview pane
- [ ] KEY-035 Ctrl+Shift+1 extra large thumbnails · Ctrl+Shift+2 large · Ctrl+Shift+3 medium · Ctrl+Shift+6 details · Ctrl+Alt+Plus / Minus thumbnail size
- [x] KEY-036 Ctrl+1 name · Ctrl+2 path · Ctrl+3 size · Ctrl+4 extension · Ctrl+5 type · Ctrl+6 date modified · Ctrl+7 date created · Ctrl+8 attributes · Ctrl+9 date recently changed M3.4: the Sort by commands of the keymap (`ui/src/keymap.ts`), editable
- [x] KEY-037 Ctrl+B whole word · Ctrl+I match case · Ctrl+M diacritics · Ctrl+R regex · Ctrl+U match path Phase 2 and M3.3 (Ctrl+R); editable bindings come with M3.4 editable since M3.4
- [x] KEY-038 Ctrl+D bookmark · Ctrl+Shift+B organize bookmarks · Ctrl+Shift+F organize filters M3.3
- [ ] KEY-039 Ctrl+N new window · Ctrl+T new tab (see D-001)
- [x] KEY-040 Ctrl+O open file list · Ctrl+S export · Ctrl+P options · Ctrl+Q exit M3.5: Ctrl+S export. M3.6: Ctrl+P options. M3.7c: Ctrl+O open file list, Ctrl+Q File > Exit (saves the index on the way out)
- [ ] KEY-041 Ctrl+Plus / Ctrl+Minus / Ctrl+0 text size · Ctrl+wheel change view
- [x] KEY-042 Alt+Home home · Alt+Left back · Alt+Right forward (and mouse buttons) M3.3 (HIST-009)
- [~] KEY-043 Ctrl+H / Ctrl+Shift+H search history · Ctrl+Z undo M3.3: Ctrl+H; Ctrl+Shift+H (VERIFY) and undo (M3.5) not yet M3.5: Ctrl+Z undoes file actions

### 4.4 System-wide hotkeys

- [ ] KEY-050 New window, Show window, Toggle window hotkeys (all unset by default in Everything; GF default Ctrl+Alt+Space for Toggle, see D-010)
- [ ] KEY-051 Cannot steal a hotkey that another app owns; report the conflict
- [ ] KEY-052 GF optional double-Ctrl activation (not an Everything feature)

---

## 5. Menus (P3)

- [~] MENU-001 File: New Window, New Tab, Open File List, Close File List, Export, Exit M3.5: Export and Export Selection. M3.7c: Open File List, Close File List, File List Editor, Exit; New Window and New Tab come with D-001
- [x] MENU-002 Edit: Undo, Undo History, Cut, Copy, Paste, Copy Full Path, Select All, Invert Selection, Advanced Rename (VERIFY items beyond Undo) M3.4: Copy Full Path, Select All, Invert Selection; the rest with M3.5 M3.5: Undo, Undo History, Cut, Copy, Paste, Copy Full Path, Rename, Advanced Rename, Copy To, Move To, Delete, Properties, Select All, Invert Selection
- [~] MENU-003 View: Details, thumbnail sizes, Large Icons, Preview, Folders, Filters, Bookmarks sidebars, Filter bar, Status bar, Full screen, On top, Window size, Text size, Sort by, Goto (Show All History) M3.4: Sort by (eleven columns), Ascending, Descending, Mix Files and Folders, Clear Secondary Sort, Columns..., Size Columns to Fit; the rest with M3.6 and P4
- [x] MENU-004 Search: Advanced Search, Match Case, Whole Word, Path, Diacritics, Prefix, Suffix, Ignore Punctuation, Ignore White-space, Enable Regex, the filter list, Add to filters, Organize filters M3.3: `ui/src/components/MenuBar.tsx`
- [x] MENU-005 Bookmarks: Add to Bookmarks, Organize Bookmarks, bookmark list M3.3: with the bookmark folders as headings
- [~] MENU-006 History: Find Search History, Restore Previous Session, Recently Closed Tabs, Recently Closed Windows, Home, Show All History **1.5** M3.3: Back, Forward, Home, suggestions, search and run history windows, history options; sessions and closed tabs and windows wait for HIST-010
- [x] MENU-007 Index: Index Journal, Pause/Update, Rescan, Force Rebuild **1.5** M3.7d: Index Journal, Pause Updates, Update Indexes, Rescan All Now, Force Rebuild, Index Options
- [~] MENU-008 Tools: Options, File List Editor, Import and Export Settings, Debug (Config)  M3.4: Keyboard Shortcuts...; Options with M3.6
- [ ] MENU-009 Help: Search Syntax, Regular Expression Syntax, About
- [ ] MENU-010 Option to hide the menu; full-screen menu **1.5**

---

## 6. Options dialog (P3; every page also has "Restore defaults")

- [~] OPTS-001 **General**: language; store settings in %APPDATA%; check for updates; start on system startup; service; run indexing as administrator **1.5**; run as administrator; folder context menu item; Start menu shortcuts; desktop shortcut; URL protocol; EFU association M3.6: the page lists startup, the folder context menu item, Start menu and desktop shortcuts, the URL protocol and the EFU association, greyed until M3.11 installs them; check for updates is greyed (no update server, D-055); settings always live in %APPDATA% (X-7); the service and run as administrator come with M3.11; one language (English) for now
- [~] OPTS-002 **UI**: scale (75% to 200%); run in background; tray icon; single-click tray; new window from tray; new window when run; open searches in tabs **1.5**; switch to new tabs **1.5** M3.6: scale 75% to 200% (the page zoom, applied at once), run in background (off: closing the window exits), tray icon, single-click tray (off: double-click shows the window); both apply at the next start; new window from tray and new window when run: one window (D-001); tabs come with P4
- [~] OPTS-003 **Home**: defaults (or "use last value") for every match option, regex, search text, filter, columns **1.5**, sort, view **1.5**, index (database, file list or ETP server), file list, ETP server and link type M3.6: every match option (on, off or the last value, kept under Everything's `match_*` keys), the search text (empty or the last one), the sort and the columns (the last or the defaults); filter, view, index, file list and ETP server defaults come with their features (M3.7, M3.10, P4)
- [x] OPTS-004 **Search**: search as you type; search delay (ms) **1.5**; select search on mouse click; focus search on activate; match whole filename with wildcards; allow literal operators; replace forward slashes; operator precedence M3.6: search as you type (off: Enter searches), search delay in ms, select the search on mouse click, focus the search when the window is activated, match the whole name with wildcards, literal operators, forward slashes to backslashes (not in regex searches), operator precedence; all applied at once
- [~] OPTS-005 **Results**: hide results when search is empty; clear selection on search; close window on execute; open path with double-click in path column; auto scroll; double quote copy as path; do not select extension when renaming; sort date descending first; sort size descending first; full row select; single click open; underline icon titles M3.6: hide results when the search is empty, clear the selection, close on execute, open the path with a double-click in the path column, double quote Copy as Path, do not select the extension when renaming, dates and sizes descending first, single-click open, the many-files warning and the three open commands; rows are always selected whole (D-055); auto scroll and underline icon titles come with P4
- [x] OPTS-006 **View**: alternate row colour; row mouseover; highlighted search terms; selected item in status bar; total size in status bar; size standard; size format M3.6: alternate row colour, the row under the mouse, highlighted search terms (and in the name only), the selected item in the status bar, the total size (with folders), size standard and size format
- [~] OPTS-007 **Context Menu**: per-item visibility and command **1.5** M3.6: show the Explorer menu or Glass Finder's own; Open Path, Copy Full Path, Copy Name and Set Run Count each shown, shown with Shift or hidden; shell verbs to remove; a command per item comes with P4
- [~] OPTS-008 **Fonts and Colors**: theme (User default, Dark, Standard); item; font and size; accent colour; item states; foreground, background, bold M3.6: theme (user default, dark, light; applied at once), the result list's font size (the row height follows), the accent colour of selected rows; font family and per-state colours come with P4
- [x] OPTS-009 **Keyboard**: three hotkeys; command list with filter; add, edit, remove shortcuts with scope; conflicts removed on OK M3.6: the toggle and show window hotkeys (pressed in a box, applied at the next start; Ctrl+Alt+Space by default); the new window hotkey is greyed (one window, D-001); the shortcut editor of M3.4 with its filter, scopes and conflicts on the same page
- [x] OPTS-010 **History**: search history on/off, keep days, always suggest, sort; run history on/off, keep days; Clear Now for each M3.6: the History page carries the History Options of M3.3 (search and run history on or off, keep forever or days, always suggest); Clear Now is in the Search History and Run History windows
- [~] OPTS-011 **Indexes**: basic info and fast sorts (2.6); recent changes; journal; database location; multi-user filename; Force Rebuild M3.6: Force Rebuild and what is indexed; recent changes, journal, database location and the multi-user name come with M3.7 M3.7a: the five column settings M3.7d: Index recent changes, Enable the index journal and its size; database location and the multi-user name come later
- [~] OPTS-012 **FAT** **1.5**, **NTFS**, **ReFS**, **Network Drives** **1.5**: per section 2.1 and 2.2 M3.7a: one page for the four families: the auto-include settings and a drive table (letter, file system, kind, indexed) with a choice per drive. M3.7b: a Monitor column for crawled drives; include-only and journal settings come later
- [x] OPTS-013 **Folders** **1.5**: section 2.3 M3.7a: folders with Subfolders, Add Folder, Remove. M3.7b: Monitor changes, the rescan schedule and Rescan Now per folder
- [~] OPTS-014 **File Lists**: section 2.4 M3.7a: file lists with Add File List, a typed path, Remove
- [ ] OPTS-015 **Network Indexes** **1.5**: see N/A-06
- [ ] OPTS-016 **Properties** **1.5**: section 2.7
- [x] OPTS-017 **Exclude**: section 2.5 M3.7a: enable exclude list, hidden, system, excluded folders (picker, typed paths and filters), include-only folders, include-only files, excluded files
- [ ] OPTS-018 **HTTP Server**: section 10
- [ ] OPTS-019 **ETP/FTP Server**: section 11
- [ ] OPTS-020 **Plugins** **1.5**: see N/A-01
- [x] OPTS-021 **Advanced** **1.5**: every setting with name filter, "show only modified", edit value, reset to default, F1 help M3.6: every key with its value and default, a filter, show only modified (bold), edit and reset per key; F1 help comes with the help (P6)
- [~] OPTS-022 **Import and Export Settings** wizard: export, import, reset; excludes history, filters and bookmarks; restarts on import **1.5** M3.6: Export... and Import... in the Options dialog: export writes every setting (not the lists or the history, which have files of their own), import applies the known keys with valid values and names the skipped ones; Restore Defaults per page resets; applied at once, settings marked "after a restart" at the next start

---

## 7. Main program command line (`GlassFinder.exe`; P3)

Switches start with `-` or `/`; dashes inside names are optional; toggles take a `no-` prefix; `--` ends switch parsing; a bare `.efu` argument opens it, a file sets the search to its path, a folder searches inside it.

- [ ] CLI-001 Search: `-search`/`-s`, `-search*`/`-s*` **1.5**, `-filename`, `-path`/`-p`, `-parent-path`, `-parent`, `-name-part`, `-stem` **1.5**, `-extension` **1.5**, `-url` **1.5**
- [ ] CLI-002 Match toggles: `-case`, `-diacritics`, `-whole-words`/`-ww`, `-match-path`, `-prefix` **1.5**, `-suffix` **1.5**, `-ignore-punctuation` **1.5**, `-ignore-whitespace` **1.5**, `-regex` (each with `no-`)
- [ ] CLI-003 `-filter <name>`, `-bookmark <name>`, `-home`
- [ ] CLI-004 Explore: `-explore`, `-explore-parent`, `-explore-expand`, `-explore-sub-folders` **1.5**
- [ ] CLI-005 Sort: `-sort <name>`, `-sort-ascending`, `-sort-descending`, `-sort-mix` **1.5**, `-secondary-sort*`, `-tertiary-sort*` **1.5**
- [ ] CLI-006 View: `-details`, `-thumbnails`, `-thumbnail-size`, `-columns`, `-add-columns`, `-remove-columns` **1.5**
- [ ] CLI-007 Result omissions: `-enable/-disable-result-omissions`, `-enable/-disable-temp-result-omissions` **1.5**
- [ ] CLI-008 Selection: `-select <filename>`, `-select-most-run-result`, `-select-last-run-result`, `-select-top-result`, `-select-bottom-result`, `-select-random-result` **1.5**
- [ ] CLI-009 Window: `-new-window`, `-new-tab`, `-new-tab-position` **1.5**, `-toggle-window`, `-close`, `-close-all` **1.5**, `-minimize`, `-unminimize`, `-minimize-all`, `-unminimize-all`, `-maximize`, `-fullscreen`, `-on-top`, `-x`, `-y`, `-width`, `-height`, `-zoom` **1.5**
- [ ] CLI-010 Layout: `-menu`, `-fullscreen-menu`, `-filter-bar`, `-status-bar`, `-folders-sidebar`, `-folders-sidebar-subfolders`, `-bookmarks-sidebar`, `-filters-sidebar`, `-preview`, `-focus-search`, `-focus-results` **1.5**
- [ ] CLI-011 General: `-help`/`-h`/`-?`, `-instance`, `-first-instance`, `-no-first-instance`, `-startup`, `-restore-previous-session`, `-restore-session`, `-is-relaunch-command`, `-admin`, `-index-as-admin`, `-safe-mode`, `-config`, `-no-policy`, `-command <ids>`, `-language`, `-exit`, `-wait`, `-restart`, `-debug`, `-verbose`, `-debug-log`
- [ ] CLI-012 Service: `-svc`, `-svc-pipe-name`, `-svc-security-descriptor`
- [ ] CLI-013 Database and indexes: `-db`, `-read-only`, `-load-delay`, `-no-db`, `-local`, `-add-volume`, `-volumes`, `-add-folder`, `-folders`, `-add-filelist`, `-filelists`, `-add-network-index`, `-network-indexes`, `-add-property`, `-properties`, `-add-exclude-folder`, `-exclude-folders`, `-no-auto-index` (most **1.5**), `-rescan`, `-rescan-all`, `-reindex`, `-monitor-pause`, `-monitor-resume`, `-monitor-start`, `-monitor-stop` **1.5**, `-save-db`, `-save-db-now` **1.5**
- [ ] CLI-014 File lists: `-filelist`, `-edit`, `-filelist-editor`, `-create-file-list` and its filters (EFU-011)
- [ ] CLI-015 Rename: `-copyto`, `-moveto`, `-rename`, `-rename-list`, `-copy-to-list`, `-move-to-list` **1.5**
- [ ] CLI-016 ETP client: `-connect`, `-admin-server-share-links`, `-server-share-links`, `-ftp-links`, `-drive-links`
- [ ] CLI-017 Install/uninstall (return without a window): `-install-language`, `-app-data`, update notification, run on startup (current user, all users), service, index-as-admin, run-as-admin, folder context menu, Start menu, desktop shortcut, URL protocol, EFU association (each with current-user and all-users forms), `-choose-volumes`, `-enable/-disable-auto-index-fat-volumes` **1.5**, `-install`, `-install-options`, `-install-config`, `-uninstall`, `-uninstall-user`, client service install/start/stop

---

## 8. Command-line client `gf.exe` (es.exe compatible; P3)

Requires the app running. Same switch rules as section 7. Settings saved to its own INI.

- [ ] ES-001 Search: `-regex`/`-r`, `-case`/`-i` (note: `-i` means match case), `-whole-word`/`-whole-words`/`-ww`, `-match-path`/`-p`, `-diacritics`/`-a`, `-prefix`, `-suffix`, `-ignore-punctuation`, `-ignore-whitespace`
- [ ] ES-002 `-count`/`-n`, `-path`, `-parent-path`, `-parent`
- [ ] ES-003 DIR-style attribute filters `/ad`, `/a-d`, `/a<RHSDAVXNTLCOIEUPM>` with `-` to exclude
- [ ] ES-004 Sort: `-s` (full path), `-sort <property>[-ascending|-descending]` (name, path, size, extension, date-created, date-modified, date-accessed, attributes, filelist-filename, run-count, date-recently-changed, date-run, any property **1.5**), DIR-style `/on /o-n /os /o-s /oe /o-e /od /o-d`
- [ ] ES-005 Columns: `-name`, `-path-column`, `-full-path`, `-extension`/`-ext`, `-size`, `-date-created`/`-dc`, `-date-modified`/`-dm`, `-date-accessed`/`-da`, `-attributes`/`-attribs`/`-attrib`, `-filelist-filename`, `-run-count`, `-date-run`, `-date-recently-changed`/`-rc`, `-<property>` **1.5**, `-add-columns` **1.5**
- [ ] ES-006 `-highlight`, `-highlight-color`
- [ ] ES-007 `-viewport-offset`, `-viewport-count`
- [ ] ES-008 Output formats `-csv`, `-efu`, `-json`, `-m3u`, `-m3u8`, `-tsv`, `-txt`
- [ ] ES-009 `-size-format 0..3`, `-date-format 0..6`
- [ ] ES-010 Per-column colours and widths (`-<column>-color`, `-<column>-width`, `-set-column-colors`, `-set-column-widths` **1.5**)
- [ ] ES-011 `-no-digit-grouping`, `-header`, `-footer`, `-double-quote`
- [ ] ES-012 Journal: `-journal`/`-j`, `-get-journal-id`, `-get-journal-pos`, `-action-filter`, `-added-filename-only`, `-removed-filename-only`, `-watch`, `-from-*`, `-to-*`, `-after-journal-pos`, `-changed-today`, `-changed-yesterday` **1.5**
- [ ] ES-013 Export: `-export-csv/-efu/-json/-m3u/-m3u8/-tsv/-txt <file>`, `-no-header`, `-no-folder-append-path-separator`, `-utf8-bom`
- [ ] ES-014 General: `-help`, `-instance`, `-pause`/`-more`, `-timeout`, `-set-run-count`, `-inc-run-count`, `-get-run-count`, `-get-result-count`, `-get-total-size`, `-get-folder-size`, `-save-settings`, `-clear-settings`, `-version`, `-get-everything-version`, `-exit`, `-save-db`, `-reindex`, `-no-result-error`, `-ipc1`/`-ipc2`/`-ipc3`, `-search`, `-search*`, `--`, `-argv`
- [ ] ES-015 Exit codes: 0 ok, 1 register class failed, 2 create window failed, 3 out of memory, 4 missing argument, 5 export file failed, 6 unknown switch, 7 IPC send failed or bad reply, 8 app not running, 9 no results (with `-no-result-error`)
- [ ] ES-016 GF additions (outside parity): JSON-lines output, `-content`, `-tag`, `-dupes`

---

## 9. IPC and SDK compatibility (P3)

Third-party tools (Flow Launcher, PowerToys Run plugins, Listary and others) ship voidtools' own `Everything64.dll`, which talks to the running app over window-message IPC. Implementing the IPC server side is therefore what makes them work; a shim DLL is only needed for programs that load the DLL from the Everything install folder (IPC-030).

- [ ] IPC-001 Hidden IPC window with class `EVERYTHING_TASKBAR_NOTIFICATION`, behind an on/off option (default: on only when real Everything is not running; see D-008)
- [ ] IPC-002 Broadcast registered message `EVERYTHING_IPC_CREATED` to top-level windows at startup
- [ ] IPC-003 `EVERYTHING_WM_IPC` (= `WM_USER`) commands: version 0 to 3 (report a configurable version, default 1.5.x so clients enable QUERY2), exit 4, target machine 5, restart 6
- [ ] IPC-004 Shortcut commands 100 to 105 (delete), 200 to 205 (create), 300 to 306 (query state)
- [ ] IPC-005 Database commands 400 to 413: NTFS drive indexed, DB loaded, DB busy, is admin, is appdata, rebuild, update folder indexes, save DB, save run history, delete run history, is fast sort, is file info indexed, queue rebuild, save DB now
- [ ] IPC-006 Search-window commands 500 to 523 on a window of class `EVERYTHING` (match flags, filters, preview, status bar, details, thumbnail size, sort, on top, filter, sidebar widths) (needs D-008 decision as well)
- [ ] IPC-007 `WM_COPYDATA` 0: UTF-8 command line (`EVERYTHING_IPC_COMMAND_LINE { DWORD show_command; BYTE text[] }`)
- [ ] IPC-008 `WM_COPYDATA` 1 / 2: legacy query A / W (`EVERYTHING_IPC_QUERY`: reply_hwnd, reply_copydata_message, search_flags, offset, max_results, search_string), reply `EVERYTHING_IPC_LIST` (totfolders, totfiles, totitems, numfolders, numfiles, numitems, offset, items of {flags, filename_offset, path_offset}); packed to 1 byte
- [ ] IPC-009 `WM_COPYDATA` 17 / 18: QUERY2 A / W (adds request_flags, sort_type), reply `EVERYTHING_IPC_LIST2` (totitems, numitems, offset, request_flags, sort_type, items of {flags, data_offset}) with per-item data in ascending request-bit order: name, path, full path, extension, size, date created, date modified, date accessed, attributes, file list filename, run count, date run, date recently changed, highlighted name, highlighted path, highlighted full path (confirmed in the SDK's `Everything.c`, see D-012)
- [ ] IPC-010 QUERY2 field encodings: text = DWORD length + null-terminated text; size = 8 bytes; dates = FILETIME; attributes and run count = DWORD; highlighted text uses `*` markup
- [ ] IPC-011 Search flags: MATCHCASE 0x1, MATCHWHOLEWORD 0x2, MATCHPATH 0x4, REGEX 0x8, MATCHDIACRITICS 0x10, MATCHPREFIX 0x20, MATCHSUFFIX 0x40, IGNOREPUNCTUATION 0x80, IGNOREWHITESPACE 0x100
- [ ] IPC-012 Item flags: FOLDER 0x1, DRIVE/ROOT 0x2. `EVERYTHING_IPC_ALLRESULTS` = 0xFFFFFFFF
- [ ] IPC-013 Request flags 0x1 to 0x8000 (name, path, full path, extension, size, dates, attributes, file list filename, run count, date run, date recently changed, three highlighted variants)
- [ ] IPC-014 Sort types 1 to 26 (name, path, size, extension, type name, date created, date modified, attributes, file list filename, run count, date recently changed, date accessed, date run; ascending/descending)
- [ ] IPC-015 Run count commands 19 to 24 (get, set, increment; A and W), `EVERYTHING_IPC_RUN_HISTORY { DWORD run_count; TCHAR filename[] }`
- [ ] IPC-016 Filter ids 0 to 8, file-info ids 1 to 6, target machine ids 1 to 4
- [ ] IPC-017 `WM_COMMAND` ids (about 250 UI commands, also used by `-command`): implement the subset that maps to Glass Finder commands; ignore the rest without error
- [ ] IPC-018 Window message filter (UIPI) so unelevated clients can reach an elevated app (`allow_window_message_filter_ipc`)
- [ ] IPC-019 IPC v3 named pipe (Everything 1.5, used by `es -ipc3` and SDK3), spec in ES `ipc3.c` / `ipc3.h`:
  - Pipe `\\.\PIPE\Everything IPC Session <session-id>` (1.5.0.1424b and later), fallback `\\.\PIPE\Everything IPC`, with ` (<instance>)` appended for named instances. The server creates the pipe before the IPC window. Clients reject a server in another session
  - Framing: `{ DWORD code; DWORD size; }` then `size` bytes, in chunks of at most 64 KB. Replies: 100 more data, 200 OK, 400 bad request, 401 cancelled, 404 not found, 500 out of memory, 501 invalid command
  - Commands 0 to 29: pipe version, major/minor/revision/build, target machine, find property from name, SEARCH, is DB loaded, property indexed / fast sort / name / canonical name / type / right-aligned / sort-descending / default width, is result change, get/set/inc run count, folder size, file attributes (and ex), find first file, GET_RESULTS, SORT, wait for result change, journal info, read journal
  - Search flags 0x1 to 0x8000 (the IPC-011 set plus folders-first modes, total size, hide result omissions, sort mix, 64-bit sizes, force); property request flags FORMAT and HIGHLIGHT; result item flags FOLDER 0x01, ROOT 0x02; lengths encoded as VLQ
  - Journal item types 0 to 10 and read flags 0x1 to 0x2000 (backs `es -journal`)
- [ ] IPC-020 Policy switches `allow_ipc`, `allow_ipc_pipe`
- [ ] IPC-030 Optional shim `Everything64.dll` exporting the documented SDK functions (90+ names: Set/Get search state, Query, IsQueryReply, SortResultsByPath, Reset, CleanUp, result counts, result types, result data, version, Exit, IsDBLoaded, IsAdmin, IsAppData, RebuildDB, UpdateAllFolderIndexes, SaveDB, run history, GetTargetMachine, IsFastSort, IsFileInfoIndexed) with error codes 0 to 7. Low priority; see D-015

---

## 10. HTTP server (P3)

- [ ] HTTP-001 Enable (default off); bind interfaces (default: GF binds to 127.0.0.1, see D-011); port (Everything default 80)
- [ ] HTTP-002 Basic auth username and password (none when both empty)
- [ ] HTTP-003 Logging: file, maximum size in KB, trimmed from the start
- [ ] HTTP-004 Serve pages from a folder; default page; custom strings file
- [ ] HTTP-005 Allow file download (off = browse and search only)
- [ ] HTTP-006 Root page: search UI and drive list; folder browsing by URL path
- [ ] HTTP-007 Query keys: `search`/`s`/`q`, `offset`/`o`, `count`/`c`/`n`, `json`/`j`, `case`/`i`, `diacritics`/`m`, `wholeword`/`whole_word`/`w`, `path`/`p`, `prefix`, `suffix`, `ignore_punctuation`, `ignore_whitespace`, `regex`/`r`, `path_column`, `size_column`, `date_modified_column`, `sort` (`name`, `path`, `date_modified`, `size`), `ascending`
- [ ] HTTP-008 Defaults: HTML mode count 32; JSON mode count 4294967295 unless `count` is given; sort name ascending; columns off. `+` in the search value becomes a space before URL-unescaping
- [ ] HTTP-009 JSON reply (from `http_server.c`): `{"totalResults":N,"results":[{"type":"file"|"folder","name":"…","path":"…","size":"…","date_modified":"…"}]}`. `path`, `size` and `date_modified` appear only when their `_column` key is set. `size` and `date_modified` are decimal strings (FILETIME for the date), empty when unknown. Content-Type `application/json`; CRLF and tab formatting as in the original
- [ ] HTTP-012 Folder browsing also answers in JSON when `json=1` (same item shape)
- [ ] HTTP-010 Glass web client replaces the classic HTML page (the classic page remains available for parity tests)
- [ ] HTTP-011 Path traversal protection; only indexed paths are downloadable

---

## 11. ETP/FTP server (P3)

- [ ] ETP-001 Enable; bind interfaces; port (plugin default 21); username and password (plain text, as in Everything); logging (default max 4 MB); allow file download
- [ ] ETP-002 Welcome message with `%n`, `%v`, `%%`
- [ ] ETP-003 FTP commands, exactly the set in `etp_server.c`: USER, PASS, SYST (`215 UNIX emulated by Everything`), FEAT, HELP, PWD, XPWD, CWD, CDUP, TYPE, MODE, STRU, PASV, EPSV, PORT, EPRT, LIST, MLSD, MLST, RETR, REST, SIZE, MDTM, OPTS, NOOP, QUIT, SITE, EVERYTHING. No NLST, no STOR (read-only)
- [ ] ETP-004 `FEAT` reply lists `MDTM`, `REST STREAM`, `SIZE`, `MLST type*;size*;modify*;`, `MLSD`, `UTF8`, `EVERYTHING`. `HELP` lists the site command `EVERYTHING`. Every command except USER/PASS answers `530 Not logged on.` before login
- [ ] ETP-005 Everything options (each `200 <Name> set to (<v>).`): SEARCH, CASE, WHOLE_WORD, PATH, DIACRITICS, PREFIX, SUFFIX, IGNORE_PUNCTUATION, IGNORE_WHITESPACE, REGEX, HIDE_EMPTY_SEARCH_RESULTS. Accepted both as `SITE EVERYTHING <cmd>` and as a bare `EVERYTHING <cmd>`; command names are case-insensitive
- [ ] ETP-006 FILTER_SEARCH plus FILTER_CASE, FILTER_DIACRITICS, FILTER_PREFIX, FILTER_SUFFIX, FILTER_IGNORE_PUNCTUATION, FILTER_IGNORE_WHITESPACE, FILTER_PATH, FILTER_REGEX, FILTER_WHOLE_WORD (secondary search). Note: the original FILTER_SUFFIX reply text says "Filter ignore punctuation"; clients only read the code, Glass Finder sends the correct text
- [ ] ETP-007 SORT names (case-insensitive): `name_`, `path_`, `size_`, `inverse_size_`, `extension_`, `date_created_`, `date_modified_`, `attributes_`, `file_list_filename_`, `date_recently_changed_` each with `ascending`/`descending`; unknown name gives `500 Unknown sort type.` Also OFFSET and COUNT
- [ ] ETP-008 Columns: SIZE_COLUMN, ATTRIBUTES_COLUMN, DATE_MODIFIED_COLUMN, DATE_CREATED_COLUMN, PATH_COLUMN, FILE_LIST_FILENAME_COLUMN, DATE_RECENTLY_CHANGED_COLUMN
- [ ] ETP-009 QUERY reply: `200-Query results`, ` RESULT_COUNT <n>`, then per result the enabled lines in this order ` PATH`, ` ATTRIBUTES`, ` SIZE` (folders report 18446744073709551615 unless folder sizes are indexed), ` DATE_MODIFIED`, ` DATE_CREATED`, ` FILE_LIST_FILENAME`, ` DATE_RECENTLY_CHANGED`, then ` FILE <name>` or ` FOLDER <name>`; ends with `200 End.`
- [ ] ETP-011 Per-connection query cache: an unchanged search with a new sort only re-sorts; an unchanged search and sort resends the cached results
- [ ] ETP-012 Server settings `allow_ftp_port`, `check_ftp_data_connection_ip` (data connection must come from the control connection's IP), `allow_disk_access`
- [ ] ETP-010 ETP client: connect from Home index setting or `-connect`; link types `C:`, `\\Server\C`, `\\Server\C$`, `ftp://`; path rewrite patterns (`etp_client_rewrite_patterns`)

---

## 12. Windows integration (P3)

- [ ] WIN-001 Tray icon; single or double click; new window from tray; custom tray icon file
- [ ] WIN-002 Run in background; minimize to tray; show in taskbar
- [ ] WIN-003 Start on system startup (current user or all users)
- [ ] WIN-004 Folder context menu item (current user or all users); label per D-009
- [ ] WIN-005 Start menu and desktop shortcuts
- [ ] WIN-006 URL protocol (see D-009)
- [ ] WIN-007 `.efu` file association
- [ ] WIN-008 Single instance; second launch forwards its command line; multiple windows; tabs
- [ ] WIN-009 Per-monitor DPI v2; scale option
- [ ] WIN-010 Language selection and UI string overrides (`localization_strings`) (see N/A-04)
- [ ] WIN-011 Settings stored in an INI-style file; app-data versus portable; `-config`

## 13. Policy and lock-down settings (P6)

- [ ] POL-001 Machine-level settings file next to the exe that only admins can edit
- [ ] POL-002 `allow_*` switches: open, context menu, delete, rename, cut, copy, paste, drag-drop, options, run on startup, service, folder context menu, shortcuts, URL protocol, EFU association, export, check for updates, clear search/run history, force rebuild, rescan now, admin options, advanced settings, dark mode, ETP connect, file list editor, debug, set file time
- [ ] POL-003 `-no-policy` (admin only)

## 14. Debug and diagnostics (P6)

- [ ] DBG-001 Debug console (Ctrl+`), `-debug`, `-verbose`, `-debug-log` (log file in %TEMP%)
- [ ] DBG-002 Tools > Debug > open the config file

---

## 15. Decisions where the docs are silent or disagree

| ID | Topic | Decision | Status |
|---|---|---|---|
| D-001 | Ctrl+T: Keyboard page says "toggle always on top", Using Everything says "New Tab" (1.5) | Ctrl+T = New Tab (1.5 target). Always on top has no default key; bindable | proposed |
| D-002 | `len:` is a function (filename length) in 1.4 and a modifier in 1.5 | No real conflict: the built-in help defines the modifier as "match the length of the filename or property", so `len:5` is still filename length and `len:title:5` is property length | resolved |
| D-003 | Named size edges (inclusive/exclusive) | Lower edge exclusive, upper edge inclusive, per the built-in help (SIZE-005) | resolved |
| D-004 | Default filter extension lists are not on the website | Taken verbatim from the 1.5.0.1424b binary (FLT-003) | resolved |
| D-005 | Picture filter renamed Image in 1.5 | Name "Image", macro `image:`, `pic:` kept as alias | proposed |
| D-006 | es.exe doc examples use `-sizecolor`, `-dmcolor` | Not a conflict: dashes are optional, so `-sizecolor` = `-size-color` and `-dmcolor` = `-dm-color` | resolved |
| D-007 | HTTP JSON field names and ETP QUERY reply are undocumented | Read from voidtools' MIT-licensed server sources; formats now in HTTP-009 and ETP-009 | resolved |
| D-016 | IPC v3 is undocumented on the website | Spec taken from the ES 1.1.1.40 source (IPC-019) | resolved |
| D-018 | Name sort order (ordinal case-insensitive vs numeric-aware "file2 < file10") is undocumented | Measured on the reference copy (M3.2c): folders first; then a collation unit by unit: `-`, `'`, U+2010, U+2011, the en and em dash and combining marks are ignored but still end a number; digit runs compare by value (leading zeros ignored); classes symbol < digit < letter < pictograph; ASCII symbols in Everything's order (space, then `` !"#$%&()*,./:;?@[\]^_`{\|}~+<=> ``), other symbols by code point; letters by script (Latin, Greek, Cyrillic, other, kana, Hebrew, Arabic, Devanagari, Hangul, Han), within a script by the folded letter (lower case, compatibility decomposition without marks, `æ` = `ae`, `ø` = `o`, `ß` = `ss` and the other letters of D-024); then the folder path, then the name's bytes, then the entry id | Decided: Everything's order of all 20 089 oracle entries is reproduced (`results::collate`, oracle test `name_order_matches_everything`) |
| D-017 | Property list on the website is incomplete | Generate the property table from `Everything3.h` and `property_name_to_id_macro.h` (MIT, credited) | proposed |
| D-008 | Real Everything and Glass Finder running together would both claim `EVERYTHING_TASKBAR_NOTIFICATION` | At startup, if another process owns the class, Glass Finder's IPC stays off and the UI says so. Option: always / never / auto (default auto) | proposed |
| D-009 | Branding of OS integration (`es:` protocol, "Search Everything..." menu item) | Register `gf:` and label the item "Search with Glass Finder..."; `es:` only if the user opts in and Everything is not installed. Avoids hijacking or impersonating Everything | proposed |
| D-010 | Everything ships no default hotkey; the brief asks for Ctrl+Alt+Space | GF default Toggle hotkey Ctrl+Alt+Space (documented deviation) | proposed |
| D-011 | Everything's HTTP/ETP bind to all interfaces when the field is empty; the brief says localhost by default | Default bind 127.0.0.1; an empty field still means all interfaces, as in Everything | proposed |
| D-012 | QUERY2 per-item data order: header comments list SIZE before EXTENSION, bit order has EXTENSION first | Bit order. The SDK's `_Everything_GetRequestData` walks the fields in ascending bit order (EXTENSION 0x8 before SIZE 0x10) | resolved |
| D-013 | Date keywords like `last2weeks`, `thisweek` are not on the website | They are in the built-in help of 1.5.0.1424b; implement that exact grammar (DATE-004) | resolved |
| D-014 | `tag:` is an Everything alias of `tags:` (Windows property); the brief wants `tag:` for Glass Finder tags | Glass Finder tags use `gftag:` (alias `#tag` in the palette); `tag:` keeps Everything's meaning | proposed |
| D-015 | Shim `Everything64.dll` | Low priority: clients bundle the real DLL. Build only if a target tool needs it | proposed |
| D-019 | How unknown file sizes (an EFU without a `Size` column, a file whose size could not be read) affect folder sizes. The docs only say sizes can be unknown (`size:unknown`); IPC and ETP report unknown as 0xFFFFFFFFFFFFFFFF | Unknown file sizes count as 0, so a folder size is always the sum of the known sizes below it and is never unknown. Sizes an EFU gives on folder rows are ignored: folder sizes are always computed from the files. Check both against the reference copy in M3.2 (load an EFU without sizes and with folder sizes, compare `size:` results) | VERIFY |
| D-020 | Time zone of ISO 8601 dates in EFU files without an offset (the File Lists page does not say) | Read as UTC; `Z` and `+hh:mm`, `-hhmm` offsets are honoured. Check against the reference copy in M3.2 | VERIFY |
| D-021 | Exact bytes of an EFU export (the File Lists page shows only an example) | Follow voidtools' `es.exe -export-efu` (ES 1.1.1.40 source): UTF-8 without BOM, CRLF, header of the indexed standard columns with `Attributes` always present, full paths always double-quoted, folders with a trailing `\`, raw FILETIMEs, decimal attributes, empty cells for unknown values. Folder sizes are written empty (Everything's default: folder sizes not indexed). Reconstructed folders are not written | proposed |
| D-022 | EFU filename starting with one `\`: "relative to the root of the EFU file list", which the page does not define | The root of the EFU file's own location (`\a.txt` in `D:\Lists\x.efu` is `D:\a.txt`), the way Windows resolves `\a.txt` against a current folder. Paths are matched case-insensitively (simple lowercase), so `C:\Dir` and `c:\DIR` are one folder. Check both in M3.2 | VERIFY |
| D-023 | Case-insensitive matching outside ASCII (the docs say only "match case") | Per character: the simple lower-case mapping when it is one character, final sigma as sigma; the case fold alone never turns a non-ASCII character into an ASCII one (the Kelvin sign stays itself unless diacritic folding first turns it into `K`). Unpaired surrogates read as U+FFFD. Measured in M3.2c: Turkish `İ` and `ı`, `ß`, full-width letters and `ς` behave like this together with D-024 | Decided (M3.2c, oracle) |
| D-024 | What "ignore diacritics" removes | Measured in M3.2c: a character's compatibility decomposition without its combining marks, up to four characters (`é` → `e`, `ｒ` → `r`, `ﬁ` → `fi`, the ideographic space → space); combining marks are dropped; also `æ` → `ae`, `œ` → `oe`, `ø` → `o`, `ł` and `ŀ` → `l`, `đ` and `ð` → `d`, `ß` → `ss`, `ı` → `i`, `þ` → `th`, `ħ` → `h`, and U+2010, U+2011 and the en dash → `-`. Hangul stays. This fold applies with Match Case too. With Match Diacritics none of it applies (checked for `ø`, `æ`, `ł`). Wildcard patterns fold one character to one: an expansion keeps the character and marks stay (`*a?e*` finds `Straße`, `a*.txt` not `æble.txt`) | Decided (M3.2c, oracle); `ß`, `ı` and full width with Match Diacritics not measured |
| D-025 | Word boundaries for whole-word matching | Word characters are Unicode letters and digits; everything else (space, punctuation, `_`) separates words. A match must not cut a word: no word character on both sides of either edge (so `ww:data` matches `my_data.csv`, and `ww:\me` matches `C:\Users\Me`) | VERIFY |
| D-026 | An invalid `regex:` pattern (`regex:x(`) | The term becomes literal text with the same settings, like other malformed syntax; it never fails | proposed |
| D-027 | Do quotes make wildcards literal? This list (SYN-006) says so, the built-in help says `" "` only "escapes operator characters" | Follow the help: quotes escape spaces and operators, `*` and `?` stay wildcards. `no-wildcards:` (and the 1.5 entities later) make them literal | VERIFY |
| D-028 | Scope of a `?modifier:` global: SYN-018 says "the rest of the query", the help says "globally" | Text settings (`?case:` ...) and filters (`?file:`) apply to the whole query, terms before them included. Lexing switches (`?regex:`, `?no-!:`) can only act from their position on. A standalone `?case:` is not a term: `a \| ?case: b` = `a \| b` | VERIFY |
| D-029 | PATH-002 says a trailing `\` gives the exact folder; PATH-003 implies a path term is a substring of the full path | Substring of the full path: `C:\windows\media\` gives the folder's contents (everything below it), not the folder itself. Use `whole:c:\windows\media` for the folder | VERIFY |
| D-030 | What a drive term `d:` matches | A term that is exactly one letter and `:` (no wildcards, not a regex, quoted or not) matches the root named `X:` (case-insensitive) and every entry below it, root included | proposed |
| D-031 | Where `file:` and `folder:` apply | Where they are written: `file:a` filters that term, `file:<a\|b>` = files AND (a OR b), so `file:a \| b` still returns folders matching `b`. As globals they filter the whole query. Text modifiers on a group are inherited by its terms; a term's own modifiers win, then the group's, then globals, then the options | proposed |
| D-032 | When a term is matched against the full path | An explicit `path:`/`no-path:` decides; otherwise Match Path or a `\` in the text (for a regex, the escaped `\\`, per RX-004) turns it on. `no-path:` therefore overrides the `\` rule | proposed |
| D-033 | Malformed syntax | Never an error. Unknown `name:` prefixes are literal text; a stray `>` outside a group is literal; a missing `>` closes the group at the end; an unterminated quote runs to the end; `!!x` = `x`; nesting deeper than 128 makes `<` literal. A `regex:` term keeps `\|` and `<` in the pattern and ends at white space or a group-closing `>`. Measured in M3.2c: an empty operand matches everything and a negated empty operand nothing, so a `\|` at either end matches everything, and a `!` alone, at the end or followed by white space (`! report`) matches nothing | Decided in part: the `\|` and `!` rules measured (M3.2c, oracle) |
| D-034 | Literal operators (SYN-010): case and boundaries | Only uppercase `AND`, `OR`, `NOT` as whole words (white space or the end around them); `and` stays a search term. Quoted, they are text | VERIFY |
| D-035 | Which white space separates terms | ASCII white space only; other Unicode spaces (U+3000 ...) are name characters | proposed |
| D-036 | 1.4 `nofileonly:` / `nofolderonly:` (MOD-005, MOD-006) | `no` disables any modifier, so these switch the filter off (`fileonly:` / `folderonly:` switch it on) | VERIFY |
| D-037 | What "match whole filename when using wildcards" anchors for a path term | The whole full path: `c:\windows\*.exe` matches files directly in `C:\Windows`, `\*\hosts` matches nothing, `**\hosts` matches any `hosts` | proposed |
| D-038 | Tie order of the sort columns (the docs name only "Name, then Path" as the default, SORT-002) | Every order is total. Name: folders first, the collation of D-018, then the folder path folder by folder, then the name's bytes, then the entry id. Path: folder path folder by folder, then the name order. Size and date modified: the value (unknown last), then the name order. Descending reverses the whole order, ties included | Name order decided (M3.2c, oracle); the other columns are not compared |
| D-040 | Comparisons against a value with a precision (CMP-001 to CMP-004) | Sizes compare against the written value (`size:>1kb` = more than 1024 bytes, `size:1kb..2kb` ends at 2048), but a bare value covers its precision (`size:1kb` = 1024 to 2047). Dates use the whole period: `dm:>2024` = from 2025, `dm:<=2024` = through 2024, `dm:2023..2024` = both years. `f:!v` and `f:!=v` do not match unknown values; `!f:v` does. A value that cannot be read (`size:abc`, `attrib:Q`) matches nothing | VERIFY |
| D-041 | Extension of dot files and folders (FN-042) | The text after the last `.`: `.gitignore` has the extension `gitignore`. Folders and names that end with `.` match no `ext:` value, so `ext:` alone finds only files without a `.`. A value with dots compares with as many of the name's last dotted parts (`ext:tar.gz`) | Decided (M3.2c, oracle) |
| D-043 | Values of the tree functions (FN-012 to FN-016, FN-033 to FN-041, FN-046) | `parent:`, `ancestor:` compare the whole full path (a trailing `\` ignored), `sibling:` a whole name; `parent-name:`, `ancestor-name:`, `child:`, `descendant:` a part of the name (measured in M3.2c), all with wildcards (a wildcard value matches the whole name) and the term's case and diacritics settings; `location:` is a substring of the parent's path, `parent-path:` of the parent's location (the grandparent's path, measured in M3.2c). The drives count as siblings of each other in `sibling-count:` (M3.2c). An empty value means any entry (`child:` = folders with children, `parent:` = all but the drives). Child and descendant counts are unknown for files; `empty:` = folders without children; `sibling:` never matches the entry itself. `file-id:` is the NTFS file reference number, sequence number << 48 \| record number | VERIFY; the name functions, `parent-path:` and root siblings measured (M3.2c) |
| D-042 | Meaning of relative dates and the locale (DATE-002 to DATE-004, DATE-007) | `this<unit>` = the calendar unit containing now; `last[N]<unit>` / `prev` / `previous` = the N whole units before it; `next` / `coming` = the N after it; `past[N]<unit>`, `in-the-last-`, `N<unit>` = from now minus N units to now. A month name is that month of this year, a weekday the most recent one (today included). The app takes the week start and the `a/b/c` order from the Windows locale (M3.1c, read once at start); without it (tests, other platforms) weeks start on Monday and dates are day-month-year | VERIFY |
| D-044 | Date parts, wildcard dates, durations, `metric:` (FN-001 to FN-003, DATE-008, DATE-015 to DATE-019, MOD-026) | Parts are read in local time at the instant's own offset. `dmdow:` numbers run from 0 (Sunday) to 6; `dmhour:` takes `10am`, `12am` = 0; `dmdate:` values cover their day; `dmtime:` values are points, so `dmtime:9am..5pm` ends at 17:00:00 (measured in M3.2c); the others are exact; `dmday:` takes ordinal suffixes. Dates from the year 10000 have no parts. A wildcard date fixes the fields it writes as parts (`*-12-25T10:30` = month, day and that minute); a wildcard in the hour with fixed minutes, or a comparison, matches nothing. Durations cover the precision of their last field (`5m` = 5:00 to 5:59), a year is 365 days and a month 30. `metric:` makes `k` to `eb` powers of 1000 but leaves `kib` to `eib` and the named sizes alone | VERIFY |
| D-045 | Modifiers, entities and macros of M3.1d (SYN-009, SYN-011, SYN-014, WC-006, WC-008, OPT-005 to OPT-008, MOD-027, MOD-039, FLT-002) | `ignore-punctuation:` drops ASCII punctuation but `\`, the General Punctuation block, CJK punctuation and the full-width ASCII forms; `ignore-whitespace:` drops Unicode white space; both apply to the name (or path) and the term before matching, and word edges are judged on the folded text. `prefix:`/`suffix:` require a word edge at the start/end only. The extended wildcards need an explicit `wildcards:`; there `\` escapes the next character (`\\` is the path separator) and a term matches the whole name even without a wildcard (measured in M3.2c). Entity names ignore case; their characters are always literal. `?and-precedence:`/`?or-precedence:` apply to the whole query wherever they stand; `no-reorder:` changes the evaluation order, never the results. `ascii:`, `utf8:`, `global:`, `no-fast-regex:` are accepted with no effect. A macro with a value ANDs it (`audio:song`) | VERIFY |
| D-046 | The property catalog of M3.1e (PARITY 1.10, FN-040, COL-003) | Generated from `Everything3.h` and `property_name_to_id_macro.h` of ES 1.1.1.40: 418 properties, 572 names, all distinct after ASCII lower case without `-`. Names are read after the function table and the modifiers (`path:` stays a modifier); one-character names (`a:` to `f:` = columns, `0:` to `9:` = captures) are not functions, so drive letters keep working. A property's kind follows its value type, and for 64-bit values its name: `DATE_*` dates, `LENGTH` and `TOTAL_EDITING_TIME` durations, `*SIZE*` sizes. Until values are gathered (M3.7), a property the engine does not compute is unknown for every entry: `width:unknown` matches everything, every other readable value nothing, an unreadable value and text properties nothing. `$property:` in a `sibling:` value is the entry's own value as literal text; a property without a value expands to nothing; regex values are not substituted. Measured in M3.2c: Everything, reading a file list, matches nothing for `width:unknown`, `length:unknown` and `size-on-disk:unknown`; Glass Finder keeps its rule (recorded in `oracle/differences.txt`). Roots are siblings of each other; `long-name:` matches nothing, as in Everything. VERIFY: the display name chosen for each id. |
| D-047 | How the engine is compared with Everything (M3.2, ARCHITECTURE 11.1) | The oracle tree (20 000 synthetic entries and probe entries under `P:`) is one EFU file list that a separate Everything instance indexes as its only content; 660 corpus queries go over the IPC3 pipe with the Search menu toggles as search flags, sorted by name; results are compared as sets of rows, Everything's order is kept for D-018 and D-038. Queries that depend on the clock or the date order are left out. Every difference is either listed in `oracle/differences.txt` with its decision or fails the test | Decided. M3.2b: Everything 1.5.0.1424 indexed all 20 089 rows of the file list and answered all 660 queries; 149 differed. M3.2c: 136 resolved in the engine; 13 recorded as decisions (D-046, D-049) |
| D-048 | Function values Everything reads in its own way (FN-001 to FN-016, ATTR-002, FN-031, FN-042) | Measured in M3.2c: a size, count or date value that cannot be read is 0 (`size:abc` = `size:0`, `depth:abc` finds the drives, `dm:>*-1` every date); date parts and durations that cannot be read match nothing (not measured). A `!` inside an `attrib:` value is ignored (`attrib:!A` = `attrib:A`; `!attrib:A` negates). `stem:` alone finds the entries with a stem (not `.profile`) | Decided (M3.2c, oracle) |
| D-049 | `$property:` substitution in `sibling:` (FN-040, FN-091) | Everything 1.5.0.1424 finds nothing for `sibling:$stem:.raw` and the other `$property:` forms. Glass Finder keeps the substitution the documentation describes; the 10 corpus queries are recorded in `oracle/differences.txt` | Decided (M3.2c): differs from the reference build on purpose |
| D-050 | Format of the lists (FLT-011, BM-001, HIST-005, HIST-006; the filters and bookmarks pages are 404) | CSV as Everything 1.5 writes it, with the column names found in its binary: columns are read by header name (case, spaces, `-` and `_` ignored; 1.4 names such as `Sort Ascending` accepted), Everything's names are written, the header is not quoted, text fields are, lines end with CRLF, UTF-8 without BOM. Columns Glass Finder does not use are kept per bookmark. A keyboard shortcut is stored as text (`Ctrl+Shift+1`); a numeric one reads as none. Dates are FILETIME. Files live in `%APPDATA%\GlassFinder`, beside `GlassFinder.ini`, whose keys are Everything's (`search_history_enabled`, ...) | resolved |
| D-051 | How filters and macros combine with the search (FLT-006, SYN-017, BM-003) | A filter is ANDed with the search and its terms are not highlighted; its own match settings apply to its text only. Macros of the lists (`Macros.csv` first, then filters', then bookmarks') win over the built-in macros and functions of the same name, not over modifiers; `::name:` keeps the built-in meaning. `$param:` in a macro is replaced by the value; without it a value is ANDed (`name:value` = `<macro> value`). Nothing is expanded in quotes, after `regex:` or after a `*` modifier; expansion stops at depth 8 and does not expand a macro inside itself | resolved (the OR of FLT-006 is VERIFY) |
| D-052 | Results view details (COL, SORT) | Folders come first in the name order only; `sort_mix` mixes them. A sort that has no saved order compares values, unknown values last in both directions, ties by the name order. The Type column shows "File folder", "&lt;EXT&gt; File" or "File" until shell types are read; `type:` searches stay unknown. Columns are saved as `columns=name:280,path:400,...` (Everything's `column_*` keys are per column number and are not read). `size_format` is 0 Auto, 1 Bytes, 2 KB (the default), 3 MB. No sort animation | resolved |
| D-053 | Editable keyboard shortcuts | Commands have ids (`search.matchCase`, `sort.size`, ...) and Everything's default keys; changes are saved as `keyboard_shortcuts=id=Ctrl+X;F3|id2=` with only the changed commands. Assigning a key that another command uses takes it from that command. The movement keys are fixed. Everything's numeric key codes in its INI are not read | resolved |
| D-054 | File actions (ACT) | Copy, move and delete go through `SHFileOperationW`, so the shell shows its own progress, conflict and confirmation dialogs and Explorer's undo sees them. Undo records only items whose target did not exist before (and, for a move, whose source is gone), so it never deletes or moves back a file that was there before; undo of a copy moves the copies to the Recycle Bin; a delete to the Recycle Bin is not undone by Glass Finder. Open commands: `$exec(...)` or a plain command line, `%1` and `$filename` replaced by the quoted path, the path appended when neither is there. Export writes raw values: sizes in bytes, dates as ISO 8601 UTC, durations in seconds; UTF-8 with CRLF, with a byte order mark for CSV, TSV and M3U8 (VERIFY against Everything's export) | resolved (export format VERIFY) |
| D-055 | Options (OPTS) | The Options dialog is drawn from one list in `options.rs` (key, page, kind, the milestone for settings not acted on yet, restart); the UI and the server check every value; an invalid value saves nothing. Keys use Everything's names where its binary has them; Glass Finder's own where it does not: `search_delay`, `theme` (0 user default, 1 dark, 2 light), `font_size`, `accent_color`, `context_menu_open_path`, `context_menu_copy_full_path`, `context_menu_copy_name`, `context_menu_set_run_count` (1 show, 2 with Shift, 0 hide), `run_on_system_startup`, `folder_context_menu`, `start_menu_shortcuts`, `desktop_shortcut`, `url_protocol`, `efu_association`. Defaults: search as you type on, delay 0 ms, select the search on click on, wildcards match the whole name on, double-click path on, single-click tray on (as in M1), mouseover on, theme user default, font 13 px, toggle hotkey Ctrl+Alt+Space. Rows are always selected whole (`full_row_select` greyed). Check for updates is greyed: there is no update server. Settings export writes the INI keys only. | resolved (Everything's own names for these keys VERIFY) |
| D-056 | Indexing options (IDX, EXC) | Drives are chosen by family (NTFS, ReFS, FAT and exFAT, network) and kind with Everything's `auto_include_*` keys, and per drive with `ntfs_volume_paths` and `ntfs_volume_includes` (`refs_`, `fat_` alike; Everything keys its volumes by GUID, VERIFY). Defaults: fixed NTFS on, everything else off (so fixed FAT drives, crawled before M3.7, are no longer indexed by default). A folder index is a root named by its full path (`D:\Projects`). File lists join as their own roots, so an item both on a volume and in a list shows twice. Exclusion filters: a `\` in the filter means the full path, otherwise the name; `regex:` filters are case-insensitive. Volumes the service serves are followed; the rest, the folder indexes and the file lists are read at each run (start, a changed setting, Rebuild) and after a journal replay. Excluding hidden or system items reads the attributes even with the attributes column off. | resolved (key names VERIFY) |
| D-057 | Monitoring and rescans (IDX-021 to IDX-023, IDX-031, IDX-033) | Sources other than the served volumes (folder indexes, file lists, drives Glass Finder crawls itself) each keep their roots in the live index and are read again on their own: on a watched change (`ReadDirectoryChangesW`; a full buffer always means a reread, since the changes are lost), on their schedule or on Rescan Now. A reread replaces the source's roots in the live store and is published like journal changes. NTFS drives crawled without the service are not watched: a crawl of a whole NTFS drive is too slow to repeat on changes, and the service follows the journal. The schedule keys `folder_update_types` (0 never, 1 daily at `folder_update_ats`, 2 every `folder_update_intervals` in `folder_update_interval_types` 0 minutes or 1 hours) and `*_volume_monitors` follow the `folder_*` and `*_volume_*` pattern of Everything's INI; the exact names are not confirmed. Each start reads the extra sources again, which also runs a missed rescan | resolved (key names VERIFY) |
| D-058 | File lists outside the index (EFU-008, EFU-010) | An opened file list replaces the index for searching only: the index stays live underneath, its changes do not rerun the search while the list is open, and closing the list searches the index again. The list is read with every column it can hold. The File List Editor keeps its rows as they are, in order and with repeats, and writes them in es.exe's EFU format; other formats are written from a store read back from those rows, so a repeated path is exported once. Add Folder lists the folder and everything below it (links to folders are listed, not followed) | resolved |
| D-059 | Recent changes, the index journal and pausing (IDX-047 to IDX-049) | Both are filled from the changes the live updates apply, one entry per change, classified by what applying it did (created, deleted, moved, renamed, modified). They live in memory with the running index: recent changes by entry (remapped when the store is compacted, published with each update), the journal as a list cut to `journal_max_size` KB from the oldest end. Neither is written to disk yet, so a restart starts them empty. Pausing stops publishing only; the store, the journal and the saved index keep up. The defaults (`index_recent_changes` 1, `journal` 1, `journal_max_size` 1024) are not confirmed against Everything | resolved (defaults VERIFY) |
| D-039 | What exactly is highlighted (Highlighting page: "matched text") | Every occurrence of each term's literal text, with the term's case and diacritic folding, for terms outside a NOT; for a wildcard term each literal piece between the wildcards (anchored pieces only at the anchor); whole-word terms only at word edges; `regex:` terms their matches. Name terms in the name column, path terms (`path:`, text with `\`) in both columns. Shown bold | VERIFY |

## 16. Not implemented (N/A)

| ID | Feature | Reason |
|---|---|---|
| N/A-01 | Everything plugin DLL interface (Plugins page) | Proprietary ABI. HTTP and ETP are built in instead of plugins. Glass Finder has its own action system |
| N/A-02 | Quick Launch shortcut (IPC 101/201/301) | Quick Launch does not exist on Windows 10/11. IPC commands answer "not present" |
| N/A-03 | 32-bit x86 build | Brief: x64 (arm64 optional) |
| N/A-04 | Language packs and `-install-language` | English first; strings are externalised so packs can be added later. `localization_strings` overrides are supported |
| N/A-05 | Floppy disk volumes | Obsolete hardware |
| N/A-06 | Everything Server protocol and Network Indexes (port 14630) | Proprietary and undocumented. Glass Finder's remote access (REST/WebSocket) covers the use case |
| N/A-07 | Reading Everything's binary `.db` files | Undocumented format. EFU import covers migration |
| N/A-08 | Update checks against voidtools | Glass Finder has its own signed update channel |
| N/A-09 | `system-index:` (Windows Search AQS) | Deferred, not dropped: needs Windows Search OLE DB; revisit in Phase 5 |
| N/A-10 | `-index-as-admin` as a separate process | Mapped to the Glass Finder service; the switch is accepted and starts the service in the user session |

Note: N/A-09 and N/A-10 are "different implementation", not "missing". Items move out of this table if a real need appears.
