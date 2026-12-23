# Task 01 · Architecture and failure boundaries

**Decided for design · 15 December 2026 · Supersedes nothing.** This record applies the [approved Rust stack](STACK.md) to [roadmap](../Mnemode-roadmap.md) decisions 1–7, 19–26, 38–50 and 57–60. Capture and refile follow 31–32. It describes intended behavior. [Task 02](../tasks/02.md) owns filenames, serialization, identity grammar, compatibility and golden files.

## One process per invocation

Use one Cargo package with a library and a thin executable. Each process opens one active library and calls the same operations in memory. Processes coordinate through the library on disk. A CLI capture can finish while the TUI is editing, even if the TUI stops responding between keystrokes.

Proposed source tree, introduced only as each task needs it

```text
Cargo.toml, Cargo.lock
src/
  main.rs          select interface and assemble local adapters
  cli.rs           clap arguments, pipes, output and exit mapping
  tui/             events, buffer state, editor mapping, rendering
  lib.rs           public commands, queries, outcomes and session handle
  app/             use cases, previews, validation, storage and query contracts
  domain/          identities, document rules, reference and edit plans
  format/          lossless document and companion decoding and patching
  store/           filesystem snapshots, transactions, recovery and revisions
  local.rs         private settings, drafts, editor handoff and session state
  index/           reconciliation and SQLite projections
tests/             disposable libraries, process races, crash and terminal tests
```

- CLI, TUI and a future GUI depend on the public library surface. Only startup selects concrete adapters. The application depends on domain values and narrow contracts it defines. Adapters implement those contracts. Domain rules consume values and source ranges without filesystem, SQL, clock or widget dependencies.
- Commands carry library identity, intent, target, expected versions and explicit choices. Reads return owned snapshots with full IDs, source and byte digests. A preview binds affected IDs, dependencies, expected absences and effects to the choices shown. Return missing, ambiguous, conflict, needs decision, invalid input or failure with actionable details. Release locks before asking anything. Revalidate a submitted preview or return a new one.
- The application resolves IDs and unique prefixes or paths, checks folder-local names, prevents folder cycles, enforces one membership and clears invalid overviews. Promotion preserves identity. Confirm broad edits and destructive scope, including references, managed bytes and backup options. Reciprocal Related notes edits require a choice and share one transaction. Removing them leaves inline links intact. External References are inert data.
- The format adapter uses pulldown-cmark ranges and yaml-edit with original UTF-8 slices. Patch only proven spans, preserve unknown metadata and skip literal code. Reject ambiguous edits. A first incoming section link can require edits to both documents. Tasks stay in notes.
- A GUI can link the library and provide its own interaction loop, progress and cancellation. A separate-language client could later use versioned CLI JSON for coarse operations. Separate client implementations of editing rules risk divergent results. A daemon adds startup and lifecycle work. Neither is needed for local coordination. Defer plugins, sync and GUI dependencies.

## Who writes what

| State | Authority and permitted writes | Failure or reconstruction |
|---|---|---|
| Authored library | Store alone publishes Markdown, portable companions and managed bytes. Together they preserve IDs, virtual membership independent of paths, empty folders, overviews, tags, properties and definitions, templates, bookmarks, saved queries and attachment relations. | Validate source on open and before edits. Keep malformed or duplicate evidence intact. Require explicit repair. |
| Trash, revisions and rollback material | Store owns moves, restoration, permanent removal, staging, journal and grouped history. Preserve incoming IDs through Trash. Confirm purge and protect managed bytes referenced by retained history or disclose loss before purge. | Default to manual emptying and 20 distinct revisions per note, configurable. Coalesce rapid autosaves after commit. Restore or undo as a new checked transaction across the whole affected set. Never prune pending recovery material. |
| Private durable state | Local adapter writes trusted user settings and library-scoped overrides, recents, history of navigation and queries, persistent Scratch, session-specific drafts and private editor copies. Serialize shared private updates by scope and check their base. Keep separate sessions’ drafts distinct. | Stage and sync private replacements, retain uncertain copies and surface failures. Drafts carry library, note, session, base and proposed text. Offer recovery after interruption. Never clear Scratch before conversion commits. Exclude Scratch from normal knowledge views and export. |
| Disposable views | Index adapter alone writes per-library bundled SQLite FTS5, lookup tables and previews from committed snapshots. | Discard and rebuild offline. No write back to notes. A failed refresh leaves the command committed and the view stale. |
| Interaction and output | Clients own volatile selections, rendering, terminal modes and streams. Local diagnostics omit note text by default. Store handles requested exports and backups at explicit destinations and verifies restores in a fresh location. | Leave import sources and external attachments alone. Report incomplete output. No automatic uploads or execution of content. |

The application parses queries once for all clients and saved searches. Index candidates carry source versions. Reconcile additions, changes and removals against files on open and incrementally thereafter. Treat notifications as hints. Recheck versions before publishing results, discard obsolete jobs and rescan after gaps. Use direct reads for capture and show. For incomplete search coverage, scan authoritative files or report incomplete results. Recompute the full relevant dependency set from source before reference-sensitive writes, including newly added referrers.

Derive tags, tasks, backlinks and passages from source. Resolve dynamic labels against current titles, preserve fixed labels and refresh saved fallbacks only on a referring save or confirmed bulk refresh. Separate unresolved topics in Missing notes from trashed targets and permanently broken IDs. Never resolve a broken ID by title. Losing SQLite must lose no knowledge.

## Startup and interaction

1. Handle help, version and usage before opening any library. Route bare interactive invocation to the TUI. Require an explicit command on a pipe. Both entry names, `mn` and `mnemode`, share dispatch subject to packaging checks. No display, clipboard, account, daemon or network required.
2. Select the explicit or active library. With none, offer create/open in the TUI, with an optional separate example library and tour. In batch mode report a missing required library. Validate settings and show origins in increasing precedence from defaults through user, library and one-run flags. Only trusted user settings can select programs. Keep safe defaults and a palette reset path.
3. Check library identity and supported version before writing. Read-only doctor reports pending recovery, counts, stale projections, malformed data, duplicate IDs, broken links and missing attachments without taking repair actions, creating state or rebuilding. Reject unsupported writes and explain upgrade or backup options.
4. Ordinary opens check for pending transactions before serving data. Recover under exclusive coordination, then inspect orphan drafts against recovered bases. Keep conflicting drafts available without applying them. Reconcile projections independently of direct commands. Show progress and allow cancellation of long scans.
5. Open Home with Recent, Inbox, Tasks, Missing notes, Saved searches and New note. Start with the inspector closed. On switch, safely flush or retain work, resolve any blocked close, cancel old jobs, drop old handles and isolate buffers, history and results by library and session generation. Ignore late replies.

CLI data goes to stdout in plain, structured JSON or requested raw form. Diagnostics go to stderr. Machine output has no prompts, styling or terminal controls. Require explicit flags for choices. Return 0 for success including empty lists, 1 for operation failure, 2 for usage, 3 for missing targets and 4 for ambiguity or concurrent edits.

Task 34 keeps library selection explicit. `library list` discovers candidates by scanning one directory level for format-v1 companions and a notes directory. It uses no global catalog and performs no recovery. `note edit --stdin` reads a full replacement body after selecting a snapshot and uses the same checked save as the external editor. The palette's **Check library health** and the CLI's `doctor` call the same read-only diagnostics. See the [interface map and shell contract](../docs/COMMANDS.md).

The Ratatui/Crossterm TUI keeps one editable source per note per session. Map UTF-8 offsets to graphemes and display cells with unicode-segmentation and unicode-width. Styled, raw and read-only views share the source. Keep selection, cursor, scroll, folds, dirty base and undo per buffer. Map profiles to named actions. Restore focus after overlays and keep the editor and status visible at 80×24. Restore terminal modes on handled exits. Verify ratatui-textarea with the [stack probe](STACK.md#cheapest-decision-changing-test) before relying on hidden-ID layout.

Task 19 uses a Ratatui renderer with source byte positions for note edits and keeps ratatui-textarea for Scratch. Hidden link syntax and generated labels have source ranges of their own, while ordinary cursor steps use grapheme boundaries. A bounded in-memory history carries source and cursor states across saves. This history is independent of durable revision groups. Explicit clipboard actions keep a per-workspace copy and can send an opt-in OSC 52 request. See the [editor checks](../sessions/19.md#verification).

Checkpoint drafts independently of save. Show an unprotected state if checkpointing fails. A crash can lose keystrokes since the last durable checkpoint. Save after two idle seconds by default, on request and before leaving a buffer, library or session. Clear only the checkpoint covered by a confirmed save. A late save result cannot mark later edits clean. Keep work open on failed flush unless the user chooses a safe recovery path.

## Transaction and restart rules

The application decides **what** changes. The store decides **when** it is safe to publish. All cooperating clients use the same stable per-library lock independent of replaceable note paths. Readers hold shared access while taking a consistent snapshot. Every acquisition checks for unfinished work, including in an already running TUI. If found, release shared access and recheck under exclusive access before recovery. Never expose a mixed set to ordinary readers. Independent external programs can observe intermediate files.

1. **Validate.** Under exclusive access recover first, then reread identities, expected bytes, namespace constraints and dependencies. Include absent paths. Resolve simple append intent against the latest committed target under lock. Never rebase a stale whole-buffer save this way. Reject changed previews. Finish all user interaction outside the lock.
2. **Prepare.** Assign one operation ID. Record the complete before and after sets, including absence, digests, revision changes and recoverable originals. Stage new bytes beside destinations. Sync files and containing directories and durably publish a prepared journal before touching live paths. On preparation failure leave originals alone. Preserve unclaimed work for inspection.
3. **Publish.** Check each destination again. Require replacement that retains the actual displaced file in a known recovery slot and verify it against the expected predecessor. Create only if absent. Move removals to retained slots. Keep displaced files available through recovery, including possible open external writers. A digest check followed by blind replacement leaves a race. If safe displacement is unavailable, preserve the proposal separately and refuse replacement. Sync affected directories, verify the entire result, then durably mark committed. Only then acknowledge success.
4. **Recover.** Under the same lock validate the journal and classify all live paths and retained slots before modifying anything. Prepared without a commit marker selects the old set. Committed selects the new set. Skip matching entries, restore only known opposite states from verified material with the same guarded writes. Keep recovery inputs intact until the selected set is verified and synced. Retire the journal durably before reclaiming redundant staging. A second interruption repeats this rule. Index refresh follows independently.
5. **Stop on uncertainty.** An unrelated digest, ambiguous absence, damaged journal or missing required bytes blocks automatic changes. Preserve live, staged and displaced versions, report affected paths and offer comparison and explicit resolution. Keep suspect displaced files out of automatic cleanup. On disk full, permission or sync failure report the failed step, preserve evidence and retry recovery after space or access returns. If commit status is uncertain, check the operation before retrying. Cancellation after preparation follows recovery rules.

Advisory coordination cannot freeze arbitrary external writers or ensure a consistent snapshot across unrelated tools. Retaining displaced versions, detecting later writes via open handles and safely reclaiming old files require filesystem tests. Disable unsafe replacements where those guarantees cannot be met. No claim of atomic multi-file visibility to external readers or exactly-once delivery across independent shell retries.

Task 29 installs a managed import as a synced, immutable object before publishing the note and revision through the transaction journal. The library lock spans those steps. An interrupted or conflicted note publication can leave an unreferenced object in `files/`. A retry compares and reuses those bytes. A process killed during the initial copy can leave a hidden staging file with no note reference. Explicit opening uses a verified named copy outside the library for managed files. External paths are checked during explicit listing or opening. [Attachment verification](../sessions/29.md#verification)

## Design walkthroughs

### CLI capture with a dirty Inbox

```mermaid
sequenceDiagram
    participant T as TUI
    participant L as Private drafts
    participant C as CLI
    participant A as Shared operations
    participant S as Store
    T->>L: Checkpoint dirty text D based on Inbox B
    C->>A: Capture two lines from stdin
    A->>S: Lock and read latest Inbox by ID
    S-->>A: Committed B
    A->>S: Commit B plus one timestamped entry as N
    S-->>A: Confirm durable commit
    A-->>C: Return capture result
    T->>A: Autosave D expecting B
    A->>S: Check base under lock
    S-->>A: Conflict with N
    A-->>T: Compare D and N or keep both
```

With input `Первая строка` followed by `вторая строка`, the CLI can exit 0 headlessly. No TUI acknowledgement or index refresh is required. Disk holds N once and the private draft holds D. Pause stale autosaves. An explicit merge uses N as its new base. If the TUI saved first, capture appends to that saved text. Two appenders serialize and each reads its predecessor. Restart checks the journal before offering D and never replays input as a fresh append.

### External edits and concurrent rename

```mermaid
sequenceDiagram
    participant T as TUI
    participant A as Shared operations
    participant S as Store
    participant X as Another CLI or external writer
    T->>A: Preview rename of a7f3k9m2 at B
    X->>S: Publish competing title at N
    T->>A: Confirm preview based on B
    A->>S: Lock and recheck ID, digest and folder names
    S-->>A: Changed base N
    alt Clean buffer
        A-->>T: Reload N and invalidate preview
    else Dirty buffer
        A-->>T: Retain draft and offer comparison
    end
```

A cooperating CLI uses its own instance of the same operations. A direct external writer bypasses the lock. A stale CLI rename returns 4. A fresh rename after revalidation changes only [Monad](../examples/Monad.md). [Study](../examples/Study.md) still targets the same ID and anchor. Its dynamic title updates on display and its fixed label stays intact. If a third writer wins during publication, retain its displaced bytes and stop for resolution.

For an explicitly launched editor, the local adapter checkpoints the draft and gives a private copy to a trusted argument vector. Suspend and resume the terminal around the child. Hold no library lock while waiting. A failed exit keeps the copy and reports its location. On success check both the buffer generation and disk base before importing through the same save path.

### TUI crash during refile

```mermaid
sequenceDiagram
    participant T as TUI
    participant A as Shared operations
    participant S as Store
    participant R as Next CLI or TUI
    T->>A: Confirm refile with anchor collision
    A->>S: Prepare source, destination, Study and history
    S->>S: Publish destination then source
    Note over T,S: Process dies before Study and commit
    R->>S: Open and take exclusive recovery lock
    S->>S: Verify states and restore old source and destination
    S->>S: Skip unchanged Study, verify history and retire journal
    S-->>R: Consistent old snapshot
    R->>S: Reopen again
    S-->>R: No replay
```

Move the entire Monad laws subtree into a disposable destination already containing `b2d8`. Allocate a fresh local anchor and retarget Study’s section reference in the same plan. Leave its note links alone. Preserve fenced examples and unknown fields. Resolve dirty participating buffers before confirming. The interrupted case restores the original anchor and incoming link. A crash after the commit marker retains the complete move and one grouped undo. An intervening unknown edit blocks recovery for explicit comparison.

## Verification seams and release risks

Use [observable checks](../docs/ACCEPTANCE.md) in disposable libraries. These are future implementation checks.

| Seam | Evidence to collect |
|---|---|
| Pure plans with fixed clock and ID source, in-memory snapshots | W1/W2/W4/W5 compare identical CLI and TUI outcomes, ambiguous targets, collision remaps and untouched bytes. |
| Real store with barriers and injected errors | W11 race two processes and a direct writer, including a held-open file. Kill before and after every publish, sync, marker and recovery step. Restart twice and compare all files and revisions. Any silent loss blocks release. |
| Replaceable index and cancelled workers | W3/W9 delete or corrupt SQLite, rebuild and compare results and authored hashes. W12 measure cold start, memory, rebuild, key response and at least 100 warm queries on fixed 1k/10k libraries. Target 10k p95 below 100 ms for switching and 300 ms for first full-text results. |
| Fake time, clipboard and editor, Ratatui TestBackend and real pseudo-terminal | W1/W10 exercise idle saves, Cyrillic, combining and wide glyphs, paste, resize, failed editor, missing clipboard, library switching and terminal cleanup. Run CLI with display and network unavailable. |

Start with the offline slice in tasks 03–06. Prove concurrent recovery in 07 and grouped changes in 08 before relying on them for structural edits. Exact file layout, version compatibility and recovery representations remain for task 02.
