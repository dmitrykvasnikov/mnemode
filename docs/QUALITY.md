# Stress, recovery and terminal accessibility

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

The release reviewer should repeat these commands against the packaged candidate and profile the time spent reading source digests and decoding projections before changing the search path. The Linux packaging session should record Debian and Arch separately. No Debian, other architectures, network mounts, physical power cuts, desktop clipboard providers, real terminal emulator rendering, screen readers or measured visual contrast were verified here. A tester with an assistive setup should run the [keyboard tour](COMMANDS.md#keyboard-tour) with color off and check focus announcements, selection, clipping and draft recovery. Any reproducible silent loss or broken recovery stops release.
