# Stress, recovery and terminal accessibility

## R03 · Search and switch latency

25–26 December 2026 · [R03](../tasks/R03.md) · [W3 and W12](ACCEPTANCE.md) · [Original finding](RELEASE-REVIEW.md#w12-measurements)

**Setup.** Both runs used the same Intel Core i5-4570S at 2.90 GHz, four cores, schedutil, 7.7 GiB RAM, 10 GiB swap and WDC WDS100T2B0A SSD on local ext4. Arch Linux rolling, Linux 7.3.10-arch1-1 x86-64, Rust and Cargo 1.96.0, Python 3.14.10, bundled SQLite. Other applications remained open. No concurrent benchmarks, builds or test suites during the timed runs. Both optimized binaries were extracted from Linux preview archives. The baseline was R02 on `f54e26f` (executable SHA-256 `bd861f49ac44f792bb2145dd925eb86656222d9f1ff7c7b49828f3b31aff1e4d`). R03 used executable SHA-256 `fdfad71718431fc1b00fcbc6f14ea2360583a39aebf36d543ef0383a1efcbfaf`.

Run from the project root for each revision with locked crates available. Keep each extracted binary under its own directory. Use the R03 [scale driver](../tests/scale.py) for the additional opening series on both binaries.

```sh
set -eu
CARGO_NET_OFFLINE=true ./build.sh
out=$(mktemp -d "$PWD/target/R03-run.XXXXXX")
tar -xzf target/dist/mnemode-0.1.0-preview-linux-x86_64.tar.gz --strip-components=1 -C "$out"
bin="$out/bin/mnemode"
sha256sum "$bin" Cargo.lock
python3 -B tests/knowledge_smoke.py "$bin"
for size in 1000 10000
do
  TMPDIR="$PWD/target" python3 -B tests/scale.py "$bin" "$size"
done
for size in 1000 10000
do
  TMPDIR="$PWD/target" python3 -B tests/scale.py "$bin" "$size" --open-picker
done
```

**Method.** Same seed 35059, Markdown sizes, 80×24 PTY, sample mix and nearest-rank percentiles as the [reference measurements](#w12--reference-measurements). Each size used fresh private directories. Cold Home and the first usable search result each start in a new process without a published index. The kernel could cache the new files. Each row below is one observation per build and size. Peak child RSS covers the main W12 run.

| Operation | 1k before | 1k R03 | 10k before | 10k R03 |
|---|---:|---:|---:|---:|
| Cold Home, ms | 57.27 | 61.09 | 560.83 | 489.27 |
| Cold find with passage, ms | 428.52 | 444.47 | 3,325.79 | 3,374.43 |
| Rebuild, ms | 429.34 | 428.93 | 3,386.83 | 3,441.54 |
| SIGINT to exit at 100 files, ms | 1.65 | 1.86 | 4.00 | 2.06 |
| First Ctrl+P, ms | 49.28 | 8.18 | 474.84 | 59.26 |
| Peak child RSS, KiB | 33,356 | 33,860 | 108,876 | 108,216 |

**Warm p50 / p95 in milliseconds.** Discard five warm-ups per 100-sample series. CLI times include process launch, validation, JSON output and exit. The separate opening run rebuilds first, then repeats Ctrl+P to the empty picker and closes it between measurements. Filtering times run from paste to the first matching ID in an already open picker. Typing measures each of 20 consecutive Cyrillic keys to PTY echo in the long Inbox.

| Path | n | 1k before | 1k R03 | 10k before | 10k R03 |
|---|---:|---:|---:|---:|---:|
| CLI `switch list` | 100 | 102.23 / 111.42 | 11.15 / 14.45 | 950.29 / 1,016.81 | 70.38 / 82.55 |
| Ctrl+P opening | 100 | 48.47 / 53.26 | 9.09 / 12.01 | 474.31 / 498.37 | 64.43 / 83.87 |
| Picker filtering | 100 | 0.52 / 0.71 | 0.55 / 0.71 | 2.89 / 3.60 | 1.57 / 1.99 |
| CLI `find` | 100 | 57.33 / 62.45 | 17.35 / 25.80 | 427.46 / 457.20 | 78.67 / 89.39 |
| Inbox typing | 20 | 30.05 / 32.16 | 31.44 / 33.38 | 29.69 / 37.14 | 29.86 / 31.30 |

**Decision 59.** At 10k the warm p95s for CLI switch (82.55 ms), picker opening (83.87 ms) and filtering (1.99 ms) were all below 100 ms. CLI find returned a usable passage in 89.39 ms at p95, below 300 ms. No remaining miss on these paths requires an exception.

**Opening timer correction.** An initial repeated-opening driver reported 508.70 ms before and 104.32 ms after at 10k p95. It timed Python replaying the entire PTY transcript to verify the screen on every repetition. The corrected driver measures from Ctrl+P to the new `Esc Return` footer bytes drawn after the results, then verifies the title and empty list outside the timer. On R03 at 10k, screen verification alone grew from 0.48 ms on the first opening to 38.04 ms on the last. Both builds were rerun with the corrected driver. The single observation in the original W12 run still includes screen verification.

### Where the time went

Separate optimized diagnostic builds used temporary `std::time::Instant` probes. For each size, rebuild the scale fixture, then alternate `switch list QUERY --json` and `find QUERY --json` with the first 12 query pairs from `tests/scale.py`. Discard three pairs and report the median of nine per phase in milliseconds. Startup runs from entering the CLI to dispatch. The end-to-end tables above also include process creation, output, private history work where applicable and teardown. Independent phase medians need not add to a total.

| CLI phase | 1k before | 1k R03 | 10k before | 10k R03 |
|---|---:|---:|---:|---:|
| Switch startup | 0.549 | 0.513 | 0.534 | 0.520 |
| Switch extra Inbox scan | 47.971 | — | 456.482 | — |
| Switch catalog read, checksum and decode | — | 2.266 | — | 22.985 |
| Switch source validation | 46.909 | 4.258 | 447.601 | 34.161 |
| Switch candidate preparation | 1.400 | 0.134 | 13.261 | 0.659 |
| Switch ranking | 0.124 | 0.134 | 2.307 | 1.272 |
| Find startup | 0.540 | 0.562 | 0.505 | 0.526 |
| Find inventory or catalog read and decode | 21.000 | 2.256 | 187.839 | 23.164 |
| Find source validation | 13.157 | 4.228 | 130.100 | 31.881 |
| Find full inventory summary | 3.740 | — | 45.046 | — |
| Find FTS lookup, predicates and passage evaluation together | 0.507 | — | 1.766 | — |
| Find predicate compilation and FTS lookup | — | 0.220 | — | 0.247 |
| Find candidate projection read and decode | — | 0.057 | — | 0.058 |
| Find evaluation including passage verification | — | 0.188 | — | 0.192 |

The old CLI parsed every note to check Inbox and again to prepare ranking. The [switcher](../src/app/discovery.rs) now checks Inbox as part of the same inventory. Schema 8 stores [a compact catalog](../src/index/catalog.rs) in the SQLite transaction for clean inventories. Both discovery paths check its digest, the companion, paths and full source checksums, using up to four concurrent reads for large directories. For eligible [queries](../src/index/query.rs), each OR branch contributes its smallest required full-text candidate set. Only those candidate projections are decoded. The original predicates and ranking still apply. The selected passage is checked against source bytes again.

**W3 and recovery.** Both binaries passed the [knowledge test](../tests/knowledge_smoke.py) with duplicate Monad titles in separate folders, shared Cyrillic aliases, fuzzy queries, exact IDs, quoted text with a folder filter, passage navigation and a saved query that reflected edits. The added test compared ordered CLI rows and snippets before and after removing SQLite, changed a Cyrillic title and passage at equal byte length with the original mtime restored, refused the stale jump and rejected a deleted picker target. The [native tests](../tests/cli.rs) also cover a damaged catalog, a duplicate ID in Trash, a nested rename, a hard link and old cache schemas. At both W12 sizes, both binaries returned 130 with empty stdout and unchanged cache digest on rebuild cancellation, detected an equal-length token edit and preserved all 20 typed characters through save, restart and search.

**Limits.** The 10k cold first result still took 3.37 seconds and rebuild took 3.44 seconds. A missing or stale catalog sends the switcher to a direct scan. Search reconciles changes or rebuilds a missing index. Field-only queries, relationship lookups and incomplete coverage still use the full inventory. The warm timings cover selective results on this host. They exclude editor activation after Enter, physical display latency, competing writers and broad searches. [R04](../tasks/R04.md) covers progress and cancellation. The release remains on hold.

## Task 35 · Original audit

23 December 2026 · [Task 35](../tasks/35.md) · [W11 and W12](ACCEPTANCE.md) · [Decision 59](../Mnemode-roadmap.md#decision-59--quality-and-scale)

**W11 passed.** The tested interruptions left both edits recoverable and no partial or duplicate replay after recovery. No silent loss was reproduced. **W12 was measured at both reference sizes.** At 10,000 notes, filtering the open switcher met its planning target. CLI switching and full-text search missed theirs. Release acceptance remains open.

## Reference setup

- Arch Linux rolling, Linux 7.3.9-arch1-1 x86-64. Intel Core i5-4570S at 2.90 GHz, four cores and four threads, schedutil governor. 7.7 GiB RAM and 10 GiB swap. The benchmark ran on local ext4 on a WDC WDS100T2B0A SSD. Other applications were running. No CPU pinning, cache drop or simulated network.
- Rust and Cargo 1.96.0, Python 3.14.10, bundled SQLite, frozen [lockfile](../Cargo.lock). Release binary based on `2ba0900` with Task 35 changes. SHA-256 `f7d4812b3deac4ac67184382c1756941fabec9a93b7b4d713905eba46a731848` for the two reference sizes.
- Tests use disposable libraries, private XDG directories and Linux pseudo-terminals with `TERM=xterm-256color` and `LANG=C.UTF-8`. The timing run used 80×24. Its generated files and SQLite cache lived under the ignored build directory. Deleting a fixture also deletes its private state.

## Reproduce the checks

Use the [build prerequisites](BUILD.md#prepare-the-build-environment) and Python 3.11 or later. Run from the repository root with assertions enabled. Keep the two timed runs separate from each other and from other builds and tests. The scale driver generates and removes its own fixtures. Each invocation prints milliseconds and peak child RSS in KiB.

```sh
export CARGO_TARGET_DIR=target/09
cargo build --frozen --release -j 3
bin="$CARGO_TARGET_DIR/release/mnemode"
TMPDIR="$PWD/target" python3 tests/scale.py "$bin" 1000
TMPDIR="$PWD/target" python3 tests/scale.py "$bin" 10000

cargo test --frozen --lib store::crash_tests
cargo test --frozen --lib an_interrupted_rebuild
cargo test --frozen --test library polling_tracks
for test in recovery narrow contract knowledge preferences
do
  python3 "tests/${test}_smoke.py" "$bin"
done
```

## W12 · Reference measurements

[Generator and timer](../tests/scale.py) use seed 35059. Each size includes Inbox and ten occupied folders in total, plus an empty Templates folder. Groups of notes share Cyrillic titles across different folders. Each note has two tags, one anchored heading and five links to five other IDs, including one section link. Each body contains a unique probe and 1–16 lines chosen from English, Russian and mixed text with a decomposed accent and a wide glyph. Inbox has 3,072 repeated lines. Doctor checks coverage, note count and diagnostics before the warm runs.

| Notes | Markdown bytes | File bytes, min / middle / max |
|---:|---:|---:|
| 1,000 | 780,828 | 317 / 626 / 147,729 |
| 10,000 | 6,509,513 | 317 / 625 / 147,729 |

**Single observations.** Cold means a fresh application process with no published Mnemode index. The kernel could cache recently generated files. Home measures PTY setup through visible Inbox and quit controls. The first `find` is a separate fresh process with no database. It includes building the index and returning the one usable JSON hit with a passage in the long document. Rebuild replaces that index. Peak memory is Linux `RUSAGE_CHILDREN.ru_maxrss` for the most memory-intensive child across the whole run at that size.

| Operation | 1,000 | 10,000 |
|---|---:|---:|
| Cold Home | 61.79 ms | 498.49 ms |
| Cold first full-text result | 422.81 ms | 3,290.04 ms |
| Explicit rebuild | 384.26 ms | 3,303.80 ms |
| Rebuild cancellation to exit | 1.56 ms | 2.14 ms |
| Ctrl+P to open picker | 48.53 ms | 462.42 ms |
| Peak child RSS | 33,460 KiB | 108,856 KiB |

**Warm distributions in milliseconds.** Discard five warm-ups per query path. Use 100 distinct sampled note IDs per path, alternating full IDs, repeated titles and fuzzy Cyrillic abbreviations for switching. Full-text reads alternate a unique body token, a quoted Russian phrase with that token, and a token with a tag filter. Each returns one matching note with passage coordinates. Timings use a monotonic performance counter and nearest-rank percentiles. Values exclude fixture generation and Python JSON decoding.

| Notes | Measured path | n | Min | p50 | p95 | Max |
|---:|---|---:|---:|---:|---:|---:|
| 1,000 | Open picker · paste to first matching row ID | 100 | 0.42 | 0.49 | 0.88 | 1.92 |
| 1,000 | CLI `switch list --json` | 100 | 94.71 | 98.55 | 105.13 | 108.37 |
| 1,000 | CLI `find --json` | 100 | 50.33 | 56.46 | 60.39 | 62.54 |
| 1,000 | Long Inbox · key to visible character | 20 | 27.14 | 29.32 | 30.99 | 32.92 |
| 10,000 | Open picker · paste to first matching row ID | 100 | 1.82 | 2.67 | 3.43 | 3.78 |
| 10,000 | CLI `switch list --json` | 100 | 913.41 | 930.82 | 963.40 | 1,000.33 |
| 10,000 | CLI `find --json` | 100 | 413.22 | 424.49 | 437.40 | 505.10 |
| 10,000 | Long Inbox · key to visible character | 20 | 26.35 | 29.29 | 30.22 | 32.43 |

The terminal picker is opened once and cleared between queries. The CLI rows include process launch, source checks, full output and exit, with an existing index and warm filesystem. `switch list` scans source on open and again for ranking. `find` reads cached projections, checks source digests and verifies the matching passage. Each typed Cyrillic key is sent after the preceding character appears on the PTY. The test saves, reopens and compares the full body and searches for the inserted text. PTY output excludes emulator drawing and monitor latency.

**Decision 59 targets.** Only filtering an already open picker met the 10,000-note warm switch target of p95 below 100 ms. A warm CLI invocation missed it at 963.40 ms. The single picker opening alone also exceeded 100 ms. No claim of sub-100 ms navigation through opening a note. Warm full-text results missed the p95 target below 300 ms at 437.40 ms. These are planning targets. The measurements establish a baseline for release review.

**Why typing stalled.** A preliminary 10,000-note release probe on tmpfs measured p50 885.57 ms and p95 908.26 ms over 20 long-note keystrokes. The editor was parsing every header at each 400 ms poll and scheduling the next check from the start of the previous one. An overdue poll could run again on every input. The [editor](../src/tui/note.rs) now schedules from completion and [compares the open file](../src/app.rs) before falling back to ID lookup. The [switcher](../src/app/discovery.rs) snapshots ranking fields once per opening and rechecks the chosen ID, title and folder before navigation. Repeating the 20-key probe on tmpfs after the fixes measured p50 21.89 ms and p95 23.32 ms. These two diagnostic runs used a shorter query loop before typing. The reference table uses ext4 and the full 100-query loop.

**Cancellation and freshness.** At both sizes the driver waited for the 100-file progress message on stderr, sent SIGINT, verified exit 130 and empty stdout, compared the published SQLite SHA-256 and confirmed current status. It also replaced a body token outside Mnemode with another of the same length. The old query lost its hit and the new query found the right ID. The [index test](../src/index/tests.rs) changes a file during verification and separately cancels at verification. Both leave the last published database intact.

### Exploratory 100,000-note trial

The following optional Bash command caps virtual memory per process in a subshell. It needs extra scratch space for two databases and 100,000 files.

```sh
(ulimit -v 1835008; TMPDIR="$PWD/target" python3 tests/scale.py "$bin" 100000)
```

One development release run after the editor polling change and before the picker change used the same generator on ext4. It completed with 63,758,963 Markdown bytes and 500,000 links. Cold Home took 4,764.68 ms, first full-text result 39,001.69 ms and rebuild 42,039.24 ms. SIGINT at the 100-file progress report returned 130 in 8.75 ms with the old cache intact. Doctor reported complete coverage without issues. Peak child RSS was 908,976 KiB. No warm distribution, editing or target comparison at this size. The trial overlapped other development work.

## W11 · Competing edits and interruptions

The [recovery driver](../tests/recovery_smoke.py) runs two live editors against one fresh Inbox. Both checkpoint different Cyrillic edits before either saves. Ctrl+S in the first commits one revision. Ctrl+S in the second leaves a conflict. Two fresh terminal processes inspect the draft and disk views and keep the draft. The test compares the exact saved source, revision listing, both checkpoint images and their SHA-256 values on each restart. Ctrl+N then creates a second note containing the competing text and retires the draft.

The same suite covers a clean buffer reloading an external edit, a dirty buffer interrupted by CLI capture, a killed editor, disabled private storage, damaged checkpoints and failed exit saves. Two [concurrent CLI captures](../tests/cli.rs) each appear once. With a held external file descriptor, a late append survives separately in the retained hidden `.old` file across two reopens. It requires manual comparison. It does not enter the current note, retained revision or regular backup. Preserve hidden files before investigating a suspected conflict.

The [store tests](../src/store/crash_tests.rs) use test-only barriers and SIGKILL on real writers. The three-note edit covers 25 stops during publication and 18 further interruptions of rollback or forward recovery. A continuing reader and two new handles compare whole note sources and revision membership. The forward-recovery cases reconstruct known opposite slots to force recovery work. For a linked section transfer, six stops cover each of the three note publications, history, temporary marker and commit. One case kills rollback too. Two fresh recovery processes per stop must leave no pending journal. The test checks the old sources before commit or the remapped anchor, both incoming references and one new revision after commit, then verifies exact undo.

**Low space.** The test build writes half of `prepared.json` or `marker.tmp` and returns `StorageFull` in the affected thread. The former leaves original live notes and unclaimed staging. The latter leaves the new files visible to an external observer, with no committed marker. Two ordinary opens restore or retain the entire previous group, including history. A deliberate retry adds one group. The error now names the failed write and tells the user to free space and check saved work before retrying. Follow [interrupted-write recovery](BUILD.md#recover-an-interrupted-library-write). This simulation did not exhaust a real volume or test a controller losing acknowledged writes.

## Terminal accessibility

- The [small-screen test](../tests/narrow_smoke.py) starts in a fresh empty Inbox with color disabled. At 24×7 it scrolls through a multiline paste containing Cyrillic, a combining accent and a wide character, verifies saved bytes, finds the first line and returns to the last. At 40×10 it checks single-pane focus with F6. At 32×8 it compares a conflict, resizes to 80×24 and keeps both versions after reopening.
- Before the fix a 24×7 footer ended in a lone `C` and the saved status disappeared beyond the right edge. A 32×8 conflict hid the keep shortcut. Shorter hints and a second status line at seven rows expose those actions. Widen the terminal to see full help and long paths.
- The [contract suite](../tests/contract_smoke.py) checks conventional, Emacs and Vim profiles at 80×24 and 120×40. It checks text focus, selection across resize, the saved cursor across Scratch, save and find, keyboard tour, missing clipboard fallback and terminal mode restoration. The [knowledge test](../tests/knowledge_smoke.py) also moves a proposed destination into Templates from a second process. Enter refuses that stale choice. Reopening the picker refreshes the list.

## Limits and follow-up

Only index rebuild was timed for progress and cancellation. Startup, opening a picker and synchronous searches can still block interaction. The benchmark uses selective queries, small headers, one level of folders and a single long note. Broad searches, large attachments, long history and concurrent writers during the timing loop may cost more. The editor poll checks the open path under the recovery lock. Unrelated damage or another claimant at a different path may first surface on lookup, save or doctor. Saves still validate the authoritative inventory.

The [R03 profile](#where-the-time-went) revisits source validation and projection decoding on the packaged workflow. The Linux packaging session should record Debian and Arch separately. No Debian, other architectures, network mounts, physical power cuts, desktop clipboard providers, real terminal emulator rendering, screen readers or measured visual contrast were verified here. A tester with an assistive setup should run the [keyboard tour](COMMANDS.md#keyboard-tour) with color off and check focus announcements, selection, clipping and draft recovery. Any reproducible silent loss or broken recovery stops release.
