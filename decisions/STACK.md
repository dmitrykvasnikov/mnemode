# Task 00 · Technology comparison

**Approved · 15 December 2026.** Dmitry selected the [Rust stack](#owner-decision). The comparison below preserves the original assessment.

**Original recommendation.** Recommend **Python with Textual** at moderate confidence. The deciding bet is that one developer can reuse TextArea’s editing and testing behavior while hiding link IDs. Rust is close enough that a single failed editor experiment could reverse this advice.

**Strongest objection.** If the editor needs its own layout, hit testing and undo to display a different string from the one on disk, Python loses its main advantage. Rust offers direct control over terminal cells, parser offsets and a deployable CLI with bundled SQLite. Paying for that control up front could be cheaper than maintaining a Textual fork and a separate inline parser.

## Weighted comparison

Following the [brief](../docs/STACK-BRIEF.md), each cell shows **rating out of 5 → points**. Points = weight × rating ÷ 5. Ratings estimate fit for one maintainer, from 1 (major mismatch) through 3 (feasible with substantial work) to 5 (little custom work). The evidence below follows the same six rows. No runtime measurements. Editing, upkeep and packaging have the most uncertain scores.

| Criterion | Weight | Python | Rust | Haskell |
|---|---:|---:|---:|---:|
| Terminal editing | 25 | 4 → 20 | 3 → 15 | 2 → 10 |
| Portable storage | 20 | 4 → 16 | 4 → 16 | 3 → 12 |
| Solo upkeep | 15 | 4 → 12 | 3 → 9 | 3 → 9 |
| Markdown structure | 15 | 3 → 9 | 4 → 12 | 4 → 12 |
| Offline search and distribution | 15 | 3 → 9 | 4 → 12 | 3 → 9 |
| Future GUI and sync | 10 | 4 → 8 | 4 → 8 | 3 → 6 |
| **Total** | **100** | **74** | **72** | **58** |

With editing at 35 and GUI at 0, the weights still total 100. Python scores 74 + 8 − 8 = **74**, Rust 72 + 6 − 8 = **70**, Haskell 58 + 4 − 6 = **56**. The winner holds. But a one-grade cut to Python editing costs 5 points under the original weights, giving Rust a 72–69 lead. Even a one-grade gain in Rust upkeep alone puts it at 75. No assumption of prior Rust expertise or Haskell production experience.

## Evidence by workflow

Upstream pages and repositories checked 15 December 2026. Versions identify observed snapshots, without assuming these are the latest compatible releases. Package combinations, integration judgments and installation plans remain proposals. All three qualify for offline, headless operation with human-readable notes. Mandatory networking, opaque-only storage or a GUI dependency for capture would disqualify any candidate.

### 1 · Edit a note in the terminal

- **Python** — Textual [TextArea](https://textual.textualize.io/widgets/text_area/) provides selection, document coordinates, wrapping, undo/redo and configurable highlighting. [Pilot](https://textual.textualize.io/guide/testing/) makes key sequences and screen sizes reproducible. Cross-check rendered widths with [wcwidth](https://wcwidth.readthedocs.io/en/latest/). The open question is whether public hooks suffice for changing visible length.
- **Rust** — [Ratatui](https://docs.rs/ratatui/latest/ratatui/) with Crossterm and [ratatui-textarea 0.9.5](https://docs.rs/ratatui-textarea/latest/ratatui_textarea/) also offers selection and undo through the editor crate. Use [unicode-segmentation](https://docs.rs/unicode-segmentation/latest/unicode_segmentation/) and [unicode-width](https://docs.rs/unicode-width/latest/unicode_width/). Budget extra integration for wrapped styled spans, editor state and event routing across separate crates. This discount is tentative. Equal editor fit would put Rust first.
- **Haskell** — [Brick.Widgets.Edit](https://github.com/jtdaugherty/brick/blob/master/src/Brick/Widgets/Edit.hs) wraps text-zipper with movement and bracketed paste. [Vty](https://github.com/jtdaugherty/vty) supports custom width tables, valuable when terminals disagree. Budget for selection, history and styled wrapping because comparable built-in behavior was unverified.

For all three, keep one source buffer. Map UTF-8 ranges to graphemes and rendered cells in both directions, including hidden IDs and dynamically resolved titles. Keep folds, cursor and scroll per buffer. Route paste and resize separately from configurable default, Emacs and Vim mode commands. Test palette recovery, clipboard absence and terminal cleanup in a real pseudo-terminal. Suspend safely for a trusted external editor launched with explicit arguments, then recheck conflicts before import.

### 2 · Preserve a library through interrupted saves

- **Python** — [ruamel.yaml](https://yaml.dev/doc/ruamel.yaml/detail/) round-trip mode retains useful presentation information but can normalize indentation. Use original slices for untouched fields, with fcntl and [os](https://docs.python.org/3/library/os.html) for coordination and replacement.
- **Rust** — [yaml-edit](https://docs.rs/yaml-edit/latest/yaml_edit/) explicitly targets lossless syntax edits. Its coverage of complex YAML needs fixtures. Use [std::fs::File](https://doc.rust-lang.org/std/fs/struct.File.html) locking and sync with same-directory rename.
- **Haskell** — [HsYAML tokens](https://raw.githubusercontent.com/haskell-hvr/HsYAML/master/src/Data/YAML/Token.hs) carry byte offsets. Plan more custom span patching and verify public token access. Use [unix](https://github.com/haskell/unix) POSIX operations and a consistent advisory lock across clients.

Candidate layout for comparison only — readable Markdown filenames with stable IDs, YAML front matter, versioned JSON companions for library structure and separate JSON settings, managed files by digest, local drafts and disposable SQLite. Tasks 01–02 settle boundaries and formats. Preserve unknown fields, refuse uncertain edits and never execute imported settings.

Use a stable library lock, base digest checks and retained originals. [Advisory locks](https://man7.org/linux/man-pages/man2/flock.2.html) cannot exclude external writers. A check followed by [rename](https://man7.org/linux/man-pages/man2/rename.2.html) leaves a race. Require a tested way to retain the displaced version or save a conflict copy when uncertain. Sync staged data and [parent directories](https://man7.org/linux/man-pages/man2/fsync.2.html). Multi-note edits need a recoverable journal with repeatable recovery. Reject unsupported schemas, back up before migration and verify checksums in a fresh restore including history, Trash, companions and managed bytes. SQLite transactions alone cannot protect those files.

### 3 · Maintain, test and redistribute

- **Python** — CPython 3.11+ proposed, venv, pip, pytest and Pilot. Dmitry’s Python learning goal and fewer editor integrations favor this route. Tracebacks and headless reproductions should help debugging. [Textual releases](https://github.com/Textualize/textual/releases) show 8.2.7 in May and 8.2.8 on June 30, 2026. Pin upgrades against rendering tests. Its [manifest](https://raw.githubusercontent.com/Textualize/textual/main/pyproject.toml) lists MIT and optional native Tree-sitter dependencies.
- **Rust** — stable rustc, [Cargo](https://doc.rust-lang.org/cargo/commands/cargo-build.html), locked dependencies, cargo test and [TestBackend](https://docs.rs/ratatui/latest/ratatui/backend/struct.TestBackend.html) screen assertions. Strong compile-time checks, with more learning and debugging across widget versions. Check [Ratatui 0.30.2](https://github.com/ratatui/ratatui/releases) against the selected editor and backend. [Ratatui](https://github.com/ratatui/ratatui) and [editor](https://github.com/ratatui/ratatui-textarea) use MIT. [yaml-edit 0.3.6](https://docs.rs/crate/yaml-edit/latest) appeared October 31, 2026 with several October updates. Its [manifest](https://raw.githubusercontent.com/jelmer/yaml-edit/main/Cargo.toml) specifies Apache-2.0.
- **Haskell** — pin GHC and a [Cabal](https://cabal.readthedocs.io/en/stable/cabal-commands.html) freeze file. Use [Hspec](https://github.com/hspec/hspec) and QuickCheck for pure edit transitions and replay failures. Owner interest helps, though debugging Vty integration and resolving native dependencies cost time. [Brick manifest](https://github.com/jtdaugherty/brick/blob/master/brick.cabal) shows 2.13 and BSD3. Recent release cadence and compatibility across GHC, Brick, Vty and SQLite remain unconfirmed.

These headline licenses look workable for a permissively licensed distribution. Product license remains open. Before shipping, inventory exact transitive, native and bundled components, retain licenses, attribution and applicable NOTICE files, and replace incompatible dependencies. No full license audit or support guarantee.

### 4 · Move a linked section

- **Python** — [markdown-it-py token maps](https://markdown-it-py.readthedocs.io/en/latest/api/markdown_it.token.html) give line bounds. Use mdit-py-plugins and a source-aware scanner for exact inline spans. Ambiguous repeated text makes substring search unsafe.
- **Rust** — [pulldown-cmark 0.13.6](https://docs.rs/pulldown-cmark/latest/pulldown_cmark/struct.Parser.html) exposes an offset iterator. Event ranges ease slicing, though custom syntax inside split events needs mapping.
- **Haskell** — [commonmark and commonmark-extensions](https://github.com/jgm/commonmark-hs) with [Rangeable and SourceRange](https://raw.githubusercontent.com/jgm/commonmark-hs/master/commonmark/src/Commonmark/Types.hs) suit a custom annotated tree. Convert possibly disjoint source positions to UTF-8 carefully.

In each, test tables, strike, footnotes, checklists, callouts, highlights, wiki links and literal HTML. Exclude code spans and fences. Bound a subtree by the next equal or shallower heading. Patch original ranges, remap incoming anchors on collision, then restore cursor by identity and relative position. Refuse ambiguous boundaries.

### 5 · Pipe, search and install offline

Use [SQLite FTS5](https://www.sqlite.org/fts5.html) for passage candidates plus ordinary indexed tables for typed filters, tags and links. Parse #29 and #55 once, bind values and test Unicode normalization and case folding independently of tokenizer defaults. Rank exact IDs and titles first in a separate fuzzy switcher. Reconcile external changes and rebuild from files. Verify FTS5 by creating a temporary table on each target.

- **Python** — argparse and sqlite3, lazy-load Textual only for interactive use. Ship a wheel and pinned [offline wheelhouse](https://pip.pypa.io/en/stable/cli/pip_install/) for isolated installs. Check interpreter ABI, system SQLite and optional grammar wheels.
- **Rust** — clap and [rusqlite bundled](https://github.com/rusqlite/rusqlite). Ship a release binary per architecture built against a compatible libc. A C compiler at build time and responsibility for bundled SQLite updates buy fewer runtime dependencies.
- **Haskell** — optparse-applicative and [sqlite-simple](https://github.com/nurpax/sqlite-simple) via [direct-sqlite](https://raw.githubusercontent.com/nurpax/sqlite-simple/master/sqlite-simple.cabal). Ship a Cabal-built executable. Check SQLite build flags, libc, GMP and terminal library linkage on both targets.

Test clean Debian and Arch installs offline after staging packages, upgrades and rollback. Check command collisions, especially mn. Exercise mnemode via stdin without a display, plain or JSON stdout, stderr diagnostics and #45 exit codes. No startup or search speed inferred.

### 6 · Reuse in a GUI and later sync

Call shared product operations in process from independent CLI and TUI entry points. This avoids service startup and duplicate validation. Keep GUI dependencies optional. Python can import the core in [Tkinter](https://docs.python.org/3/library/tkinter.html), Rust can link it in [iced](https://github.com/iced-rs/iced), Haskell can reuse it via [gi-gtk](https://github.com/haskell-gi/haskell-gi) with additional GTK binding and build work. None gets editor UI reuse for free.

A different-language GUI could invoke the CLI with versioned JSON for coarse operations. This isolates dependencies but adds process startup, cancellation and protocol costs. Check identical conflict results from two clients before adding any service. Stable IDs, base versions, explicit deletes and separate private settings leave room for offline reconciliation. Sync conflicts and cross-library collisions remain future work.

## Cheapest decision-changing test

**Proposed only.** Use one disposable TextArea, one UTF-8 file and one hard-coded fixed-label link. No parser, database or application shell. At 80×24 paste two lines with Привет — café — 中 and a decomposed e + U+0301. Put `[[a7f3k9m2|Привет]]` across a wrap. Hide the ID, select and replace the middle of the label, toggle raw and styled views, resize to 120×40 and back, undo, redo, save and reopen. Compare file bytes and cursor with expected source positions. Check echo, cursor visibility and terminal modes after normal exit and a handled error.

**Pass** if only intended label bytes change, undo restores exact input, the ID stays intact, cursor and selection track the same text, terminal state returns and public APIs suffice. Keep Python. **Fail** if a reproducible mapping error requires private layout patches or replacing the editor. Lower Python editing to 3 and favor Rust, subject to the same probe there. A shared terminal width issue requires isolating the emulator before rescoring.

## Remaining checks and fallbacks

Use [acceptance scenarios](../docs/ACCEPTANCE.md) and disposable [seed copies](../examples/README.md). None run.

| Risk | Evidence needed | If it fails |
|---|---|---|
| Metadata loss or broken links | W5/W11 refile Monad laws into a b2d8 collision with unknown YAML, comments and fenced fake headings. Interrupt each replacement and recover twice. Check bytes, links and undo. | Restrict patches to proven spans, preserve originals and block unsafe refile. |
| Dirty Inbox overwritten | W1/W11 pipe Cyrillic while TUI is dirty, race an external save, interrupt and reopen offline. Both edits recoverable, capture exactly once. | Keep both versions, return conflict 4 and block release on silent loss. |
| Migration or backup damage | W9 restore valid and corrupted copies, remove index and compare digests and references. | Refuse replacement, retain old format and rebuild projections. |
| Terminal or packaging regression | W10 test all key profiles, paste, resize, missing clipboard and error exit on both distributions. | Pin working versions, ship per-target packages or replace the failing widget. |
| Search latency or startup | W12 delete index on fixed 1k/10k datasets. Record machine, cold start, rebuild, memory, key latency, cancellation and ≥100 warm queries. Target p95 under 100 ms for switcher and 300 ms for first full-text results at 10k. | Profile imports, query plans and indexing separately. Batch rebuilds or move a measured bottleneck to a worker, then remeasure. |

## Owner decision

**Rust selected by Dmitry on 15 December 2026.** His reply was “let's do it on rust”. He gave no additional conditions or personal rationale. Python/Textual and Haskell/Brick were considered and declined.

Use the compared Rust stack as the design baseline. Use stable Rust and Cargo, Ratatui with Crossterm and ratatui-textarea, unicode-segmentation and unicode-width, clap, pulldown-cmark, yaml-edit, and rusqlite with bundled SQLite FTS5 for disposable search. Plan tests with cargo test and Ratatui TestBackend. Exact versions, the GUI toolkit and durable formats remain open.

The technical case for Rust is control over terminal rendering, Markdown source ranges and Linux distribution. The trade-off is more editor integration work. Adapt the proposed link and Unicode probe to ratatui-textarea before relying on its layout behavior. No experiment was required for approval or run here. Architecture and format design follow in tasks 01 and 02.
