# Mnemode · Codex project handoff

A terminal-first Markdown knowledge system. Capture a thought, give it structure over time and find it again without depending on a server.

Run [`./build.sh`](docs/INSTALL.md#build-a-preview-to-share) on x86-64 GNU/Linux to create a tested archive with the app and offline documentation in `target/dist/`.

Start with the [illustrated user manual](docs/manual.html). Open `docs/manual.html` in a browser for an offline walkthrough, shortcuts and recovery steps.

The first offline workflow is verified. The CLI can create a format-v1 library, capture text to Inbox and retrieve its Markdown. The terminal editor autosaves Inbox after two idle seconds. It can [recover a draft or compare competing edits](docs/BUILD.md#recover-an-interrupted-edit). Use [history](docs/BUILD.md#inspect-and-restore-revisions) to review saved versions, undo a grouped edit or restore an earlier version as a new change. See the [build and smoke test guide](docs/BUILD.md), [architecture](decisions/ARCHITECTURE.md), [durable format](decisions/FORMAT.md) and [golden examples](examples/format-v1/README.md).

## Continue the project

The shared Markdown reader exposes [structure and exact source ranges](docs/BUILD.md#read-markdown-structure-and-edit-by-source-range). Use [`doctor` and `index`](docs/BUILD.md#inspect-and-rebuild-the-index) to inspect source health, discover notes and rebuild the disposable search database. Press Ctrl+L to switch libraries and use [`tree`, `folder` and `note`](docs/BUILD.md#navigate-and-edit-virtual-folders) for virtual navigation. The CLI supports [typed properties, aliases and tag facets](docs/BUILD.md#edit-and-filter-note-metadata) and [stable links, backlink groups and research views](docs/BUILD.md#follow-and-edit-stable-links). Use [`related` and `reference`](docs/BUILD.md#edit-related-notes-and-external-references) to curate relationships and citations. Use [Trash](docs/BUILD.md#move-notes-to-trash-restore-or-purge) to review incoming references, restore a note by ID or confirm permanent removal. Use [`find`](docs/BUILD.md#search-text-and-filter-notes) to search passages and combine words, phrases and structured filters. Use the [quick switcher and bookmarks](docs/BUILD.md#find-and-open-known-notes) to return to known notes and [named searches](docs/BUILD.md#save-and-run-named-searches) to rerun queries. The [terminal workspace](docs/BUILD.md#terminal-workspace) opens Home and supports keyboard navigation among notes, results and private Scratch. The [note editor](docs/BUILD.md#edit-and-read-a-note) has styled, raw and read-only views with selection, find and replace, clipboard and footnote controls. Use [keyboard knowledge navigation](docs/BUILD.md#keyboard-knowledge-navigation) to browse folders, edit metadata, resolve links and revisit search passages. Use [keyboard profiles and private preferences](docs/BUILD.md#preferences-and-keyboard-profiles) to customize shortcuts, and [external editing](docs/BUILD.md#edit-in-an-external-editor) to edit a copy with a trusted editor. Use [capture variants and templates](docs/BUILD.md#capture-and-template-preview) to turn a thought into an Inbox entry, note, task, append or template instance. Try the [five-minute working preview](docs/PREVIEW.md). Use [outline and section actions](docs/BUILD.md#navigate-and-restructure-sections) to fold, narrow or restructure a note. Use [extract, promote and refile](docs/BUILD.md#extract-promote-and-refile) to move material between notes and folders with a preview and grouped undo. Use [merge and demotion](docs/BUILD.md#merge-notes-and-demote-folders) to combine notes with field choices or return an overview to a regular note. Open [Tasks](docs/BUILD.md#find-and-edit-tasks) to filter explicit tasks, jump to their source and review separate checklist and subtask counts. The terminal offers to complete a parent when the work is finished and asks before closing it early. Use [Attachments](docs/BUILD.md#attach-and-open-files) to import managed files, link external paths, capture clipboard images and search attachment metadata. See [attachment recovery](docs/RECOVERY.md#recover-managed-attachments) to detach files, restore individual copies and review revision expiry before purge. Use [Markdown import](docs/BUILD.md#import-a-markdown-directory) to preview folders, select notes and files, and copy a tree with stable wiki links. Use [Markdown export](docs/BUILD.md#export-markdown-and-transfer-notes) for a portable reading copy or an original bundle that transfers notes, links and selected assets into another library. Use [verified backup and restore](docs/RECOVERY.md#back-up-and-restore-a-library) to recover a whole library, including history, Trash and private state, at a new path.

Use the [Linux installation guide](docs/INSTALL.md) to build, install or roll back the local executable. Use the [command reference and keyboard tour](docs/COMMANDS.md) to try the optional demo library. See the [quality audit](docs/QUALITY.md) for recovery checks, narrow terminals and measured search times. The [first release review](docs/RELEASE-REVIEW.md) recommends **hold**. [Repair a reference after purge](docs/BUILD.md#repair-a-reference-after-purge) from the CLI or Broken links. [Search and switch measurements](docs/QUALITY.md#r03--search-and-switch-latency) met the warm 10,000-note targets. The next release repair is [R04](tasks/R04.md). Keep the same working tree across sessions. See [model guidance](docs/MODELS.md) and [the ledger](STATUS.md).

## Where to look

| File | Purpose |
|---|---|
| [Mnemode-roadmap.md](Mnemode-roadmap.md) | 60 product decisions. Decisions 39–60 are recommended defaults adopted under the owner’s instruction. |
| [STATUS.md](STATUS.md) | Clickable session order, suggested model, effort, status and evidence. |
| [AGENTS.md](AGENTS.md) | Instructions for a new Codex session with no chat history. |
| [Stack brief](docs/STACK-BRIEF.md) | Weighted comparison, technical uncertainties and tests that could change the choice. |
| [Decision coverage](docs/COVERAGE.md) | Find the delivery task and verification scenario for any roadmap decision. |
| [Decision records](decisions/README.md) | Where to record the chosen stack, architecture and portable data format. |
| [Examples](examples/README.md) and [acceptance checks](docs/ACCEPTANCE.md) | Seed documents and twelve reproducible behavior scenarios. |
| [Continuation prompts](prompts/CONTINUE.md) | Start a task, resume incomplete work or request a review. |
| [Handoff template](sessions/TEMPLATE.md) | What each session must leave for the next one. |

## Delivery sequence

| Tasks | Exit condition |
|---|---|
| 00 | A comparison backed by sources, followed by an explicit stack choice. |
| 01–02 | Technical boundaries, recovery strategy, durable format and golden examples. |
| 03–06 | First usable offline capture, edit, save and reopen loop. |
| 07–23 | Working preview with real storage, search, linking, terminal editing and capture. |
| 24–37 | Complete structural editing, tasks, files, interchange and verified recovery. Release review with measured evidence. |
| R01–R06 | Repair references and title collisions, improve responsiveness, verify Linux desktops and repeat acceptance. |
| 38 | First follow-up for smart-folder shortcuts. |
| F01–F09 | Optional future design sessions, each ending in a proposal and smaller implementation tasks. |

There are 54 task files. Each can start in a fresh conversation once its prerequisites are present. The numbered track is sequential. Update the roadmap and ledger together if the owner changes scope.

## First milestone to demonstrate

Pipe a short note into the active library from a terminal. Open Mnemode, find the captured text, edit the Cyrillic phrase, save, exit and read the changed note from the CLI. This tiny workflow tests the essential promise before investing in advanced search and presentation.

The project root already contains the planning documents. Add production source directories only after the stack and architecture decisions. No special extension, task runner or global Codex configuration is needed to read the package.
