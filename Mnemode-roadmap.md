# Mnemode product roadmap

14 December 2026 · Decisions 1–60 · Ready for technology selection

Mnemode is a local-first Markdown knowledge system for people who want to capture an idea in seconds and let it grow into a structured collection. The terminal UI and CLI come first. The same collection should remain useful in a future graphical client, in an external editor and after a complete index rebuild.

## How to read this plan

Decisions 1–38 come from the design discussion. The early summaries have been expanded to recover details such as link syntax. Decisions 39–60 complete the remaining product questions using the recommended defaults authorized by the owner. The defaults can be revised after usability testing. No application language, framework, database engine or sync protocol has been chosen.

| Milestone | What a user can do |
|---|---|
| Walking skeleton | Create a library, capture a thought from a pipe, reopen it in a keyboard-driven terminal view, edit, save and find it after restart. |
| Working preview | Organize notes, write links, search, capture and edit safely across terminal sessions. Try these workflows on a copy of a real collection. |
| First release | Complete the first-release behaviors below, including structural editing, tasks, attachments, configuration, recovery, import and export. |
| First follow-up | Place smart-folder shortcuts in the tree. Other deferred items are grouped by user need at the end. |

The milestones describe delivery order. The preview does not reduce the agreed first-release scope.

## Decision #1 · Document model

A note is a standalone Markdown document. Headings are navigable and foldable sections within the document. A user can develop one paragraph into a section and later extract that section as its own note.

## Decision #2 · Organization

Every note belongs to one hierarchical virtual folder in one library. Default to Inbox. Allow arbitrary depth and multiple flat, optional tags. A folder search includes descendants without copying folder names into tags. Filter by tag within any branch, showing remaining choices and counts as filters narrow. Support creating empty folders, moving branches and renaming or merging tags. Confirm the affected scope and prevent moving a folder into itself. Offer to refile contents before removing a populated folder. Folder membership must survive losing the index and must be independent of physical note paths.

## Decision #3 · Folder overviews

A folder can designate one of its own regular notes as its overview. Display it above the contents. Removing the designation leaves the note intact. If that note moves away, clear the designation and keep the folder browsable.

## Decision #4 · Knowledge growth

Promoting a note creates a folder and moves the original into it as its overview, keeping its ID, timestamps of creation, references and tags. Extract selected text or a complete section into a note or folder overview. Offer a link at the source. When merging notes or demoting a folder, preview the destination and preserve content and references. Move remaining children to a chosen location or cancel before removing the container. Undo spans the entire change.

## Decision #5 · Tasks

Keep tasks in ordinary notes. A library-wide view filters by folder, note, tag and state. Users can show completed items, jump to the original passage, complete and reopen tasks. Decisions 33–35 specify the syntax and progress rules.

## Decision #6 · Interfaces

Offer a fully keyboard-operated TUI with a built-in editor, external editor support and command palette, plus an independent CLI for scripting. Support default, Emacs-inspired, Vim-inspired and custom keys. The graphical client comes later. Keep the same data and command semantics across clients.

## Decision #7 · Libraries

Allow multiple independent libraries, one active at a time. Switching requires no restart. Each owns its documents, folder structure, templates, attachments, tags, properties, saved searches, bookmarks, Trash, index and preferences. Isolate recent items and history. Transfer selected notes through export and import with a link report. Unified browsing and live cross-library relationships come later.

## Decision #8 · Titles and identity

Each note has a persistent ID and a title unique within its virtual folder. Identical titles across folders are valid. Show the folder in search and link suggestions. On collision offer rename, explicit merge or cancel. Preserve identity on moves and renames.

## Decision #9 · Aliases

Allow multiple optional, non-unique aliases. Include aliases in search, quick switching, link completion and unlinked mention discovery. Ask the user to disambiguate by path. Preserve the chosen ID and explicit wording after alias changes. Unlinked mentions remain suggestions until selected.

## Decision #10 · Descriptions

Prefer an optional author-written description. Otherwise generate a preview of the first meaningful prose, skipping metadata and markup. Default to 200 characters, configurable. Keep generated previews out of files. Full-text search shows relevant matching passages.

## Decision #11 · Properties

Keep optional typed properties in note metadata. Define their names and types per library for completion and consistent filters. Support text, number, Boolean, date, date and time, URL, note reference and homogeneous lists. Note references create backlinks. Native metadata includes the ID, title, folder membership, tags, aliases, optional description, created and modified times, related notes, references and attachments. A note may have an empty body.

## Decision #12 · Templates

Keep template notes in a dedicated Templates folder with subfolders. Save any note as a template by copying it. Instantiation creates a fresh ID and dates. Support title, date, time, datetime, folder, clipboard and cursor substitutions. Read the clipboard only when the user explicitly invokes a template that asks for it. Offer folder defaults and a blank override. Exclude template contents from normal results, task aggregation and backlinks by default.

## Decision #13 · Metadata-only tags

Store tags centrally on each note. Body hashtags remain text. Support tag completion and an Add tag command from the editor. Renaming a tag updates note metadata across the library, preserving prose and code.

## Decision #14 · Markdown and raw HTML

Support CommonMark-style headings, lists, emphasis, links, images, quotes and code, plus tables, strikethrough, task lists and YAML front matter. Preserve raw HTML and display it literally. Avoid evaluating embedded code, scripts, directives or HTML.

## Decision #15 · Mathematics

Keep mathematical expressions as ordinary text. Dedicated rendering is deferred.

## Decision #16 · Callouts

Recognize quoted blocks beginning with `> [!NOTE]`, `> [!TIP]`, `> [!IMPORTANT]`, `> [!WARNING]` or `> [!CAUTION]`. Show a textual label even without color.

## Decision #17 · Footnotes and highlighting

Support Markdown footnote references and definitions with navigation in both directions. Render `==highlighted text==` distinctly. Preserve source text in raw editing mode.

## Decision #18 · Code blocks

Preserve indentation, whitespace and optional fenced language identifiers. Provide basic syntax highlighting and copy block. Treat examples inside code as literal text when discovering links, headings, tasks and other markup.

## Decision #19 · Stable links

Assign permanent short IDs unique within a library. The examples use eight characters for readability. Decide the generation scheme, collision checks and transfer rules during format design. Full IDs are authoritative. Allow unambiguous prefixes in CLI lookup and report ambiguous candidates without guessing.

## Decision #20 · Link labels

| Source | Display |
|---|---|
| `[[a7f3k9m2:Monad]]` | Current title with a saved fallback, the default |
| `[[a7f3k9m2\|monadic computation]]` | Fixed display text chosen by the author |
| `[[a7f3k9m2]]` | Current title, falling back to the ID if unavailable |

Renaming edits only the target. Refresh automatic fallback text when the referring note is next saved or through an explicit bulk refresh with preview. Keep fixed labels. Hide resolved IDs in normal editing, reveal them in raw mode. Distinguish broken and trashed targets.

## Decision #21 · Section links

Give a heading a local identifier on its first incoming link. For example, `## Monad laws {#b2d8}` can be reached through `[[a7f3k9m2#b2d8:Monad laws]]`. Allow duplicate visible headings. Renames and reordering retain the anchor. When moving a referenced section across documents, remap references as part of the same reversible operation.

## Decision #22 · Research backlog

A title-only link such as `[[Category theory]]` can name a future subject. Create no empty file. Mark the link visually and offer creation on follow. Group Missing notes by subject and show occurrences, unique source count, source excerpts and first/last mention information when available. Rank by reference count. Offer to resolve matching occurrences to the chosen ID. Ask about ambiguous candidates. Keep broken previously resolved links separate.

## Decision #23 · Related notes

### First release

Each note has one optional **Related notes** list. Users can connect two notes without choosing a relationship type. External resources belong in **References**.

When adding *Applicative* to the related notes of *Monad*, ask **Also add Monad to Applicative’s related notes?**

| What the user sees | No | Yes |
|---|---|---|
| Monad lists Applicative under Related notes | Yes | Yes |
| Applicative lists Monad under Referenced by | Yes | Yes |
| Applicative lists Monad under Related notes | No | Yes |

Backlinks reflect incoming links automatically. A reciprocal entry is a deliberate edit to the other note. Ordinary inline links generate backlinks without interrupting writing.

### Future development · Typed and inverse relationships

Revisit with note types and property schemas. Keep simple links available for cases where a label adds little.

- Allow optional labels such as **Requires**, **Part of** and **Extends**.
- Show the inverse relationship on the target. For example, if *Monad* requires *Applicative*, *Applicative* can display *Required by Monad* automatically.
- Explore using note-reference properties as the source of these labels. A musician listed on an album should only need to be entered once.
- Decide how to distinguish a calculated inverse from a manually added reciprocal link, including what happens when either is removed.

## Decision #24 · External references

In the first release, each entry in a note’s **References** list has a **URL**, a **title** and an optional **comment**. The comment can explain why the source matters to this note.

| Title | URL | Comment |
|---|---|---|
| Hackage | https://hackage.haskell.org/ | Check the package documentation before updating the examples. |

Future ideas include optional page-title lookup and a library-wide References view that shows which notes cite each resource.

## Decision #25 · Removing related notes

When a user removes *Applicative* from *Monad*’s **Related notes**, check whether *Applicative* also lists *Monad*. If it does, ask **Also remove Monad from Applicative’s related notes?**

- **Yes** removes both entries.
- **No** removes only the entry in *Monad*.
- **Remember my preference** saves the answer for future removals.

Skip the prompt for a one-way relationship. Leave inline links in both notes untouched. Recalculate backlinks from the remaining references. For example, if *Monad* still links to *Applicative* in its body, *Applicative* still lists *Monad* under **Referenced by**.

## Decision #26 · Deleting a referenced note

Before moving a note to Trash, show how many distinct notes reference it. Preserve all incoming links and their target IDs.

| Target state | What happens to incoming links |
|---|---|
| In Trash | Mark the target as deleted and keep its links intact. |
| Restored | Links work again automatically because the note retains its original ID. |
| Permanently deleted | List affected references under **Broken links**. Users can repair them, remove them or explicitly convert them to unresolved links. |

Keep **Missing notes** for topics the user intends to investigate. Deleting a note never adds it to that research backlog automatically.

## Decision #27 · Search and navigation

The first release has two ways to find notes in the active library.

- **Quick switcher** opens a known note. Match partial names and abbreviations against titles, aliases and folder paths. Accept note IDs and show the folder path beside each result. Typing `mndtr` can find *Monad transformers*.
- **Search** combines full-text queries and structured filters in one interface. For example, find the phrase *replication lag* within the PostgreSQL folder among notes tagged *troubleshooting*. Show matching text in context and let the user jump to the passage.

Decision #29 covers the search language and example queries.

## Decision #28 · Quick switcher ranking

In the first release, an empty query shows recently opened notes. When the user types, exact title and ID matches always come first. Rank other matches by text similarity, recency, frequency of use, bookmarks and past selections for the same query.

For example, repeatedly choosing *Bash variables* for `bash` can move it above *Bash aliases*. A note titled *Bash* still comes first.

**Future option** — Let users enable ranking that also considers the current folder, tags shared with the open note and direct links to that note.

## Decision #29 · Search query language

**First release** — Users can start with ordinary text and add filters as needed. Search supports exact phrases, exclusions, Boolean operators, tags, folders and their descendants, titles, aliases, date ranges, custom property comparisons and relationships. Include filters for tasks, attachments, broken links, bookmarks and note status. Offer autocomplete as the user types.

| Example query | Expected result |
|---|---|
| `postgresql backup` | Notes containing both words, in any order |
| `"replication lag" -windows` | Notes containing the exact phrase and excluding Windows |
| `folder:Linux #troubleshooting has:open-tasks modified:30d` | Troubleshooting notes under Linux with unfinished tasks, modified in the past 30 days |
| `folder:Music/Jazz released:1960..1969 rating:>=9` | Jazz notes with a release year in the 1960s and a rating of at least 9 |

Decision #30 covers saved searches and their placement in the knowledge tree.

**Later releases** — Add regular expressions, nested Boolean expressions, sorting, grouping, aggregation, parameterized searches and live queries embedded in notes.

## Decision #30 · Saved searches and smart folders

**First release** — Save a query by name in the library’s **Saved searches** section. Users can rename it, edit the query and reopen it to see current results.

**Shortly after the first release** — Let users place shortcuts to a saved search anywhere in the knowledge tree. Give these smart folders a distinct icon and allow users to rename or move them. Each shortcut uses the same saved query, so editing the query updates every shortcut.

Each note keeps one home folder and can appear in many smart folders. Editing a result changes the original note. Removing a shortcut preserves the saved search and all matching notes.

For example, save `folder:Linux has:open-tasks` as *Unfinished Linux work* and add a shortcut under *Linux*. When a note’s last open task is completed, the note drops out of the results and stays in its home folder.

## Decision #31 · Capture and Inbox

**First release** — Quick capture appends a timestamped entry to the active library’s Inbox document by default. Users can save a thought immediately without providing a title, tags, folder or template. The CLI accepts text, piped input and clipboard contents. The TUI offers the same capture actions through shortcuts and the command palette.

| Capture action | Destination |
|---|---|
| Quick capture | A timestamped section in the Inbox document |
| Capture as note | A separate note in the Inbox folder, using the first meaningful line as the title when omitted |
| Capture as task | A standalone `- [ ] TODO` item in the Inbox document, visible in the library’s task view |
| Append to note | An existing note chosen by the user |
| Use a template | The destination defined by the template |

Users can configure capture destinations. An Inbox entry can become an independent note through section extraction.

**Future development** — A guided Inbox review mode lets users process entries one at a time. They can extract a note, append to another note, create a task, assign tags and a folder, postpone review or discard an entry.

## Decision #32 · Structural editing

In the first release, a section includes its heading, body and all subordinate sections. The editor supports the following actions.

| Action | Behavior |
|---|---|
| Navigate | Use an interactive outline or jump to a parent, previous sibling or next sibling. |
| Fold and unfold | Collapse individual sections, fold the whole document or show headings down to a chosen depth. |
| Narrow and widen | Focus on a single section and its descendants, then restore the full view without changing the document. |
| Move, promote and demote | Reorder sections or change their depth while keeping their contents and descendants together. |
| Extract | Turn a section into an independent note or a folder with that note as its overview. |
| Refile | Move a section into an existing note, optionally under a specific heading. Find the destination with fuzzy search. |

When refiling, adjust heading levels, preserve the section’s content and outgoing links, update incoming references to the moved headings and offer to leave a link at the original location.

**Future development** — Filter outlines by search, apply operations to multiple sections and sort sections automatically.

## Decision #33 · Checklists and tasks

In the first release, ordinary checkboxes stay local to the note. Only explicit tasks appear in the active library’s task view and count toward task filters such as `has:open-tasks`.

| Markdown | Meaning |
|---|---|
| `- [ ] Verify the backup` | Local checklist item |
| `- [ ] TODO Investigate WAL compression` | Open standalone task |
| `- [x] TODO Investigate WAL compression` | Completed standalone task |
| `## TODO Upgrade the server` | Open task with a whole section for context and steps |
| `## DONE Upgrade the server` | Completed section task |

For a standalone task, the checkbox records completion and the TODO marker identifies the item as a task. For a section task, the heading keyword records completion. Completing or reopening a task from the library view edits the corresponding line in the original note.

A section task with three ordinary checklist steps contributes one task to the library view. An explicitly marked task inside the section appears as its own entry.

## Decision #34 · Task progress and assisted completion

Show progress beside task headings by default. Calculate the count and percentage as the user edits, keeping the display out of the Markdown source. For example, two completed steps out of four display as **2/4 (50%)**.

When the last checklist item or subtask is completed and all work under the parent is checked off, ask whether to mark the parent **DONE**. Declining leaves it open for final review.

If the user tries to complete a parent while work remains, warn them and allow them to proceed. Completing the parent leaves unfinished items and subtasks in their current states.

## Decision #35 · Task states

The first release supports two states, **TODO** (open) and **DONE** (completed). Both task forms from decision #33 use these states.

| State | Standalone task | Section task |
|---|---|---|
| TODO | `- [ ] TODO Verify backup` | `## TODO Verify backup` |
| DONE | `- [x] TODO Verify backup` | `## DONE Verify backup` |

For standalone tasks, toggling the checkbox preserves the literal `TODO` marker. For section tasks, toggling completion changes the heading keyword. Progress indicators and completion prompts follow decision #34.

**Future development** — Add built-in states such as DOING, WAITING and CANCELLED, then support user-defined states and transitions.

## Decision #36 · Attachments

In the first release, each note can have multiple attachments of any file type. Users choose how to attach each file.

| Action | Behavior |
|---|---|
| Import file (default) | Copy the file into the active library. If the library already has an identical managed file, reuse that copy. The attachment stays available if the original moves or is deleted. |
| Link external file | Store the path and leave the file in place. The attachment reflects changes to the original and requires access to that path on each device. |

Users can add titles and descriptions, open attachments in system applications and paste images from the clipboard.

**Future development** — Add inline image and PDF previews, full-text search inside documents and optical character recognition for images and scans.

## Decision #37 · Attachment lifecycle

**First release** — Keep a managed file available while any active note references it. When a user removes the last active reference, either by detaching the file or by deleting a note, move the managed file to Trash automatically. Users can restore it until Trash is emptied. Removing a link to an external file leaves the original file untouched.

For example, if three notes share a PDF, removing it from two notes leaves the third reference working. Removing the final reference sends the single managed copy to Trash.

**Future development** — Add an attachment manager for browsing and reusing managed files, inspecting which notes reference each one and reviewing storage use. Allow users to restore a deleted note and its recoverable attachments together.

## Decision #38 · Terminal interface and buffers

**First release** — The central editor displays one buffer at a time. A buffer is an open document or view, such as a note, search results or the task list. A window is the area that displays a buffer. Users can switch between open buffers and move backward and forward through navigation history.

| Area | Purpose |
|---|---|
| Collapsible left sidebar | Browse the active library and its knowledge tree. |
| Central window | Read and edit notes or work with the selected view. |
| Optional right sidebar | Inspect information about the active note, including its outline and backlinks. |
| Bottom status line | Show the current editor state. |
| Temporary overlays | Find commands in the command palette and search without losing the current view. |

Distraction-free mode hides both sidebars so the editor can use the full width of the terminal.

**Future development** — Add horizontal and vertical window splits, named workspaces, customizable layouts and session persistence.

## Decision #39 · Buffer list and Scratch

Use a fuzzy, most-recent-first buffer list. Keep the tab bar off by default and offer it as a setting. Switch to previous, next or last used, pin, show modified buffers, close one or others, and reopen the last closed buffer. Closing a buffer never deletes the note. Before dropping unsaved work, save safely or offer recovery. A per-library Scratch buffer survives restart even before general session persistence. Clear with undo or convert to a regular note. Exclude Scratch from the knowledge tree, task index, normal search and export by default.

## Decision #40 · Terminal navigation

Start in the active library on a compact Home view with Recent, Inbox, Tasks, Missing notes, Saved searches and New note. With no library, offer create or open. Keep bookmarks, folders, tags, attachments on the current note, Broken links and Trash accessible from the tree or palette. Leave the right sidebar closed initially. Its tabs show outline, properties, related notes, backlinks, references and attachments. Back and forward restore cursor location. A temporary overlay returns focus to its origin on dismissal.

## Decision #41 · Editing and reading

Open notes in an editable view with Markdown styling. Provide plain-source and read-only views. Keep one editable buffer per note, with per-buffer cursor, selection, scroll and folds. Provide selection, clipboard, undo/redo, incremental find/replace, link picker, metadata form and quick save. External edits use the same conflict checks as internal edits. Launch a chosen editor with an explicit argument list. A failing editor leaves recoverable work and a visible error. Import changes only after checking for competing writes.

## Decision #42 · Terminal accessibility and size

Make every action reachable by keyboard and discoverable by name. Use text labels for state, visible focus, high contrast, optional color, text alternatives to icons and configurable shortcuts. At 80×24 keep the editor and status line visible and show sidebars on demand. On smaller screens prioritize a single scrollable pane. Test resizing, Cyrillic, combining marks, wide glyphs, pasted multiline text and missing clipboard support. Show a short hint and retain work when a terminal cannot support an action.

## Decision #43 · Keyboard profiles

Ship a conventional default and focused Emacs and Vim profiles. Cover movement, search, selection, editing, saving, buffers and command access. Vim adds normal and insert modes. Document the supported subset and conflicts. Keep a working palette shortcut and reset path after invalid customization. Allow independent navigation and editor overrides. Let users see active bindings in help. Full editor emulation is outside the first release.

## Decision #44 · CLI contract

Use `mn` as the short command with `mnemode` as the long entry point, subject to packaging collision checks. Bare invocation in a terminal opens the TUI. Provide library create/open/list, note new/show/edit/list/move/rename, capture, tree, find, links/backlinks, tasks, tags, templates, attachments, trash/restore, import/export, backup/restore, doctor and rebuild operations. Include built-in help with examples, explicit library selection and version reporting. Accept stdin for content and use IDs or unambiguous paths as targets.

## Decision #45 · Shell behavior

Send requested data to stdout and diagnostics to stderr. Provide stable JSON output for structured reads, plain text for human use and raw Markdown for document export. No prompts, color or terminal controls in machine output. Interactive choices have explicit flag equivalents. Refuse ambiguous writes and destructive actions without clear intent. Exit 0 for successful reads including empty lists, 1 for an operation failure, 2 for usage errors, 3 for missing targets, 4 for ambiguity or a concurrent edit. Preserve Unicode, quoted phrases and piped text.

## Decision #46 · Settings

Use documented defaults, user preferences, library overrides and one-run CLI flags in increasing precedence. Provide a settings view, editable text configuration, validation, an effective-settings view showing each value’s origin and a safe reset. Keep user-specific paths, recent queries, editor commands and keybindings outside shared note content. Only trusted user settings can start programs or choose executable paths. Opening imported content never grants execution permission.

## Decision #47 · Saving and history

Autosave after a short idle period, initially two seconds, plus explicit save and safe flush on buffer or library changes and exit. Recover unfinished drafts after abnormal termination. Keep undo/redo during editing and recoverable on-disk revisions for saved changes. Coalesce rapid autosaves. Default to the last 20 distinct revisions per note, configurable. Preview a revision and restore it as a new change. While retained revisions reference managed files, protect those bytes or disclose missing files before a permanent purge. Local revision history is separate from future sync.

## Decision #48 · Competing edits and interruptions

Detect external edits before writing, including another CLI process. Reload clean buffers and flag dirty conflicts with comparison, keep both or explicit resolution. Preserve both versions when uncertain. Never silently replace a newer file. Multi-note changes must finish together or have a recoverable record of unfinished steps. Recover interrupted writes on startup. A second recovery run must be safe. Show actionable errors for disk full, permissions, malformed metadata, duplicate IDs and unsupported format versions.

## Decision #49 · Trash and destructive operations

Use per-library Trash with manual emptying by default. Warn before permanent removal, list affected notes, incoming links and managed files, and offer a backup. A restore collision must offer a new name or destination and preserve the original identity where possible. If an associated attachment is still in Trash, show the user how to recover it individually. Keep the automatic combined restore in the future attachment manager. Preview broad changes, including branch moves, mass tag edits and link refreshes.

## Decision #50 · Durable data and index

UTF-8 Markdown and portable companion files must reconstruct all authored knowledge. Preserve IDs, folder membership and empty folders, overviews, property definitions, saved queries, templates, bookmarks, attachment relationships and managed bytes. Keep durable user preferences and Scratch separate from the disposable index. Choose physical layout and serialization during format design. Prefer readable filenames with stable identity. Document how to read a collection without Mnemode. Detect external changes incrementally. Rebuild search, links, tags, tasks and previews offline without editing authored files. Preserve unknown metadata through supported edits and flag unresolved inconsistencies.

## Decision #51 · Backup and restore

Provide an explicit versioned, self-contained library backup with checksums, including authored content, companion files, managed bytes, Trash, retained history and clearly disclosed private state such as Scratch. Exclude replaceable indexes, machine credentials and external file contents. List external dependencies. Warn that backups may contain sensitive text. Verify the manifest and contents before restoring into a fresh destination. Report missing items and incompatible versions. Open the recovered library and compare counts, links and attachment hashes. Offer backups before migrations. Scheduled backups come later.

## Decision #52 · Markdown import

First release accepts ordinary Markdown files and directories, including common Obsidian-style links and front matter. Preview planned paths, title collisions, ambiguous links, duplicate IDs, missing assets and unsupported constructs. Use source directories as initial virtual folders when no declared membership exists. Resolve unambiguous references in a second pass and retain unresolved text. Preserve unsupported source literally and report it. Copy into the chosen library, leave originals intact and provide a cancellation path and summary. Avoid following links outside the import root without explicit user choice. Re-import reports possible duplicates before changes.

## Decision #53 · Export and portability

Export one note, a subtree, selected notes or a library. Offer original Markdown with stable identifiers and a portable reading copy that projects virtual folders to directories, converts resolvable internal references to relative Markdown links and includes referenced managed files. Preserve custom labels. Report missing targets, excluded external files, unsupported features and name changes. Never overwrite unrelated content. Export omits private state and Trash. A full backup is the fidelity-preserving recovery route. Org import, richer Obsidian migration, HTML and PDF export come later.

## Decision #54 · First-release platform

Prioritize Linux, testing on Debian and Arch with a standard UTF-8 terminal, offline operation after installation, shell pipes and a desktop clipboard where available. Keep a working text workflow on headless systems. Document prerequisites, install, upgrade, backup, rollback and removal without deleting libraries. Keep the product usable without accounts, network services or a running graphical process. Broader platforms and GUI packaging follow separately.

## Decision #55 · Search and naming details

Use trimmed, Unicode-normalized, case-insensitive comparison for folder-local titles, sibling folder names and tags while preserving display spelling. Preserve aliases even when ambiguous. Search is case-insensitive by default. Adjacent terms mean AND. Resolve exclusions before AND, then OR. Quote phrases and filter values containing spaces. Folder filters respect path boundaries. Use inclusive calendar ranges and rolling durations in the configured time zone. Recognize reserved filters first and allow `prop.<name>` to disambiguate custom fields. Report malformed operators with a fix. Exclude Trash, Scratch and templates from ordinary results. Use the same query semantics in TUI, CLI and saved searches.

## Decision #56 · Task and link edge cases

Each task heading displays its own checklist progress and a separate count of immediate explicit subtasks. Count each nested task once, excluding its own checklist from the parent’s checklist fraction. Prompt for parent completion only after all steps and subordinate tasks finish. Treat examples in fenced and inline code literally. Full note IDs identify existing targets. Preserve explicitly unresolved titles as research topics. Never bind a broken ID to a similarly named replacement. If batch operations require an answer, show the proposed change set and expose a noninteractive way to specify the choice.

## Decision #57 · Portability boundaries

Local data remains available and editable without a server. A later sync design must address offline concurrent edits, deletion and restoration, identity collisions between libraries, managed file deduplication and private device settings. First release uses a single active library. Keep an opportunity for independent readers and a future GUI to use the same operations. A remote server, plugin platform, embedded program execution, collaborative editing and AI are outside this release.

## Decision #58 · First-run and diagnostics

Provide an optional small example library, a short keyboard tour, contextual help and a command reference. Keep personal notes separate from examples. Include a read-only health check with counts, stale-index status, malformed files, duplicate IDs, broken links and missing attachments. Explain repairs and require an explicit operation to change data. Keep logs local and omit note text by default. Do not send telemetry by default.

## Decision #59 · Quality and scale

Use real workflows as release checks. Test an empty library, a multilingual collection, a long document and synthetic libraries of 1,000 and 10,000 notes. Use 100,000 as an exploratory stress test. Record hardware, sample size, cold startup, warm searches, keystroke response, rebuild duration and peak memory. Target a warm quick switch under 100 ms and first full-text results under 300 ms at the 95th percentile on the documented 10,000-note reference setup. These are planning targets to measure. Show progress and allow cancellation during long operations. Any reproducible silent data loss blocks release.

## Decision #60 · Delivery order and decision authority

Start with a stack discussion, then record the owner’s selection and settle architecture, file format and verification before implementation. Build a minimal working capture-to-edit path before broadening features. Use disposable libraries for demonstrations. Confirm changes with observable checks. A task may span multiple sessions. Record remaining work explicitly. Resolve implementation details within the roadmap, and surface material product changes for review.

## After the first release

| Theme | Planned development |
|---|---|
| Navigation and research | Smart-folder shortcuts first, then context ranking, guided Inbox review, references view, automatic URL titles, advanced queries, filtered outlines and bulk section tools. |
| Editing and display | Splits, workspaces, layout persistence, embeds, block references, math, diagrams, advanced code tools, custom callouts and global highlights. |
| Knowledge and tasks | Schemas, types, validation, labeled and inverse relationships, extra states, custom workflows, agenda, scheduling, reminders and priorities. |
| Files and interchange | Attachment manager, combined restore, previews, text extraction, OCR, Org import, advanced migration, richer export and scheduled backups. |
| Reach | GUI, multiple open libraries, cross-library views, other platforms and local-first synchronization. |

### Decisions reserved for the stack discussion

Compare candidate languages and complete toolchains. Decide the terminal UI and editor components, Markdown parser, index technology, physical layout, file coordination, configuration format, packaging and future GUI integration with evidence. The first meeting should end with a recommendation and an explicit choice for the owner. Never infer that a stack is approved from agreement on product features.
