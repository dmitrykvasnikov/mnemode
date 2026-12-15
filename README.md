# Mnemode · Codex project handoff

A terminal-first Markdown knowledge system. Capture a thought, give it structure over time and find it again without depending on a server.

**Next up is [task 06](tasks/06.md)**, the first terminal editor loop. The CLI can create a format-v1 library, capture quoted text or a pipe to Inbox, list notes and retrieve their Markdown. See the [runnable capture example](docs/BUILD.md#cli-capture-and-retrieval), [architecture](decisions/ARCHITECTURE.md), [durable format](decisions/FORMAT.md) and [golden examples](examples/format-v1/README.md).

## Continue the project

Open this directory as the project root and use the restart prompt at the end of the [task 05 handoff](sessions/05.md). Keep the same working tree across sessions. See [model guidance](docs/MODELS.md) and [the ledger](STATUS.md).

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
| 38 | First follow-up for smart-folder shortcuts. |
| F01–F09 | Optional future design sessions, each ending in a proposal and smaller implementation tasks. |

There are 48 task files. Each can start in a fresh conversation once its prerequisites are present. The numbered track is sequential. Update the roadmap and ledger together if the owner changes scope.

## First milestone to demonstrate

Pipe a short note into the active library from a terminal. Open Mnemode, find the captured text, edit the Cyrillic phrase, save, exit and read the changed note from the CLI. This tiny workflow tests the essential promise before investing in advanced search and presentation.

The project root already contains the planning documents. Add production source directories only after the stack and architecture decisions. No special extension, task runner or global Codex configuration is needed to read the package.
