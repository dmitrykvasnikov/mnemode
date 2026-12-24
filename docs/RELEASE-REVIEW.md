# First release acceptance review

24 December 2026 · [Task 37](../tasks/37.md) · **HOLD**

The packaged editor, CLI and recovery checks passed W1–W11. The broader review found a gap after permanent deletion. A surviving Related notes entry can disappear from the repair workflow while still pointing at the purged ID. Long synchronous operations also lack progress and cancellation. The 10,000-note CLI missed both planning targets. No silent loss or broken restart recovery was reproduced. Keep the candidate local and wait for the [follow-ups](#manual-checks-and-release-follow-ups) before accepting the release or starting Task 38.

## Candidate and reproduction

- Clean local master `c1417068d35321088846b6b0a87933b03186cd72` (Task 36). The diff from `9d794a0` contains packaging, documentation and a shell test. Rust sources and dependencies are unchanged. Rust and Cargo 1.96.0, format v1, Cargo.lock SHA-256 `c564df92f3dcc75c804f71dc17a73de15449f39c7cf67a542415404e9dc4cfe6`.
- Build **mnemode-0.1.0-task36-linux-x86_64**. Both installed names report version 0.1.0, also used by the older build. Archive SHA-256 `ce961b04cec665109898be8838c4560638ee394a19786ef1e16a6f7edc25b8f6`. Extracted executable SHA-256 `364dab40b0414b97d0d8ce3aa41e01ddc82d83929f4706a3ef97d375dec6f933`. Both agree with [Task 36](../sessions/36.md).
- Python drivers and manual CLI checks used the extracted executable. Cargo compiled the matching source in the test profile, including test-only kill barriers. Prior package lifecycle evidence comes from Task 36. No new distribution installs or publication.

From the candidate checkout with [local artifacts](INSTALL.md#build-the-local-artifacts) and staged crates, run sequentially in Bash. All scenario libraries are disposable.

```sh
set -eu
build=mnemode-0.1.0-task36-linux-x86_64
mkdir -p target/task-37
(cd target/task-36/candidate && sha256sum -c *.sha256)
tar xf "target/task-36/candidate/$build.tar.gz" -C target/task-37
bin="target/task-37/$build/bin/mnemode"
sha256sum "$bin" Cargo.lock
"$bin" --version
export CARGO_TARGET_DIR=target/09
cargo fmt --all -- --check
cargo test --frozen -j 2
cargo clippy --frozen --all-targets -j 2 -- -D warnings
(cd examples/format-v1 && sha256sum -c SHA256SUMS)
for t in tests/*_smoke.py; do python3 -B "$t" "$bin"; done
for n in 1000 10000; do TMPDIR="$PWD/target" python3 tests/scale.py "$bin" "$n"; done
```

**Pass** · 122 native tests (27 library units, 3 binary units, 46 CLI, 35 library integration, 11 Markdown), zero failed or ignored. Formatting, Clippy, 13 golden checksums and all 18 Python smoke drivers passed.

## Observable workflows

Names below refer to `tests/NAME_smoke.py`. Native evidence comes from [CLI](../tests/cli.rs), [library](../tests/library.rs), [Markdown](../tests/markdown.rs) and [crash tests](../src/store/crash_tests.rs). Each verdict applies to the [specified exercise](ACCEPTANCE.md). The decision matrix also covers behavior outside those exercises.

| ID | Result | Observed evidence |
|---|---|---|
| W1 | Pass | terminal · two-line Cyrillic pipe, timestamped Inbox entry, find, edit, save and exact reopened bytes under the same ID. CRLF also passed. |
| W2 | Pass | knowledge · only Monad changed on rename. Followed dynamic, fixed and anchored references after heading edit. Three resolved after restore, three broken after purge. Only Category theory remained missing. See #26 for metadata. |
| W3 | Pass | knowledge · two Monad paths shared Монада. Fuzzy and ID selection, quoted folder search, stale passage refusal, jump and named search refresh passed. |
| W4 | Pass | capture · stdin, note, task, append and independent template instances. Ambiguous append refused, only explicit task listed. |
| W5 | Pass | CLI w5_transfer_then_extract_promote_and_undo_after_rebuild and transfer · remapped b2d8, checked both referrers after each rebuild, retained overview ID and reversed all three groups to exact authored bytes. |
| W6 | Pass | tasks and CLI w6 · two tasks, two local steps, both completion orders, decline and early warning. Closing the parent preserved child state. |
| W7 | Pass | attachments and CLI attachment_w7 · one digest, first detach kept bytes, last moved them to Trash, individual restore succeeded. Separate check below kept both originals. |
| W8 | Pass | import and export · nested Unicode paths, unknown header, ambiguous topic, unavailable asset, repeat import without duplication, unchanged source, resolved relative paths and labels in subtree copy. |
| W9 | Pass | backup · 44 durable files, 3 active notes, 1 template, 1 trashed note, 8 revisions, 2 tasks, 4 links. Private hashes, saved search and views matched after cache removal and rebuild. Damaged archive refused. |
| W10 | Pass | contract, preferences, workspace, narrow · three profiles at 80×24 and 120×40, popup resize, focus and cursor across Scratch, isolated libraries, clean pipes and clipboard fallback. |
| W11 | Pass | recovery · two dirty sessions, saved conflict and competing draft survived two restarts. Native linked transfer kills before and after commit recovered one whole version without duplicate replay. Interrupted recovery and simulated short writes passed. |
| W12 | Fail on CLI targets | Both measurements completed. Filtering an open picker passed. See timings below. |

## Decision evidence matrix

Numbers follow the [roadmap](../Mnemode-roadmap.md). [Coverage](COVERAGE.md) maps them to task specifications. Pass means the cited behavior worked within the stated scope. Fail identifies a missed requirement or target. Unverified identifies an outstanding test. Follow-up names below refer to work proposals, without adding tasks to the sequence.

| # | Verdict | First-release evidence and limits |
|---:|---|---|
| 1 | Pass | W1, outline and W5 · independent Markdown, foldable headings and extraction. |
| 2 | Pass | Library branch moves and deletion tests, CLI tags and aliases, knowledge · nested folders, reviewed refile, scoped facet counts and merge. |
| 3 | Pass | Library moving_an_overview and W5 · role clears on move, undo restores it and promotion sets it. |
| 4 | Pass | transfer, merge and native demotion tests · selection and subtree extraction, reviewed field choices, redirects, child relocation and exact inverse. Ambiguous Markdown boundaries refused. |
| 5 | Pass | tasks · combined folder, note, tag and state filters, source jump, completion, reopening and stale row rejection. |
| 6 | Pass | W10, editor and preferences · keyboard palette, customized profiles, controlled external editor and headless CLI. [Command map](COMMANDS.md) identifies CLI-only operations. |
| 7 | Pass | terminal, preview and export · live switch even between copied IDs, isolated drafts and results, transfer with collision report. Library path selected explicitly. |
| 8 | Fail | W3 and library title tests preserve identity and folder-local uniqueness. New-note collision reports only a path. See Collision guidance. |
| 9 | Pass | W3, CLI research views and knowledge · shared aliases show paths, reviewed prose mentions, explicit binding and fixed labels. Mentions can split across markup. |
| 10 | Pass | CLI metadata_types_lists_and_previews_round_trip and W3 · authored description or derived prose, 200-character default, per-call metadata length override and passage snippets. No persistent length preference. |
| 11 | Pass | CLI metadata types, wrong-type rejection, contract and index property-backlink tests · typed lists, empty body, definitions and recomputed references. |
| 12 | Pass | capture · copy, substitutions, defaults, blank override, independent IDs, explicit clipboard and template exclusions. Desktop providers simulated. |
| 13 | Pass | contract, knowledge and interrupted tag merge · CLI completion and editor Add tag, reviewed metadata edits leave body text alone. |
| 14 | Pass | Markdown structure tests and editor · tables, lists, emphasis, links, literal HTML and unsupported source round trip. |
| 15 | Pass | [Multilingual fixture](../tests/fixtures/structure.md) and manual CLI probe retained `$x^2$` literally. |
| 16 | Pass | Markdown callout spans and monochrome read-view unit test · text labels survive without color. |
| 17 | Pass | editor and Markdown spans · footnote round trip and source-preserving highlights. |
| 18 | Pass | editor and code unit tests · basic lexical styles, mixed line endings on copy, fenced examples excluded from discovery. |
| 19 | Pass | CLI W5 prefixes, ambiguity checks, duplicate-ID library tests and W8 collision mapping · full IDs authoritative. |
| 20 | Pass | W2, terminal and editor · current titles, fixed wording, raw IDs and refreshed fallbacks. Unsafe Markdown substitutions keep existing labels. |
| 21 | Pass | Library first_section_link and W5 · anchor creation, heading rename, collision remap and grouped undo. |
| 22 | Pass | W2 and CLI research views · distinct ranked topics, excerpts, source counts and chosen occurrence resolution. Occurrence dates unavailable from current files. |
| 23 | Pass | terminal and CLI curated_relations · one-way and reciprocal choices, incoming references independent of edits to either list. |
| 24 | Pass | knowledge and external_reference_cli · ordered URL, title and optional comment survive replacement. URLs remain inert. |
| 25 | Pass | terminal · reciprocal removal, remembered answer, override and one-way removal without prompt for active targets. See #26 after purge. |
| 26 | Fail | W2 passed for inline links. Metadata-only references bypass Broken links and a purged related target blocks removal. See Reference repair. |
| 27 | Pass | W3 · fuzzy paths and IDs, text with filters, passage jump and stale result refusal. |
| 28 | Pass | CLI switcher ranking and W3 · exact matches outrank learned choices, private recent history and bookmarks influence other results. |
| 29 | Pass | CLI find_combines_roadmap_queries_on_controlled_sources, knowledge, tasks and attachments · Boolean, date, typed and relationship filters, completion and passage output. |
| 30 | Pass | CLI named searches, contract and W3 · edit, rename and rerun against changed sources and rebuilt index. |
| 31 | Pass | W1, W4 and contract · default Inbox, alternate destinations, template, task and append from keyboard and CLI. Live clipboard covered under #54. |
| 32 | Pass | outline, transfer and W5 · navigation, fold depth, narrow, move, relevel, fuzzy refile and optional source link. Unsafe hierarchy changes refused. |
| 33 | Pass | W4, W6 · plain checkboxes stay local, explicit headings and marked rows appear globally. |
| 34 | Pass | W6 · live fractions separate from child counts, guided toggle offers completion or warns. Free typing updates counts without a dialog. |
| 35 | Pass | tasks and CLI w6 · reversible TODO/DONE headings and checkbox changes with literal TODO retained. |
| 36 | Unverified | W7 and CLI desktop helper tests cover managed and external paths, details, PNG paste and opening with controlled helpers. Live desktop pending. |
| 37 | Pass | W7 and attachment_note_trash · deduplication, last-reference transitions, history pins and separate restore. |
| 38 | Pass | workspace and knowledge · panels, focus mode, overlays, one central buffer and history navigation. |
| 39 | Pass | workspace · fuzzy list, tabs, pin, close and reopen, modified filter, Scratch recovery, competing changes and interrupted conversion. W8 excludes private files. |
| 40 | Pass | workspace, contract and knowledge · Home or create/open, sidebar inspectors, dismissed overlays and cursor return. |
| 41 | Pass | editor, outline, knowledge and preferences · styled/raw/read-only, selection and editing, folds, metadata, picker, failed and competing editor saves. |
| 42 | Unverified | narrow, editor and W10 · 24×7 to 120×40, monochrome focus, paste, combining and wide glyphs. Physical rendering and contrast pending. |
| 43 | Pass | W10 and preferences · documented subsets, mode changes, scoped overrides, active help and reset after invalid keys. |
| 44 | Pass | contract · 127 help paths and command families in [reference](COMMANDS.md). Task 36 checked both installed names and bare launch. |
| 45 | Pass | contract, terminal and CLI negative tests · plain pipes, JSON, stderr, statuses 0–4, guarded writes and explicit choices. Cancellation uses 130. |
| 46 | Pass | preferences and contract · origins, precedence, validation, reset and trusted user editor settings. |
| 47 | Pass | recovery, library retention and attachment expiry tests · idle and flush saves, drafts, coalescing, 20 distinct versions, preview and checked restore. |
| 48 | Pass | W11, CLI malformed and duplicate cases, Task 36 format 99 refusal. Held file descriptors need manual comparison as described below. |
| 49 | Pass | W2, W7, CLI trash and attachment purge tests · preview, backup option, stale refusal, restore choices and explicit expiry. Purge leaves retained history. |
| 50 | Pass | W9, preview, W12 and golden library tests · cache reconstruction, external edits, unknown fields, durable companions and private state. Reconciliation scans source digests. |
| 51 | Pass | W9 and interrupted backup/restore test · versioned checksum inventory, dependency report, fresh path, isolated private state and corrupt copy refusal. No migration exists yet. |
| 52 | Pass | W8 import · reviewed selection, second pass links, duplicate and escape diagnostics, cancellation before apply and native interruption tests. |
| 53 | Pass | W8 export · original and portable selections, identity map, missing targets and managed assets. Portable section jumps require inline HTML anchor support. |
| 54 | Unverified | [Install evidence](../sessions/36.md) on Debian 13.8 and Arch base x86-64 covers offline lifecycle and rollback on a shared kernel. Live desktop pending. |
| 55 | Pass | W3, library title comparison, CLI find and rolling calendar unit test · normalized names, precedence, folder boundaries, exclusions and ranges. UTC default, CLI zone override. |
| 56 | Pass | W2, W6, Markdown task ownership and CLI w6 · immediate children, literal code, dangling IDs and required batch choice. See #26 for repair. |
| 57 | Pass | W1, W9, W11 and [shared operations](../src/lib.rs) · local clients, readable source, one active collection, no server dependency. |
| 58 | Pass | [demo script](../examples/demo-library.sh), CLI doctor and W10 · optional isolated demo, tour, read-only stale and damaged source reports. Diagnostics can include names and paths. |
| 59 | Fail | W12 warm CLI misses, synchronous scans and incomplete cancellation. W11 and narrow passed. See Responsive operations. |
| 60 | Pass | [Owner choice](../decisions/STACK.md#owner-decision), [architecture](../decisions/ARCHITECTURE.md), [format](../decisions/FORMAT.md), [revision rules](../decisions/REVISIONS.md), [preview](PREVIEW.md) and this disposable review preserve decision order. |

## Manual checks and release follow-ups

### Reference repair

**Release defect · #26.** In a new disposable library, add one one-way relationship without any inline link. Use the extracted executable from the reproduction steps. The commands below reproduce the observed behavior. Keep the temporary directory for inspection.

```sh
(
  set -eu
  root=$(mktemp -d)
  export HOME="$root" XDG_STATE_HOME="$root/state" XDG_CACHE_HOME="$root/cache" XDG_CONFIG_HOME="$root/config"
  review_note() { "$bin" --library "$root/library" "$@"; }
  review_note library create
  a=$(review_note note new Проба --text '$x^2$')
  b=$(review_note note new Цель)
  review_note related add "$a" "$b" --one-way
  for action in move purge; do
    token=$(review_note trash preview "$action" "$b" | python3 -c 'import json,sys; print(json.load(sys.stdin)["expected"])')
    if [ "$action" = move ]; then
      review_note trash move "$b" --expect "$token"
    else
      review_note trash purge "$b" --expect "$token" --confirm
    fi
  done
  review_note related list "$a"
  review_note link broken
  review_note link missing
  review_note link backlinks "$b"
  review_note doctor --json
  review_note related remove "$a" "$b" --one-way || test "$?" = 3
  review_note show "$a"
)
```

The list retained B, both broken and missing lists returned `[]`, backlinks reported `related: true`, and doctor reported an unresolved note reference. Removal exited 3 with “no active note matches”. The body still contained literal math. [Reference filtering](../src/index/references.rs) enumerates inline occurrences for broken targets. [The terminal list](../src/tui/workspace/knowledge/links.rs) consumes the same rows. The [Trash guide](BUILD.md#move-notes-to-trash-restore-or-purge) documents the separate metadata lookup.

**Next engineering check** · add CLI and keyboard regressions for related-only, note-property-only and mixed referrers. List dangling metadata by source and field and allow reviewed removal or retargeting by the recorded ID without requiring a live target. Recheck stale edits, undo, rebuild, same-title replacements and unchanged Missing notes. Keep the inline conversion option for authored prose.

### Collision guidance

**Release defect · #8.** In a fresh library, run `note new Проба --text первая`, then `note new ПРОБА --text вторая`. The latter exited 4 naming the existing file. `note list --json` showed only Inbox and the first note. [The creation check](../src/app.rs) gives no rename, explicit merge or cancel guidance. [Branch validation](../src/app/navigation.rs) does offer that guidance. The separate merge workflow passed.

**Next engineering check** · present safe choices consistently at creation and rename. Retain proposed text for a renamed retry or a separately reviewed merge. Test cancellation leaves both sources unchanged and batch mode still refuses ambiguity.

### Responsive operations

**Release defect · #59.** Rebuild emitted progress and honoured SIGINT. The [switcher](../src/app/discovery.rs) prepares its snapshot synchronously and [search](../src/index/query.rs) waits for reconciliation and evaluation. The TUI cannot cancel those calls while blocked. Import can cancel at review after the synchronous scan. Large transfers and backups were not timed.

**Next engineering check** · measure source validation and projection decoding separately, keep fresh target validation, and give long reads progress and cancellation. Interrupt before and during verification and confirm the last good cache, no stale navigation and no partial writes. Repeat W12. The latency thresholds are planning targets. Record an explicit owner decision on any remaining misses.

### Desktop and accessibility verification

**Unverified · #36, #42, #54.** A Linux desktop tester should use a disposable profile and synthetic text and PNG on Debian and Arch. Run the [keyboard tour](COMMANDS.md#keyboard-tour) in real UTF-8 terminals with and without color. Check visible focus, contrast, screen-reader announcements, resize, selection, clipping and draft recovery. Exercise text and PNG paste and open a benign managed copy and external file in the associated viewer. Verify bytes, disable the provider and repeat the fallback. Record distribution, terminal, display protocol, provider and viewer. The current evidence uses PTYs, controlled helpers or no provider.

### Recovery boundaries and deferred scope

- W7 supplemental check used two files named один and два containing identical bytes. Imported each into a separate note, linked the first externally, detached the two managed entries in order, restored the digest with a new name and detached the external entry. Both originals and the restored managed bytes matched.
- A late write through a displaced open descriptor survives two restarts in a hidden `.old` sibling. Normal history and backup omit that late write. Stop independent writers and preserve hidden files for manual comparison. See [recovery evidence](QUALITY.md) and [backup boundaries](RECOVERY.md). Short writes and process kills do not establish physical power-loss durability. Network storage and real volume exhaustion remain untested.
- Task 36 left licensing and dependency notices for owner review before distribution. No artifact was published. Smart-folder shortcuts wait for acceptance. Advanced queries, typed relationships, agenda, extra renderers, combined attachment restore, scheduled backups, GUI, sync and broader platforms belong to the [deferred roadmap](../Mnemode-roadmap.md#after-the-first-release). They do not explain this hold.

## W12 measurements

Arch Linux, kernel 7.3.9-arch1-1 x86-64, Intel Core i5-4570S at 2.90 GHz, four logical CPUs, 7.7 GiB RAM, local ext4, Python 3.14.10, 80×24 PTY. [Scale driver](../tests/scale.py) seed 35059, repeated titles across folders, multilingual text, tags, anchors, five links per note and a 147,729-byte long Inbox. Markdown totals 780,828 and 6,509,513 bytes respectively. Same [method as Task 35](QUALITY.md). No OS cache flush. Cold runs start without a published index. Warm runs discard five warm-ups per path and use nearest-rank percentiles. Excluded an initial 10k run that overlapped the native suite.

| Measurement | 1,000 | 10,000 |
|---|---:|---:|
| Cold Home, ms | 58.91 | 518.02 |
| Cold first usable search result, ms | 406.14 | 3,311.70 |
| Explicit rebuild, ms | 376.02 | 3,304.62 |
| SIGINT to exit after 100 files, ms | 1.83 | 2.06 |
| Open picker, ms | 44.72 | 490.41 |
| Peak child RSS, KiB | 34,560 | 108,572 |
| Open picker filter, 100 queries, p50 / p95 ms | 0.50 / 0.60 | 2.75 / 3.37 |
| CLI switch, 100 queries, p50 / p95 ms | 94.61 / 101.01 | 924.60 / 987.72 |
| CLI find, 100 queries, p50 / p95 ms | 54.96 / 58.91 | 419.94 / 459.34 |
| Long Inbox, 20 Cyrillic keys to PTY echo, p50 / p95 ms | 28.49 / 30.55 | 29.39 / 30.68 |

Only filtering the already open picker met the 10k p95 switch target below 100 ms. Opening it alone took nearly half a second. CLI search exceeded the 300 ms p95 target. CLI timings include process startup, freshness checks, output and exit. Both sizes returned 130 on cancellation with empty stdout and unchanged cache digest, detected an equal-length external edit and preserved the typed text after reopening. The [100k exploratory trial](QUALITY.md#exploratory-100000-note-trial) was on an earlier build and was excluded from this candidate review.
