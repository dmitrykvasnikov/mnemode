# Session ledger

Tasks **00–37** are complete on local master through `fbb08f3`. **Release on hold.** The [acceptance review](docs/RELEASE-REVIEW.md) found three failed and three unverified decisions. [R01](sessions/R01.md) is integrated through `bfad460`. [R02](sessions/R02.md) verified title collision recovery and is integrated into local master. [R03](sessions/R03.md) met the [warm 10k targets](docs/QUALITY.md#r03--search-and-switch-latency). Its verified changes await owner-approved local integration on `task/R03`. Next is [R04](tasks/R04.md) after integration. Follow the [repair plan](sessions/release-plan.md) through R06. Task 38 waits for first-release acceptance. The F-series remains optional.

The [preview distribution build](sessions/dist.md) is done. Run [`./build.sh`](docs/INSTALL.md#build-a-preview-to-share) to rebuild the archive.

The [offline user manual](docs/manual.html) covers the Linux preview. See the [manual handoff](sessions/manual.md).

The [Git setup handoff](sessions/git-setup.md) records the ignore rules and task branch workflow.

Suggested states include **ready**, **queued**, **in progress**, **awaiting owner**, **partial**, **blocked**, **done** and **deferred**. When finishing a session, update its status and link the evidence in the last column. For a verified, completed task, append `[done]` to its file heading. Check the actual files if the ledger is stale.

| Task | Phase | Suggested model | Effort | State | Session evidence |
|---|---|---|---|---|---|
| [00 · Stack discussion](tasks/00.md) | Discussion | GPT-6.3 Astra | Medium | done | [Rust decision and comparison](decisions/STACK.md) · [Handoff](sessions/00.md) |
| [01 · Architecture and failure boundaries](tasks/01.md) | Design | GPT-6.3 Astra | Medium | done | [Architecture](decisions/ARCHITECTURE.md) · [Handoff](sessions/01.md) |
| [02 · Durable format and compatibility](tasks/02.md) | Design | GPT-6.3 Astra | Extra high | done | [Format](decisions/FORMAT.md) · [Golden examples](examples/format-v1/README.md) · [Verification and handoff](sessions/02.md) |
| [03 · Project skeleton and offline smoke test](tasks/03.md) | Skeleton | GPT-6.2 Sol | Medium | done | [Build instructions](docs/BUILD.md) · [Verification and handoff](sessions/03.md) |
| [04 · Library creation and note round trip](tasks/04.md) | Skeleton | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/04.md) |
| [05 · Pipe capture and retrieval](tasks/05.md) | Skeleton | GPT-6.2 Sol | Medium | done | [Verification and handoff](sessions/05.md) |
| [06 · First terminal editor loop](tasks/06.md) | Skeleton | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/06.md) |
| [07 · Concurrent writes and draft recovery](tasks/07.md) | Preview | GPT-6.3 Astra | Extra high | done | [Verification and handoff](sessions/07.md) · [Recovery procedure](docs/BUILD.md#recover-an-interrupted-edit) |
| [08 · Reversible multi-file edits and revisions](tasks/08.md) | Preview | GPT-6.3 Astra | Extra high | done | [Verification and handoff](sessions/08.md) · [Revision commands](docs/BUILD.md#inspect-and-restore-revisions) |
| [09 · Markdown structure and exact ranges](tasks/09.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/09.md) · [Source positions](docs/BUILD.md#read-markdown-structure-and-edit-by-source-range) |
| [10 · Rebuildable index and external changes](tasks/10.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/10.md) · [Index commands](docs/BUILD.md#inspect-and-rebuild-the-index) |
| [11 · Libraries, virtual folders and overviews](tasks/11.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/11.md) · [Navigation commands](docs/BUILD.md#navigate-and-edit-virtual-folders) |
| [12 · Properties, tag filters and aliases](tasks/12.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/12.md) · [Metadata commands](docs/BUILD.md#edit-and-filter-note-metadata) |
| [13 · Stable linking and research views](tasks/13.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/13.md) · [Link commands](docs/BUILD.md#follow-and-edit-stable-links) |
| [14 · Related notes and external references](tasks/14.md) | Preview | GPT-6.2 Sol | Medium | done | [Verification and handoff](sessions/14.md) · [Relationship commands](docs/BUILD.md#edit-related-notes-and-external-references) |
| [15 · Trash, restore and permanent removal](tasks/15.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/15.md) · [Trash commands](docs/BUILD.md#move-notes-to-trash-restore-or-purge) |
| [16 · Full text and structured queries](tasks/16.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/16.md) · [Query commands](docs/BUILD.md#search-text-and-filter-notes) |
| [17 · Quick switcher and named searches](tasks/17.md) | Preview | GPT-6.2 Sol | Medium | done | [Verification and handoff](sessions/17.md) · [Named search commands](docs/BUILD.md#save-and-run-named-searches) |
| [18 · TUI buffers, navigation and Scratch](tasks/18.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/18.md) · [Terminal workspace](docs/BUILD.md#terminal-workspace) |
| [19 · Editor controls and rendering](tasks/19.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/19.md) · [Editor controls](docs/BUILD.md#edit-and-read-a-note) |
| [20 · TUI knowledge navigation](tasks/20.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/20.md) · [Keyboard walkthroughs](docs/BUILD.md#keyboard-knowledge-navigation) |
| [21 · Preferences, key profiles and external editing](tasks/21.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/21.md) · [Settings and key profiles](docs/BUILD.md#preferences-and-keyboard-profiles) · [External editing](docs/BUILD.md#edit-in-an-external-editor) |
| [22 · Templates and all capture paths](tasks/22.md) | Preview | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/22.md) · [Capture and templates](docs/BUILD.md#capture-and-template-preview) |
| [23 · Working preview review](tasks/23.md) | Preview | GPT-6.3 Astra | Medium | done | [Preview and demo](docs/PREVIEW.md) · [Verification and handoff](sessions/23.md) |
| [24 · Outline navigation and local restructuring](tasks/24.md) | Release | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/24.md) · [Section commands](docs/BUILD.md#navigate-and-restructure-sections) |
| [25 · Extract, promote and refile](tasks/25.md) | Release | GPT-6.3 Astra | Extra high | done | [W5, recovery and handoff](sessions/25.md) · [Transfer commands](docs/BUILD.md#extract-promote-and-refile) |
| [26 · Merge notes and demote folders](tasks/26.md) | Release | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/26.md) · [Merge and demotion commands](docs/BUILD.md#merge-notes-and-demote-folders) |
| [27 · Task discovery and global task view](tasks/27.md) | Release | GPT-6.2 Sol | Extra high | done | [W4, verification and handoff](sessions/27.md) · [Task commands](docs/BUILD.md#find-and-edit-tasks) |
| [28 · Assisted completion and progress](tasks/28.md) | Release | GPT-6.2 Sol | Medium | done | [W6, verification and handoff](sessions/28.md) · [Task commands](docs/BUILD.md#find-and-edit-tasks) |
| [29 · Attachment import and external links](tasks/29.md) | Release | GPT-6.2 Sol | Extra high | done | [Verification and handoff](sessions/29.md) · [Attachment commands](docs/BUILD.md#attach-and-open-files) |
| [30 · Attachment lifetime and revisions](tasks/30.md) | Release | GPT-6.3 Astra | Extra high | done | [W7, verification and handoff](sessions/30.md) · [Attachment recovery](docs/RECOVERY.md) |
| [31 · Markdown directory import](tasks/31.md) | Release | GPT-6.2 Sol | Extra high | done | [W8 import, recovery and handoff](sessions/31.md) · [Import commands](docs/BUILD.md#import-a-markdown-directory) |
| [32 · Markdown export and library transfer](tasks/32.md) | Release | GPT-6.2 Sol | Extra high | done | [W8 export, transfer and handoff](sessions/32.md) · [Export and transfer commands](docs/BUILD.md#export-markdown-and-transfer-notes) |
| [33 · Verified backup and restoration](tasks/33.md) | Release | GPT-6.3 Astra | Extra high | done | [W9, verification and handoff](sessions/33.md) · [Backup and restore commands](docs/RECOVERY.md#back-up-and-restore-a-library) |
| [34 · CLI and TUI contract audit](tasks/34.md) | Release | GPT-6.2 Sol | Extra high | done | [W10, verification and handoff](sessions/34.md) · [Command reference](docs/COMMANDS.md) |
| [35 · Stress, recovery and accessibility audit](tasks/35.md) | Release | GPT-6.3 Astra | Extra high | done | [W11, W12 and handoff](sessions/35.md) · [Quality audit](docs/QUALITY.md) |
| [36 · Package for Linux and document upgrades](tasks/36.md) | Release | GPT-6.2 Sol | Extra high | done | [Linux install and upgrade](docs/INSTALL.md) · [Verification and handoff](sessions/36.md) |
| [37 · First release acceptance review](tasks/37.md) | Release | GPT-6.3 Astra | Medium | done | [Release review · HOLD](docs/RELEASE-REVIEW.md) · [Handoff](sessions/37.md) |
| [R01 · Repair references after permanent deletion](tasks/R01.md) | Release repair | GPT-6.3 Astra | Extra high | done | [W2, repair checks and handoff](sessions/R01.md) · [Repair guide](docs/BUILD.md#repair-a-reference-after-purge) |
| [R02 · Resolve title collisions without losing input](tasks/R02.md) | Release repair | GPT-6.2 Sol | Extra high | done | [W3, W4 and collision checks](sessions/R02.md) · [Collision guide](docs/BUILD.md#resolve-a-title-collision) |
| [R03 · Reduce search and switch latency](tasks/R03.md) | Release repair | GPT-6.3 Astra | Extra high | done | [W3, W12 and handoff](sessions/R03.md) · [Timings and profile](docs/QUALITY.md#r03--search-and-switch-latency) |
| [R04 · Show progress and cancel long operations](tasks/R04.md) | Release repair | GPT-6.3 Astra | Extra high | ready | — |
| [R05 · Verify Linux desktop and accessibility](tasks/R05.md) | Release repair | GPT-6.2 Sol | Extra high | queued | — |
| [R06 · Recheck first release acceptance](tasks/R06.md) | Release repair | GPT-6.3 Astra | Extra high | queued | — |
| [38 · Smart-folder shortcuts](tasks/38.md) | Follow-up | GPT-6.2 Sol | Extra high | queued | — |
| [F01 · Research and Inbox review](tasks/F01.md) | Future | GPT-6.2 Sol | Medium | deferred | — |
| [F02 · Schemas and labeled relationships](tasks/F02.md) | Future | GPT-6.3 Astra | Medium | deferred | — |
| [F03 · Agenda and custom workflows](tasks/F03.md) | Future | GPT-6.3 Astra | Medium | deferred | — |
| [F04 · Advanced queries and structural tools](tasks/F04.md) | Future | GPT-6.2 Sol | Extra high | deferred | — |
| [F05 · Advanced terminal and Markdown features](tasks/F05.md) | Future | GPT-6.3 Astra | Medium | deferred | — |
| [F06 · Attachment manager and previews](tasks/F06.md) | Future | GPT-6.2 Sol | Extra high | deferred | — |
| [F07 · Interchange and backup automation](tasks/F07.md) | Future | GPT-6.2 Sol | Extra high | deferred | — |
| [F08 · Desktop GUI and wider platform support](tasks/F08.md) | Future | GPT-6.3 Astra | Medium | deferred | — |
| [F09 · Multiple libraries and local-first sync](tasks/F09.md) | Future | GPT-6.3 Astra | Extra high | deferred | — |
