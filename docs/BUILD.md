# Build and test Mnemode

Use Linux with a C compiler, a native linker and libc development files, stable Rust and Cargo 1.96 or later, and rustfmt. The build compiles SQLite with FTS5 into the binary. Task 03 used Rust and Cargo 1.96.0 with rustfmt 1.9.0-stable on x86-64 Arch Linux. The build uses one Cargo package. `Cargo.toml` pins clap to 4.5.53 and `Cargo.lock` pins the full dependency graph.

## Prepare the build environment

From the repository root, confirm the toolchain and stage the locked crates while online. With rustup, run `rustup toolchain install 1.96.0 --profile minimal --component rustfmt` if you need the exact tested toolchain. Prefix the Cargo commands below with `cargo +1.96.0` in place of `cargo` to select it.

```sh
rustc --version
cargo --version
rustfmt --version
cargo fetch --locked
```

For offline work, keep the installed toolchain and the populated Cargo cache together with the source and lockfile. The CLI has no network or graphical requirement at runtime.

## Format, test and build offline

Run from the repository root using the same Cargo cache as the fetch step. The fresh target directory forces compilation without relying on artifacts from a previous build.

```sh
(
  set -eu
  export CARGO_TARGET_DIR="$(mktemp -d)"
  cargo fmt --all -- --check
  cargo test --frozen
  cargo build --frozen --release
  "$CARGO_TARGET_DIR/release/mnemode" --help
  "$CARGO_TARGET_DIR/release/mnemode" --version
  printf 'Release binary at %s\n' "$CARGO_TARGET_DIR/release/mnemode"
)
```

Use `cargo fmt --all` to apply formatting. Use `cargo test --frozen --test cli` to run the CLI integration tests. They launch separate processes with a cleared environment, fresh working, home and XDG paths, and either null or piped stdin. The tests remove their disposable directories.

See the [quality audit](QUALITY.md) for the W11 crash, storage and terminal checks and the W12 release benchmark. Run each size separately to collect peak memory.

## CLI capture and retrieval

Use `--library PATH` for each library operation. The path applies to one invocation. Run `mnemode --help` for usage and `mnemode --version` for the package version. With terminal input and output, omit the subcommand to open Home. Omit the library path too if you want to open or create a library from Home. Batch invocations require a subcommand. The [Linux package](INSTALL.md) also installs the executable under the short name `mn`.

See the [command reference and keyboard tour](COMMANDS.md) for output formats, terminal equivalents and the optional demo library.

| Command | Result |
|---|---|
| `library create` | Initializes a fresh directory under an existing parent. |
| `library open` | Opens the selected library's Home in a terminal. |
| `library list [DIRECTORY]` | Discovers library candidates directly inside a directory. Defaults to the current directory and runs without opening any library. Add `--json` for IDs and paths. |
| `capture [TEXT]` | Appends a UTC RFC 3339 heading and UTF-8 Markdown to Inbox or the configured quick capture note. Prints the full note ID. An omitted argument reads stdin through EOF. |
| [Capture variants and templates](#capture-and-template-preview) | Capture tasks and notes, append to a chosen note and make new copies from templates. |
| [`attachment`](#attach-and-open-files) | Import, link, list, open, detach and [recover files](RECOVERY.md). |
| [`import`](#import-a-markdown-directory) | Preview selected Markdown and asset copies, then apply the reviewed plan. |
| [`backup create`, `backup verify`, `restore`](RECOVERY.md#back-up-and-restore-a-library) | Back up the library and private state, verify offline and recover at a fresh location. Only creation takes `--library`. |
| [`tasks`](#find-and-edit-tasks) | List explicit tasks and complete or reopen a reviewed task in its source note. |
| `show [NOTE]` or `note show [NOTE]` | Writes the note's Markdown body byte-for-byte. Omit the target for Inbox. Use a full ID, unique ID prefix or absolute virtual note path. |
| [`history`](#inspect-and-restore-revisions) | Lists, previews, restores and undoes saved edits. |
| `list` or `note list` | Lists active notes in full ID order, with tab-separated note ID, folder ID and title. Titles escape control characters and backslashes. Add `--json` for an array. |
| [`tree`, `folder`, `note`](#navigate-and-edit-virtual-folders) | Browse the hierarchy, manage branches and move or rename notes. |
| [`note extract`, `note promote`, `note refile`](#extract-promote-and-refile) | Preview and apply transfers with one grouped undo. |
| [`note merge`, `folder demote`](#merge-notes-and-demote-folders) | Review field choices, link redirection and folder changes before applying a reversible plan. |
| [`note edit ID`](#edit-in-an-external-editor) | Edit a note body with the trusted foreground editor. |
| `note edit NOTE --stdin` | Replace a note's body with piped UTF-8, then print its ID. Empty input clears the body. Concurrent changes stop the save. |
| [`settings`](#preferences-and-keyboard-profiles) | Show effective preferences or find and reset a private settings file. |
| [`metadata`, `property`, `tag`](#edit-and-filter-note-metadata) | Inspect and edit note metadata, resolve aliases, and manage library fields and tags. |
| [`link`](#follow-and-edit-stable-links) | Follow links, inspect research views, and edit selected occurrences. |
| [`related`, `reference`](#edit-related-notes-and-external-references) | Edit curated note relationships and external citations. |
| [`find`](#search-text-and-filter-notes) | Search passages and apply structured filters to ordinary notes. |
| [`switch`, `bookmark`](#find-and-open-known-notes) | Rank and open known notes, show recents and manage bookmarks. |
| [`search`](#save-and-run-named-searches) | Manage named searches and evaluate saved queries. |
| [`index status`, `index list`, `index rebuild`](#inspect-and-rebuild-the-index) | Check cache freshness, discover indexed notes and rebuild the disposable database. |
| [`doctor`](#inspect-and-rebuild-the-index) | Inspect source and cache health without writing. |

Quote text containing spaces and use `capture -- '…'` for text beginning with a hyphen. Pass quoted text or a pipe to capture. An empty or whitespace-only capture is a usage error. Commands print data to stdout and diagnostics to stderr.

| Exit | Meaning |
|---:|---|
| 0 | Success, including help, version and empty output. |
| 1 | Operation failure, such as a malformed library or an I/O failure. |
| 2 | Usage error, including missing commands and empty or non-UTF-8 capture input. |
| 3 | Missing library selection, path or note. |
| 4 | Ambiguous ID or write conflict, including an existing destination for library creation. |
| 130 | Index rebuild cancelled. |

Run this example from the repository root with the staged Cargo cache. Each command opens the disposable library in a new process. The final `show` uses the ID returned by capture after both capture processes have exited.

```sh
(
  set -eu
  cargo build --frozen
  mn_bin="${CARGO_TARGET_DIR:-target}/debug/mnemode"
  demo_dir="$(mktemp -d)"
  trap 'rm -rf -- "$demo_dir"' EXIT

  "$mn_bin" --library "$demo_dir/library" library create
  inbox_id="$(printf '%s\n' 'Первая строка' 'вторая строка' |
    "$mn_bin" --library "$demo_dir/library" capture)"
  "$mn_bin" --library "$demo_dir/library" capture 'Ещё одна мысль'
  "$mn_bin" --library "$demo_dir/library" list
  "$mn_bin" --library "$demo_dir/library" show "$inbox_id"
)
```

## Capture and template preview

All commands below use `mnemode --library PATH`. A successful write prints the destination note ID. Give Markdown as one quoted argument, pipe UTF-8, or explicitly pass `--clipboard` as the input source. Keep the same argument and input bytes when applying a preview.

| CLI action | Destination | TUI shortcut and palette action |
|---|---|---|
| `capture [TEXT]` | Timestamped Inbox entry or the configured quick capture note. | Alt+1 · Quick capture |
| `capture --note [--title TITLE] [--folder FOLDER] [TEXT]` | New note in Inbox or the chosen folder. With no title, use the first meaningful line. | Alt+2 · Capture as note |
| `capture --task [TEXT]` | Standalone `- [ ] TODO` item in Inbox. | Alt+3 · Capture as task |
| `capture --append NOTE [TEXT]` | Existing ordinary note by ID, unique prefix, unique title or absolute note path. | Alt+4 · Append to note |
| `capture --template TEMPLATE [--title TITLE] [--folder FOLDER] [TEXT]` | New note in the template's configured folder or Inbox. An explicit folder overrides the configuration. | Alt+5 · Use a template |

A note path includes its folder and title, for example `/Work/Meeting notes`. Escape slash and backslash inside a component as `\/` and `\\`. If a title is ambiguous, pick a path or ID. For a duplicate title, see [resolve a title collision](#resolve-a-title-collision). `library capture-target NOTE` sets the quick capture destination by ID. Omit NOTE to reset it to Inbox. Task capture always uses Inbox. If the configured note is missing or no longer ordinary, reset or update the destination.

Create Templates subfolders with `folder create NAME --parent /Templates`. Author one with `note new TITLE --folder '/Templates/NAME' --text BODY`, or copy a saved note with `template save NOTE [--title TITLE] [--folder FOLDER]`. The TUI palette offers **Browse templates** and **Save as template**. Copies carry authored note metadata. They receive a new ID and timestamps and keep their own body.

- `template list --json` shows template IDs, titles, folders and configured destinations.
- `template default FOLDER [TEMPLATE]` sets or clears a folder's default. Ordinary note creation uses the destination folder's own default. Use `note new TITLE --blank`, `capture --note --blank`, or **New blank note** to bypass it. The palette also offers **Folder default template**.
- `template destination TEMPLATE [FOLDER]` sets or clears the destination used when explicitly selecting that template. The palette offers **Template destination** and **Quick capture destination**.
- Template bodies support `{{title}}`, UTC `{{date}}`, `{{time}}`, `{{datetime}}`, the destination path `{{folder}}`, `{{clipboard}}` and `{{cursor}}`. Substitution is literal and runs once in the template body. The renderer emits unknown tokens literally. The first cursor token places the TUI caret and all cursor tokens emit no text. Additional capture text is appended as Markdown. Editing the template affects future instances.
- In a TUI capture form, Tab chooses the next field, terminal paste inserts text and Ctrl+J enters a new line in the Markdown field. Enter opens the preview. Enter again saves, Backspace returns to the form, and Esc cancels. Use Ctrl+V to read the in-app clipboard or, if it has no text, the desktop clipboard. When previewing a template that asks for clipboard text, use Ctrl+B to supply it explicitly. In the CLI, use `--template-clipboard` to authorize that substitution.

For desktop reads on Linux, Mnemode uses `wl-paste` when `WAYLAND_DISPLAY` is set and `xclip` when only `DISPLAY` is set. Empty or unavailable clipboard text cancels that read. Paste directly into the form or pass text on stdin when a desktop clipboard is unavailable. [Wayland options](https://man.archlinux.org/man/wl-paste.1.en) · [X11 options](https://man.archlinux.org/man/xclip.1)

### W4 walkthrough · Capture variants

In a disposable library, run the following after setting `mn_bin` to your binary and `demo_dir` to an empty temporary directory. The preview shows the destination, the Markdown, the cursor byte offset when present, and an `expected` token. Apply with the original arguments and the token from that preview. A changed target, template or rendered result requires a new preview.

```sh
mn_demo() { "$mn_bin" --library "$demo_dir/library" "$@"; }
mn_demo library create
printf '%s\n' 'Мысль' 'Вторая строка' | mn_demo capture
mn_demo capture --note 'Заметка о чтении'
mn_demo capture --task 'Проверить источники'
mn_demo capture --append '/Inbox/Заметка о чтении' 'Уточнение'
mn_demo folder create Work
mn_demo note new Reading --folder /Templates --text '# {{title}}

{{date}} — {{cursor}}'
mn_demo template destination Reading /Work
mn_demo capture --template Reading --title 'Чтение' --preview
mn_demo capture --template Reading --title 'Чтение'
mn_demo capture --template Reading --title 'Продолжение'
mn_demo show
```

Check the two new IDs, the timestamped Inbox entry and the literal TODO marker. Use `--expect TOKEN` to apply a reviewed preview. Explicit CLI arguments can also save directly as above. Open [Tasks](#find-and-edit-tasks) or run `tasks list` to find the captured item in Inbox. Run `python3 tests/capture_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"` for W4 and `python3 tests/terminal_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"` for the W1 edit and reopen workflow.

## Navigate and edit virtual folders

Use `mnemode --library PATH` before the commands below. Give a folder's full ID, a unique ID prefix or an absolute virtual path such as `'/Programming/Haskell'`. Use `/` as the root when creating or moving folders. Within a name, escape literal slash and backslash as `\/` and `\\`. Folder components and folder-local titles compare by trimmed Unicode case-folded NFC. Output retains display spelling.

| Command | Result |
|---|---|
| `tree [FOLDER]` | Walk the chosen subtree, or all folders. Indentation shows depth and the tagged rows give an ID and a quoted folder path or title. Empty folders have their own row. An overview appears first and once in its folder. |
| `folder create NAME [--parent FOLDER]` | Create an empty folder and print its ID. The default parent is the virtual root. |
| `folder overview FOLDER [NOTE]` | Assign a direct ordinary note by ID or unique prefix. Omit the note to clear the assignment. |
| `folder rename FOLDER NAME` | Preview a branch rename. |
| `folder move FOLDER PARENT [--name NAME]` | Preview moving a branch. If a sibling has the same name, choose a new name or cancel. |
| `folder demote FOLDER --into DESTINATION` | Turn a folder’s overview back into a regular note and reassign all its other contents. |
| `folder delete FOLDER [--refile-to FOLDER]` | Preview removing a folder. A populated folder requires a destination outside its branch. Its immediate child folders and direct notes go to that destination. |
| `note new TITLE [--folder FOLDER] [--text MARKDOWN]` | Create a note, defaulting to Inbox. Without `--text`, the command reads a pipe through EOF or creates an empty note from a terminal. |
| `note move ID FOLDER [--title TITLE]` | Move a note without changing its ID or filename. If it was the source overview, clear the assignment in the same revision. |
| `note rename ID TITLE` | Change a note's title in its current folder. |

For a branch rename, move or deletion, review the rows and repeat the same command with `--expect TOKEN` from the first line. A blocked deletion preview shows the contents and the reason it cannot proceed. Stop after the preview to cancel. A changed scope requires a fresh preview. Confirmation prints the grouped revision ID when a change is saved. The Inbox note and the Inbox and Templates roots have required roles. An edit that would strand a default template or introduce an invalid overview reports a conflict. For a note title conflict, choose `--title` for the move, review an explicit merge with the existing note, or cancel.

Branch previews show saved queries that mention `folder:` for manual review. Include `--rewrite-search ID QUERY` to preview a specific replacement alongside the branch change. Repeat the flag for additional queries and pass the same choices at confirmation.

Press Ctrl+L in the terminal editor and enter the directory of an existing library. Enter opens it and Esc cancels. A dirty buffer is saved in its original library before the switch. If saving is blocked, press `k` to keep a verified private draft and switch, or Esc to remain in the current library. Switch back to review a retained draft. The incoming library starts at Home with its own buffers, index and private drafts. A failed open leaves the current buffer available. CLI selection remains per invocation through `--library`.

### Resolve a title collision

**New note**, **Capture as note** and **Metadata → Title** identify the existing note by folder, title and full ID. Choose **Different title** or press `r` in a capture form to keep the Markdown and enter a replacement. A renamed note keeps its ID, so inbound links still resolve. Press Esc to cancel. Titles may match in different folders.

Choose **Review explicit merge** or press `m` in a capture form. Review the destination, resulting Markdown, anchor and reference changes, and any conflicting fields. Choose a value for each conflict and select **Apply reviewed merge** to save. A capture merge has only an existing destination. Merging a saved note keeps the destination ID, redirects source references and moves the saved source to Trash. A changed participant requires a fresh review. Use **Undo last transfer** or `history undo OPERATION` to restore the previous versions.

With stdin, stdout and stderr attached to terminals, `note new`, `capture --note` and `note rename` also offer `r` for a different title, `m` to review an eligible merge and `c` to cancel. Type `merge` after reading the preview to confirm. Prompts go to stderr. A successful interactive write prints the note ID to stdout. The merge confirmation on stderr includes the operation ID for undo.

In batch mode, a collision returns exit 4 with the existing note's folder, title and full ID on stderr and empty stdout. Repeat with a different positional title for `note new` or `note rename`, or with `capture --note --title TITLE`. Keep the original argument text or replay the same input bytes if using a pipe.

For a batch merge of a proposed note, pass the existing note's full ID to `--merge-into` and preview using the original title and input. For example, `note new ПРОБА --text вторая --merge-into ID --preview` prints a JSON plan. For any field marked as a conflict, add `--choose FIELD source` or `--choose FIELD destination` and preview again. Repeat the reviewed invocation with `--expect TOKEN` in place of `--preview` to apply. The result gives `destination` and `operation`. The same flags work with `capture --note`. For two saved notes, use [the existing note merge command](#merge-notes-and-demote-folders) with the full source and destination IDs.

Run `python3 -B tests/collision_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"` to verify batch, interactive CLI and terminal collision handling with disposable libraries.

## Inspect and restore revisions

Run the following commands with `mnemode --library PATH`. Use the full operation and note IDs printed by `history list`. History records changed saves, captures, new notes and navigation edits. Each row represents one complete operation, even when it affected several files.

| Command | Result |
|---|---|
| `history list` | Newest first, with tab-separated operation ID, UTC time, save type and comma-separated note IDs. |
| `history preview OP` | A confirmation token on the first line, followed by each note ID and SHA-256 values for the original, saved and current sources. A dash means absent. A merge shows the archived side with a `trash:` digest. |
| `history show OP ID` | Exact saved Markdown including front matter. Use `library.json` in place of a note ID to inspect a companion change. Add `--before` to see the original. No original exists for a new note. |
| `history undo OP` | Reverse all edits in the group if every saved version still matches disk. Undo can also restore a merge source from Trash or withdraw a checked extraction. |
| `history restore OP --expect TOKEN` | Restore the group's saved content or navigation. Add `--before` to select the originals after reviewing intervening edits. |

Review every member with `history show` and compare against the live sources before using the token. Restore rechecks the operation, local library, current paths and raw digests under the write lock. If the preview is stale, review a fresh one. An absent note, different creation time, unexpected home, duplicate identity or conflicting title stops the edit. For a structural restore, the current companion must match one of the recorded versions. Undo requires the saved result. For ordinary edits, undo and restore preserve other current header fields, stamp changed notes with a fresh modification time and print the new operation ID. A request that would change nothing leaves history alone and reports a conflict. The history viewer has no Markdown execution or rendering step.

[Transfers](#extract-promote-and-refile), [merge and demotion](#merge-notes-and-demote-folders) and [repairs after purge](#repair-a-reference-after-purge) require the exact opposite side of the group, including note paths, plus unchanged library structure and other referring sources. Undo restores the exact reviewed files, including their original modification times. The new group has its own save time. A withdrawn extraction has a before image and an absent saved image. View it with `history show OP ID --before`. Each transfer or reversal counts separately towards the revision limit so a matching restored image cannot hide the previous undo step.

This disposable example restores the first capture after a second save, then undoes the restore.

```sh
(
  set -eu
  mn_bin="${CARGO_TARGET_DIR:-target}/debug/mnemode"
  demo_dir="$(mktemp -d)"
  trap 'rm -rf -- "$demo_dir"' EXIT
  demo_library() { "$mn_bin" --library "$demo_dir/library" "$@"; }
  demo_library library create
  id="$(printf '%s\n' 'Привет' | demo_library capture)"
  first="$(demo_library show "$id")"
  op="$(demo_library history list | cut -f1)"
  printf '%s\n' 'Ещё одна запись' | demo_library capture
  second="$(demo_library show "$id")"
  demo_library history show "$op" "$id"
  demo_library show "$id"
  preview="$(demo_library history preview "$op")"
  printf '%s\n' "$preview"
  token="$(printf '%s\n' "$preview" | head -n 1)"
  restored="$(demo_library history restore "$op" --expect "$token")"
  test "$(demo_library show "$id")" = "$first"
  demo_library history undo "$restored"
  test "$(demo_library show "$id")" = "$second"
)
```

**Retention.** By default the store keeps the latest 20 distinct saved sources per note, identified by their raw digest. It keeps both images of a group while any member needs it. A note can therefore appear in more than 20 groups. Pass `--revision-limit N` with a positive integer to a writing command or terminal invocation to change the limit for that run. Lowering it can expire older groups throughout the library on the next save. A later increase cannot recover them. Read-only history commands never request expiry.

Consecutive idle saves to the same note within 30 seconds coalesce when the previous saved source and path match the new base. The newest group keeps the first original and the latest result. Captures, explicit saves, exit flushes that write changes and other operations break the chain. Retention runs after commit and journal retirement. An interrupted cleanup can leave extra data until the next successful save. Preserve any leftovers for inspection.

## Terminal workspace

Run `mnemode --library /path/to/library` from a terminal. Home starts with Inbox selected. Press Enter to open it. Home also offers Recent, Tasks, Missing notes, Saved searches and New note. Launching with no path offers Open library and Create library. The table shows [default profile keys](#preferences-and-keyboard-profiles).

| Key | Action |
|---|---|
| F1 | Open the command palette. Type part of a command name, use the arrows to select, and press Enter. Esc returns focus to the pane that opened it. |
| F2 | Open the fuzzy, most-recent-first buffer list. Note IDs distinguish titles that match. Use **List modified buffers** in the palette to show only unsaved work. |
| Ctrl+P | Open the [Quick switcher](#keyboard-knowledge-navigation) for notes in the active library. |
| F3 / Shift+F3 | Move to the next or previous in-note find match, wrapping at either end. |
| F4 / F5 | Go back or forward through open locations, restoring the cursor or selected row. Closing a buffer removes its locations from navigation history. |
| F6 | Cycle focus through the editor and visible sidebars. |
| Ctrl+F | Find a case-sensitive literal in the current view. Matches update as you type. Enter keeps the current match and Esc restores the starting cursor. |
| Ctrl+S | Save immediately. Notes also save after two seconds without a text change. |
| Ctrl+L | Enter the path of another library. Home opens in the destination after the current buffer is saved or its verified draft is kept. |
| Ctrl+Q | Flush edits and quit. On a failed note save, Esc returns, `k` keeps a verified draft if available and `d` explicitly discards the edits. A competing edit opens the comparison below. |

Notes open in [Styled edit](#edit-and-read-a-note). Use **Search library** to open a result buffer from a shared [find query](#search-text-and-filter-notes), or open a saved query from Home. Press Enter on a result to open its matching passage. Buffer commands include **Previous buffer**, **Next buffer**, **Last used buffer**, **Toggle buffer pin**, **Close buffer**, **Close other buffers** and **Reopen last closed buffer**. Closing a buffer leaves its note on disk. A blocked close lets you return to the buffer or press `k` if its private checkpoint can be verified. **Close other buffers** keeps pinned buffers and Home.

Use **Toggle navigation sidebar** to browse the virtual tree, bookmarks, tags, Broken links and Trash. The **Toggle inspector** command shows the current note's outline, metadata, related notes, backlinks, References and attachment context. Focus it with F6, switch sections with Left and Right, and press Enter on an outline entry to go to its heading. At 80×24 the editor and status stay visible with the panels open. Narrow terminals show the focused pane at full width. **Toggle focus mode** hides the sidebars and tabs temporarily. **Toggle tabs** stores a private preference for this library. Open buffers, pins, cursor history and sidebar arrangement are session state.

Use **Open Scratch** for private writing. Scratch writes on each edit to `scratch.md` in the same private scope as the draft registry. It has no note ID and stays outside search and task results. **Clear Scratch** is undoable in the open buffer with Ctrl+U. **Convert Scratch to note** asks for a title, saves a regular note, then clears the matching Scratch version. After an interruption, repeat the conversion with its original title and text. If conversion reports a changed target, compare the saved note and Scratch before editing either. If another session changes Scratch first, the terminal keeps your text in the current buffer. Use **Recover Scratch as note** to save that version under a separate title and return to the latest shared Scratch.

The editor periodically compares the open file with its saved bytes. If it changes or moves, the editor looks up the note by ID. A clean note buffer reloads automatically. A dirty note keeps its text and stops autosaving on conflict. Saving still checks the library for competing versions. Each edit also checkpoints a private draft. **Unprotected draft** means that recovery cannot be relied on. Keep the editor open until you can save, copy the text or restore access to private storage. See [draft recovery](#recover-an-interrupted-edit).

Run the terminal parts of W1, W10 and W11 on Linux with Python 3.11 or later. These checks use disposable libraries, isolated private state and pseudo-terminals.

```sh
cargo build --frozen
python3 tests/terminal_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/recovery_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/workspace_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/editor_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/knowledge_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/preferences_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/outline_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

## Edit and read a note

Use F1 to choose **Styled edit**, **Raw edit** or **Read only**. All three share the current Markdown body, cursor and selection. Styled edit applies Markdown styles and displays resolved link labels in place of their syntax. Raw edit shows source, including link IDs and escape characters. Read only presents the styled text with heading and emphasis markers hidden. HTML and mathematical expressions remain literal text.

Use the arrows, Home, End, Page Up and Page Down to move, or Ctrl+Home and Ctrl+End to go to the ends of the note. Hold Shift with movement keys to select text or choose **Select all text**. Use **Undo edit** (Ctrl+Z or Ctrl+U) and **Redo edit** (Ctrl+R). A pasted block and a replace-all each take one undo step. Saving keeps the open buffer's local undo history.

Edit a resolved fixed label in place. If you type a reserved character, the editor escapes it in the source. Use **Edit link label** on a native link to set fixed wording while retaining its target. Choose **Raw edit** to work on link syntax. Styled and read-only views label trashed, broken and conflicted targets. Displayed titles update when you enter the buffer or use **Refresh displayed link titles**. The shared save operation refreshes automatic fallback labels on ordinary saves with changes. [Structural edits](#navigate-and-restructure-sections) and restored buffer snapshots save the exact body. Switching views or saving an unmodified buffer preserves the file byte for byte.

**Replace in note** opens the same literal find field. Press Enter to enter a replacement, then Enter to replace one match or Ctrl+A to replace all. F3 and Shift+F3 move between matches. Replacement checks the full batch before editing. A generated link title requires a label edit or a search in Raw edit.

Ctrl+C and Ctrl+X copy and cut selected Markdown into the in-app clipboard. Ctrl+V pastes it. Your terminal's usual paste shortcut inserts text from the host clipboard. Launch with `MNEMODE_OSC52=1` to also send clipboard payloads up to 64 KiB to a terminal that supports OSC 52. The in-app copy remains available if the terminal ignores the request. The in-app clipboard lasts until you quit or switch libraries.

Place the cursor in a fenced or indented code block and run **Copy code block** to copy its code and line endings without the enclosing Markdown fences or container indentation. Basic highlighting covers fences marked Rust, Python, JavaScript, TypeScript, C, C++, shell and JSON. **Jump to footnote** goes from a reference to its definition and back to the original reference. Callouts spell out their type and highlights use text emphasis in monochrome. Use `NO_COLOR=1` at launch or **Toggle editor color** in the palette.

## Navigate and restructure sections

Press Alt+O or choose **Open outline** from F1. The inspector indents headings by depth and shows their source line numbers so repeated titles can be distinguished. Use Up and Down to select a heading and Enter to jump to it. Headings nested inside Markdown containers appear in the outline. Section commands act on the enclosing document-level section. Heading examples in code stay literal.

Use F1 for the remaining section actions. The cursor identifies the innermost section at its source position.

| Commands | Behavior |
|---|---|
| **Jump to parent section**, **Jump to previous sibling section**, **Jump to next sibling section** | Jump to the heading. An explicit jump reveals a folded target and widens the view if the destination falls outside it. |
| **Fold section**, **Unfold section**, **Fold all sections**, **Unfold all sections** | Hide or reveal section bodies and descendants. A fold keeps its heading visible with a `[folded]` marker. |
| **Fold to heading depth** | Enter a Markdown heading level from 1 to 6. Headings at that depth stay visible above folded bodies. Deeper headings collapse even when the source skips heading levels. |
| **Narrow to section**, **Widen note** | Focus the editor on a subtree or restore the full note around the current cursor. Find, replace and bulk folding operate within the current view. An edit that spans hidden text is refused. |
| **Move section up**, **Move section down** | Swap with the previous or next sibling, carrying the subtree and cursor. Widen before moving across the narrowed boundary. |
| **Promote section**, **Demote section** | Change the heading level by one for the entire subtree. The editor refuses depths outside 1–6 or changes that would split the subtree, absorb text from a neighboring section or reinterpret an ambiguous boundary. A single-line Setext heading converts to ATX when demoted to level 3. |

Folds and narrowing belong to the open buffer. Structural edits in Styled or Raw edit keep local anchors and save through the normal conflict and recovery checks. Their saves and the editor's undo and redo preserve the resulting body bytes, including stored link fallback labels. Each successful structural edit can be reversed with **Undo edit**, including after a save while the buffer remains open.

## Extract, promote and refile

Start from a saved ordinary note. In F1, choose **Extract selection** after selecting visible text, or **Extract section** with the cursor in a heading or its body. Supply a title, an optional destination folder and your choices for a child folder and a source link. Enter `y` for yes or leave the field blank for no. Extraction copies the selected Markdown into a new note, retargets any moved heading links and bypasses template defaults. A section includes its heading and descendants. Creating a folder puts the new note there as its overview.

Choose **Promote note to folder** to make the current note the overview of a new child of its current folder. Accept the title as the folder name or edit it. The original note keeps its ID, creation time, tags, references and physical path. If it was already an overview, the former folder loses that designation. Inbox must stay in Inbox.

Choose **Refile section**, type part of a title, alias, ID or path in the fuzzy picker and select a different ordinary note. Choose **End of note** or pick a parent heading by its body line number. Choose whether to leave a link. Under a heading, the subtree follows its existing children at one level deeper than the parent. At the end of the note, the root keeps its level unless it needs a shallower level to remain independent. Descendants shift by the same amount. Depth outside 1–6, duplicate anchors or changes that would reinterpret links require a different selection or destination.

Review the destination, folder roles, passage, anchor mapping and referring note IDs. Scroll with the arrows and press Home to return to **Apply reviewed transfer**. Esc cancels. The editor visits the destination after saving. **Undo last transfer** reviews and reverses the most recent transfer made in the current workspace. Use it again to step back further. Ordinary editor undo applies to local text edits. After reopening, use revision history.

### CLI transfer previews

Prefix each command with `mnemode --library PATH`. Use `switch list QUERY` for fuzzy destination choices and `link source NOTE` for the current heading bytes and body range. IDs and unique ID prefixes select ordinary notes. All selection and heading bytes refer to the full file including the header. A range includes START and excludes END. A folder accepts an ID, prefix or absolute virtual path.

| Preview command | Effect on confirmation |
|---|---|
| `note promote NOTE [--name NAME]` | Create the child folder and assign NOTE as its overview. |
| `note extract NOTE TITLE --section BYTE [--folder FOLDER] [--overview] [--link]` | Extract the subtree into a fresh note. The default destination is the source folder. With `--overview` the destination becomes the parent of a new folder named TITLE. |
| `note extract NOTE TITLE --range START END [--folder FOLDER] [--overview] [--link]` | Extract a nonempty selection with the same destination choices. |
| `note refile NOTE BYTE DESTINATION [--under PARENT_BYTE] [--link]` | Move the section into DESTINATION, optionally under the specified heading. |

The JSON preview includes an `expected` token. Stop here to cancel. To save, repeat the same arguments with `--expect TOKEN`. A changed library or choice requires a new preview. The result gives the grouped `operation`, destination ID and zero-based byte `offset` in the destination body. Use `history undo OPERATION` to reverse the entire transfer. The shared entry points are `Library::preview_transfer`, `apply_transfer` and `undo_revision`.

An optional source link goes to the extracted note or the refiled heading. When refiling an unanchored heading with a source link, the same change adds its first anchor. A destination collision, including a dangling section target, requires a fresh local anchor. Only bound heading targets change, including references inside the moved text, the source, the destination, other notes, templates and restorable Trash. Fixed labels, saved fallbacks, unrelated links, code examples and existing history retain their bytes. A malformed source or incomplete reference scan blocks the transfer.

### W5 verification

Run the following checks on Linux. They create their own disposable libraries. The CLI test copies [the Workshop overlay](../examples/format-v1/README.md#heading-transfer), refiles Monad laws across the `b2d8` collision, extracts the moved section and promotes the result. It rebuilds and checks both incoming heading links, labels and backlinks after each step and each undo. The store tests kill a separate writer during publication, recovery and withdrawal.

```sh
cargo test --frozen --test cli w5_
cargo test --frozen --test cli transfer_cli
cargo test --frozen --test library transfer_
cargo test --frozen --lib store::crash_tests
cargo build --frozen
python3 tests/transfer_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

## Merge notes and demote folders

Open the saved source note and choose **Merge note** from F1. The picker shows each candidate's folder and ID. Choose the destination that should keep its identity. Review the proposed Markdown, affected references, anchor mappings and folder roles. Select a value for each differing description, property or extension field. The overview choice controls the destination's role. **Set** makes it the overview of its current folder. **Clear** removes its own designation. **Keep** leaves the destination designation as it was. The source loses any overview designation when it goes to Trash.

The merge appends the source Markdown after the destination Markdown and keeps both headings' text. It gives a colliding source anchor a fresh local ID. Inline links inside notes, templates and restorable Trash are redirected with fixed labels and saved fallbacks intact. A previously broken source anchor stays broken. Related notes preserve distinct destinations and omit relationships between the merged notes once they converge. Typed note lists preserve their order and occurrences. Tags, aliases, external references and attachments are combined. Exact duplicate citations are combined, and distinct citations to the same URL survive. The old source title becomes an alias when it differs from the destination title. A source bookmark or quick-capture destination follows the merged note. The original source Markdown and header are available in Trash.

To demote, open **Browse folders → Folder actions → Demote folder** on a folder with an overview. Choose an existing ordinary folder outside that branch. The overview and other direct notes move there with their IDs and filenames. The destination keeps its own overview. Child folders keep their contents, overviews and descendants. Empty children move too. A title or child-folder collision blocks confirmation. Review any saved queries that mention a folder path. Return with Esc to cancel or choose **Apply reviewed folder change**.

| CLI preview command | Review and confirm |
|---|---|
| `note merge SOURCE DESTINATION [--choose FIELD SIDE] [--overview keep\|set\|clear]` | Use IDs, unique prefixes, unique titles or absolute note paths. The JSON `conflicts` rows show both values and the exact field key for `--choose`. Use `source` or `destination` once per differing field and preview again. Repeat the same arguments with `--expect TOKEN` using the JSON `expected` once all choices are set. |
| `folder demote FOLDER --into DESTINATION [--rewrite-search ID QUERY]` | Review the before and after rows for folders, note homes and roles. Use the first line as `--expect TOKEN` with the same arguments. |

A preview alone leaves authored files intact. After confirmation, use **Undo last transfer** in the same workspace or `history undo OPERATION` after reopening. Undo restores the prior tree, references and source bytes as a group. It requires the reviewed participant versions and refuses a changed Trash copy or newly introduced referrer. Review malformed properties or conflicting Markdown definitions before merging. Templates and the required Inbox note cannot serve as sources.

The disposable CLI and terminal checks exercise these paths.

```sh
cargo test --frozen --test cli merge_reviews
cargo test --frozen --test cli demotion_previews
cargo test --frozen --lib interrupted_merge
cargo build --frozen
python3 tests/merge_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

## Preferences and keyboard profiles

Use **Show effective settings** and **Show active key bindings** from F1. The CLI command `mnemode settings --json` gives values, origins, active keys and configuration diagnostics. Add `--library PATH` to inspect a library's private overrides. **Reload settings** rereads the files in place. Switching libraries loads the destination's settings. The color toggle affects the current workspace and the settings view reports it as a session value.

Settings apply in this order, from lowest to highest precedence.

| Origin | Location and values |
|---|---|
| Default | Default profile, color on, tabs hidden, 20 retained revisions per note and no external editor selected. |
| Environment | `NO_COLOR` with a nonempty value or `TERM=dumb` disables editor color. See [editor discovery](#edit-in-an-external-editor). |
| User | `$XDG_CONFIG_HOME/mnemode/settings.json` or `$HOME/.config/mnemode/settings.json`. Run `mnemode settings path` to prepare the private directory and print the filename. |
| Library | `settings.json` in the library's private state scope. Run `mnemode --library PATH settings path --local` to prepare and locate it. Include the `library_id` from the selected library's `library.json`. A `tabs` value here takes precedence over the [palette's stored tab preference](#terminal-workspace). |
| Invocation | `--profile default\|emacs\|vim`, `--color true\|false`, `--tabs true\|false` and `--revision-limit N`. Use a positive revision limit. |

Start from the [user sample](../examples/settings/user.json) or the [library sample](../examples/settings/library.json). Set the library sample's `library_id` to your library's ID. Both files use JSON with `"format": 1`. The parent Mnemode directory must be private. A settings file must be a regular file with one name and owner-only write permission. Invalid JSON, duplicate fields, invalid values or a mismatched scope produce diagnostics and leave settings inherited from other sources available.

Use **Reset user settings** or **Reset library settings** in the palette and press Enter to confirm. The CLI equivalents are `mnemode settings reset` and `mnemode --library PATH settings reset --local`. Reset moves the selected file to a uniquely named backup. Resetting library settings also backs up the stored tab preference. The inherited values take effect immediately in the TUI.

| Profile | Movement and selection | Save | Undo | Find in note | Buffers |
|---|---|---|---|---|---|
| Default | Arrows and Shift+arrows | Ctrl+S | Ctrl+Z or Ctrl+U | Ctrl+F | F2 |
| Emacs | Ctrl+B / F / P / N, Ctrl+A / E, Shift+arrows | Ctrl+X then Ctrl+S | Alt+U | Ctrl+S | Ctrl+X then B, Ctrl+X then Ctrl+B, or F2 |
| Vim | Normal mode with `h j k l`, `0`, `$`; `v` and movement select text | `:w` then Enter, or Ctrl+S | `u` in Normal mode | `/` in Normal mode | `:b` then Enter, or F2 |

Vim starts a note in Normal mode. Press `i` to insert at the cursor or `a` to advance and insert. Press Esc to return to Normal mode. Use `x` to delete, Ctrl+R to redo and `:q` or `:wq` followed by Enter to save pending changes and quit. Scratch and form fields retain their existing direct input. Standard list keys remain available. Emacs adds Ctrl+N and Ctrl+P in workspace lists, and Vim adds `j` and `k`. F1 opens the command palette, Ctrl+Q requests a safe quit and the conflict review keeps its [fixed keys](#recover-an-interrupted-edit). Emacs uses Alt+P for the quick switcher. The profiles cover the documented subset of each editor.

Put workspace actions in `navigation_keys` and note actions in `editor_keys`. The active bindings view lists action names such as `buffers`, `save`, `undo` and `find`. A string replaces the profile's bindings for that action. Use a function key (F2 through F12), a distinct Ctrl+letter, or Alt with an ASCII letter, digit or symbol. A JSON `null` unbinds the action while its palette command stays available. Movement and editing keys used to type or navigate forms remain available in their own contexts. F1, Ctrl+Q and the fixed recovery keys remain accessible. Mnemode reports collisions between the effective navigation and editor bindings, collisions with an Emacs prefix, and invalid or reserved choices. Any keymap error restores that profile's built-in bindings until the overrides are corrected or reset.

## Edit in an external editor

Set `editor.program` and optional `editor.args` in the trusted **user** settings file. Discovery checks that setting, then `VISUAL`, then `EDITOR`. The first configured choice is used. If its executable cannot be found, correct that choice and reload. An environment value is a single executable name or an absolute path. Use the JSON argument array for additional arguments. Mnemode searches absolute entries in `PATH` for a bare name, excludes executable paths in the active library and passes arguments literally. A library's settings, imported files and note contents cannot set the editor.

Use **Edit in external editor** from an editable note, or run `mnemode --library PATH note edit ID` in a terminal. The editor runs in the foreground with the regular terminal modes. Its final argument is the absolute filename of a private UTF-8 Markdown body copy, including any spaces in the path. The copy's directory is the editor's working directory. For an editor that opens a separate window, configure it to wait until editing is complete.

On success Mnemode checks the saved base version before importing the body. A competing write remains on disk. The TUI offers its [draft comparison and Keep both](#recover-an-interrupted-edit) when the submitted body conflicts, and the CLI reports exit 4. A child failure, invalid edited file or unconfirmed save leaves the private copy available and reports its path. Inspect `external-edits/<session>/Note body.md` and the original complete `base.md` in the same private library scope as `drafts/`. Compare those files with the live note before recovering edits manually. A killed Mnemode process also leaves the private copy there. Successful saves retire the handoff files.


## Keyboard knowledge navigation

Open commands with F1, type the command name and press Enter. In lists, use Up and Down to select a row, Enter to open it and Esc to dismiss an overlay. In forms, Tab and Shift+Tab select fields, Ctrl+U clears the active field and Enter submits. Validation leaves the form available for correction. F4 and F5 move back and forward through visits, restoring the source cursor or selected result.

| Operation | Keyboard route |
|---|---|
| Browse folders and overviews | Run **Browse folders** or open the navigation sidebar and focus it with F6. Enter a folder. Its assigned overview appears first, followed by **Folder actions**, child folders and notes. |
| Create, move or remove folders | Run **Create folder** or use **Folder actions** for child creation, rename, move and removal. Review the affected paths and choose **Apply reviewed folder change**. A populated folder needs a destination for refiling before removal. |
| Set or clear an overview | Open **Folder actions** and choose **Choose overview** or **Clear overview**. The first action lists direct notes. **New note here** creates a note in the folder. |
| Edit metadata | Run **Edit metadata** or use the inspector's **Properties** section. Select the title, move, description, aliases, a tag or a declared property. Enter aliases as a JSON string array and typed properties as JSON values. A blank property or description clears it. **Define property** takes a name and a type from the [property type table](#edit-and-filter-note-metadata). |
| Find and bookmark a note | Press Ctrl+P or run **Quick switcher**. Type a title, alias, abbreviation, path or full ID. Choose by virtual path when labels match. Use **Toggle bookmark** in a note and **Open bookmarks** to browse the list. An empty switcher lists recent notes. |
| Insert or follow a stable link | Use **Insert link** at the cursor. Choose a note by path, then **Whole note** or a heading by line. **Follow link at cursor** opens the destination. **Edit link at cursor** offers target selection, removal or conversion to an unresolved topic as applicable. **Edit link label** controls fixed wording. |
| Review backlinks, related notes and References | Use the named commands or the corresponding inspector sections. Backlinks list each source and its reference kinds. Select an inline occurrence to jump to its passage. **Add related note** and **Remove related** offer reciprocal choices when applicable. **Add external reference** edits title, URL and comment. Select an existing reference to edit it or clear its URL to remove it. URLs remain inert. |
| Resolve a missing topic or repair a broken link | Use **Missing notes**, open a topic and choose **Resolve in…** on the occurrence to edit. Choose an existing target by path and select the whole note or a heading. **Create target note** makes a regular note, then the chooser can bind the occurrence. In **Broken links**, select a passage, Related notes entry or typed field. [Repair one occurrence](#repair-a-reference-after-purge) or convert an inline link to a topic. |
| Filter by tags | Use **Browse tags** to start with a tag. **Folder actions → Filter tags in this branch** scopes the choices to a subtree. From results, **Search options → Add tag filter** lists remaining tags and counts among matching notes. **Browse tags** also offers reviewed rename and merge operations. |
| Search and save a query | Run **Search library**. Tab opens completions for query fields, folder paths, tags and supported predicate values. Select a completion with Enter, then press Enter again to run the query. Results show paths and snippets. **Search options** can rerun, edit, add a tag or save the query by name. Open **Saved searches** to run it again, or use **Search options** on the selected saved search to edit, rename or delete it. |
| Trash, restore or purge a note | In the active note, run **Move note to Trash** and review the referring sources. **Open Trash** lists notes by former home and title. Open a row to restore with an optional destination and title, or review permanent removal and type the full ID. The purge form accepts an optional backup path. |

### W2 walkthrough · Reference integrity

Use a disposable copy of [the format-v1 library](../examples/format-v1/README.md). In the quick switcher, open `a7f3k9m2`. Use **Edit metadata → Title** to rename Monad to `Монада`. Use **Replace in note** to change the heading text `Monad laws` to `Законы монады`, then save. From Study log (`t2j7v4p6`), find each dynamic, fixed and section label and run **Follow link at cursor**. Use F4 to return to the same source location and F5 to revisit the destination. Read the updated labels, unchanged target IDs and section anchor with `link outgoing t2j7v4p6`.

Move the target to Trash, confirm the preview and review `link trashed`. Restore it from **Open Trash**, then read the same links with `link outgoing t2j7v4p6`. In the disposable copy, move it to Trash again and permanently remove it. Check **Broken links** and `link broken` for the purged ID. Check **Missing notes** and `link missing` for `Category theory`. Select that topic, choose its Study log occurrence and bind it to an existing note such as Inbox. Read the resolved occurrence and the remaining broken links from the CLI.

### W3 walkthrough · Alias paths and passages

Create `/Теория` and `/Практика` in a disposable library. Create a note titled `Monad` in each folder, add the alias `Монада` to both and put `точный проход` in each body. Give only the theory note the tag `типы`. Enter `Монада` in the quick switcher and choose the theory note by path. Try `mnd` and then paste either exact ID to check ranking. Run `"точный проход" folder:"/Теория"` in **Search library** and select a passage. Use F4 and F5 to verify the result row and source location. Use **Search options → Add tag filter**, choose `типы`, and save the result as `Теория и типы`. Run it from **Saved searches**. Compare `metadata show ID` and `search run 'Теория и типы' --json` with the TUI results. Make a change that affects the match and rerun the saved search to see current results.

The [knowledge smoke test](../tests/knowledge_smoke.py) runs these workflows and checks CLI parity. If a passage's source changes after a results or reference view opens, rerun the query or reopen the reference list before jumping again.

Use the CLI for bulk fallback refresh previews, unlinked mention discovery and binding, explicit saved-query rewrites during folder moves, or purging all trashed notes. The TUI resolves one reviewed occurrence at a time. Reference entries open for editing inside Mnemode. Use [section actions](#navigate-and-restructure-sections) to reorganize headings within a note. Use [merge and demotion](#merge-notes-and-demote-folders) to combine colliding notes or turn an overview back into a regular note. [Task 38](../tasks/38.md) covers smart-folder placement. See the [Task 20 handoff](../sessions/20.md) for remaining limits.

## Recover an interrupted edit

1. Reopen the same directory with `mnemode --library PATH` under the same user and state directory. Mnemode checks interrupted library writes first. Open the affected note from Home, the sidebar or search. The terminal then offers one abandoned draft for that note at a time. Running sessions keep separate drafts. CLI `show` reads the recovered library and never applies private drafts.
2. **Recovered draft** means the original base still matches. **Conflict** means disk changed. Both views start read-only. Press Tab to switch between the draft and the disk snapshot. Use the arrow keys or Page Up and Page Down to inspect both bodies. The editor never appends a recovered capture again.
3. Choose an action from the table. Reopen to review any other abandoned drafts.

| In comparison | Effect |
|---|---|
| `r` | Resume a matching draft. Ctrl+S saves it, further edits enable idle saving and Ctrl+Q flushes it. Every save checks the base again. |
| Ctrl+N | Keep both. Create a separate note with the draft body in the original folder. Find the new ID in the status line or CLI `list`, then use `show ID`. The original note stays intact. |
| Ctrl+Q | Keep the verified private draft and quit. Reopening offers it again. |
| Ctrl+D | Request discard. Press `d` to discard the private draft and quit or Esc to cancel. |

Private files live under `$XDG_STATE_HOME/mnemode`, defaulting to `$HOME/.local/state/mnemode`. Use a user-only directory outside the library. Each file in `registry/` maps the SHA-256 of the library ID followed by the absolute root path bytes to a random local key. Copies at different paths have separate keys. Inspect `<key>/drafts/<session>/<id>/` for `base.md`, `proposed.md` and `draft.json`. Both Markdown files include the header. Check their SHA-256 values against `base` and `proposed` in the JSON. Preserve damaged or unrecognized drafts and any temporary directories for manual comparison. Keep private copies out of the library and out of shared locations.

## Recover an interrupted library write

Run `mnemode --library PATH list` to resume recovery. Normal opens and subsequent operations check for pending work, including in an already running editor. Leave `.mnemode/lock` in place. Recovery takes the exclusive library lock and checks the complete plan, required objects, revision directory and every live and displaced file before changing any pair. A second interruption follows the same rule. Reopen twice and check `show` and `history list` before retrying an interrupted capture. Each fresh invocation appends again.

| Evidence on disk | What survives reopening |
|---|---|
| Only `.mnemode/<operation>.building/` and sibling `.part` files | The original notes, companion and history remain active. Unclaimed staging stays available for inspection and appears in `doctor`. |
| `.mnemode/transactions/<operation>/prepared.json` without `committed` | The complete previous set, including absence for a new note. The proposed revision is withdrawn. A `marker.tmp` file alone has no authority. |
| A matching `committed` marker | The complete new set and its one revision group. The marker contains the SHA-256 of `prepared.json` followed by a line feed. |
| Retired or expired directories under `.mnemode/` | The selected state has already been published. An interrupted cleanup can leave `<operation>.retired` or `<operation>.expired`. Neither authorizes replay. `doctor` lists retired staging. |
| An unknown version, unrelated digest, missing object or ambiguous slot | Recovery stops. Batch commands report the conflict on stderr and return 4. Preserve all versions. |

- A prepared journal contains synchronized `objects/<sha256>` images and ordered changes. Note paths, including any checked Trash referrers, come first, followed by `library.json` when changed. Each zero-based ordinal selects its sibling `.mn-<operation>-<ordinal>.part`, `.new` or `.old` slot. A replacement keeps the actual displaced file or rolled-back proposal in `.old`. Earlier saves may use a note ID in the slot name. These hidden files can receive late writes through an external handle and are outside history expiry.
- The remaining entries describe a complete revision staged in the journal's `revision/` directory and published together at `history/<operation>/`. Its `revision.json` lists only authored changes. Its `objects/` stores both sides by SHA-256. During an autosave burst the journal preserves the immediate rollback base and the revision preserves the start of the burst. Older single-note journals without a revision remain recoverable.
- For space or permission failures restore access or free space and reopen. For a conflict stop writers, preserve the entire directory including hidden files and private drafts, and investigate on a separate copy. Compare each live file, slot and object against the plan with `sha256sum`. Check the revision at both possible locations. Exactly one should exist for a pending operation with history.
- Keep any third version separately. If all expected pairs can be independently verified, restore them on the copy, reopen twice and compare every member and history entry. For an older unclaimed `.new`, preserve it outside the copy's notes tree before reopening. Never guess a marker, discard a suspect slot or edit a damaged plan to force recovery. If uncertain, keep the evidence and recover the text manually into a fresh library. Uncoordinated external programs can observe intermediate files.

## Shared library operations

The shared Rust API lives in `src/lib.rs`. `Library::create` takes a fresh path under an existing directory and initializes an empty Inbox. `Library::open` opens existing libraries. Use `inbox` or `read_note` to obtain a snapshot and pass it to `edit_note` with the title or body fields to change. `create_note` defaults to Inbox when given no folder ID.

Pass a slice of snapshot and `NoteEdit` pairs to `Library::edit_notes`. The returned `ChangeSet` contains snapshots in input order and one operation ID, or no ID for a no-op. Use `revisions`, `preview_revision`, `undo_revision`, `restore_revision` and `restore_before` for the same operations as the CLI. Configure a handle with `with_revision_limit`. The editor calls `autosave` only for idle saves.

`revision_pins` reports managed digests on either side of retained revisions after pending recovery. It never follows external paths or deletes files. Treat any error as an incomplete inventory. Use `detach_attachment`, `attachment_trash` and `restore_attachment` for file recovery. Pair `preview_attachment` with `apply_attachment` after confirmation to expire a revision or purge a file. The store recovers pending work first and rechecks active notes, Trash and history under the write lock.

Run these checks using disposable libraries. The kill barriers exist only in the unit-test build. The store requires Linux no-replace rename, atomic exchange, file locking and directory sync. Keep history, managed files, Trash and the journal on the same filesystem.

```sh
cargo test --frozen --lib store::crash_tests
cargo test --frozen --test library
cargo test --frozen --test cli
cargo clippy --frozen --all-targets -- -D warnings
```

## Read Markdown structure and edit by source range

Use `Note::markdown()` with `Note::source()` to read the shared projection of a saved snapshot, or `Markdown::parse(body)` with the original body for an unsaved buffer. The snapshot caches its projection on first access. It skips format-v1 front matter and reports all ranges in the entire file. A standalone parse starts at byte zero of its input. `Note::body_range()` locates the saved body within the complete source.

- A span is a zero-based, half-open UTF-8 byte range. Slice the same source used to obtain it. Heading markers, anchors, task state and link labels have their own ranges. Code and HTML remain literal. Parsed text and decoded labels may differ from the raw slice.
- `SourceMap` converts UTF-8 byte offsets to zero-based physical lines and Unicode scalar columns. Tabs and combining marks each occupy one scalar column. An initial BOM occupies one scalar column in the full-file coordinates. LF, CRLF and lone CR each end one line. The final line may be empty. Offsets inside a multibyte character or between CR and LF are invalid. Editor grapheme and terminal-cell coordinates require their own mapping.
- Section spans start at the physical heading line and end just before the next document-level heading of equal or shallower depth, or at EOF. Duplicate heading titles keep separate source positions. Headings inside containers appear in the parse with their markers and text. Their enclosing Markdown supplies context, so their section ranges are absent.
- For an unsaved body, `Markdown::edit_section` plans a sibling swap or a depth change against the same source passed to `Markdown::parse`. The plan reparses its result and provides `SectionEdit::relocate` for cursor and heading positions. Use the checked body save for a prepared edit that must preserve its exact bytes.
- Nodes provide the CommonMark structure. Native links and highlights supply additional inline ranges. Use the native link projection for plain labels and retain the original slice for malformed tokens. Discovery stays within a single line of Markdown text. Inline code, HTML tags and ordinary Markdown links or images bound that text. A table pipe divides cells unless escaped. An escaped pipe can appear in the label of a colon link inside a table.
- Diagnostics identify literal HTML, unsupported callout markers and directive lines, malformed native links, invalid or duplicate anchors and duplicate footnote definitions. HTML block contents and inline tags retain their source ranges. Ordinary Markdown between inline tags follows CommonMark. Math stays ordinary text. Other unknown dialect extensions also retain their source bytes.
- `SourceMap::apply` checks boundaries, expected text and overlap before applying replacements. Empty and identical edits return the original source. After preparing a body edit, submit it with the original `Note` to `Library::edit_note` so the library still checks the entire saved snapshot for conflicts.

Run the structure and source-map fixture with `cargo test --frozen --test markdown`. The library test `markdown_uses_saved_snapshot_offsets_and_keeps_unsupported_source` checks the same API on a disposable format-v1 note with BOM and CRLF.

## Inspect and rebuild the index

Run these commands with `mnemode --library PATH`.

| Command | Result |
|---|---|
| `index status` | Inspect cache freshness and source coverage. Reports `missing`, `current`, `stale` or `unavailable`. |
| `doctor` | Inspect the live sources, pending recovery and index status. Report malformed files, duplicate IDs, unresolved or conflicted native note references, and missing or damaged managed bytes. External attachment paths are inert. |
| `index list` | Reconcile the cache and list discoverable ordinary notes in ID order. Each row gives the ID, folder ID, quoted relative path and quoted title. Add `--phrase TEXT` for a literal token phrase across the title, metadata text and body. |
| `index rebuild` | Build and verify a fresh database. Follow the file counts on stderr. Press Ctrl+C to cancel before publication and retain the previous cache. |

Status, doctor and rebuild give tab-separated counts and status on stdout. They give path-specific diagnostics on stderr. A current cache can have incomplete coverage when a source is unreadable or has a conflicting ID. Use `doctor` to locate the paths and compare the originals before making a repair. `index list` shows the usable notes and warns when coverage is incomplete. Direct capture and checked saves still use the authoritative files and store validation.

Add `--json` for structured output on any of these commands. In the terminal, **Check library health** shows counts, coverage and current issues without changing library files.

The local registry under `$XDG_STATE_HOME/mnemode/registry` shares the library key with draft storage. The cache uses `$XDG_CACHE_HOME/mnemode/indexes/<key>/current/index.sqlite`, with `$HOME/.cache` as the cache default. Copies with the same library ID at different roots receive distinct keys. When all clients for that library are closed, the `current` directory and any SQLite sidecars in it can be set aside to test reconstruction. Keep the registry and private durable state. An interrupted rebuild may leave an inactive `.index-*` directory in the cache scope.

Indexed reads reconcile external additions, edits, renames and removals. The terminal checks an initialized cache when entering the editor. Regular indexing opens finish pending library writes under the store's recovery rules before scanning. Reconciliation scans source digests and updates changed projections in one transaction. Rebuild verifies the inventory and digests before publishing the replacement. Read-only diagnostics check freshness without initializing the cache or replaying recovery. While checking pending recovery, source counts are provisional.

The shared `mnemode::index` API exposes `refresh`, `search`, `filter`, `find`, `complete_tags`, `status`, `doctor` and `rebuild`. Candidate note snapshots carry their relative source path and SHA-256 digest. Section, native link and explicit task ranges address those bytes. Snapshots expose separate ordinary, template and Trash roles. The index includes decoded aliases, tags, description, related IDs, managed digests, raw property YAML and typed values. The first indexed search or refresh upgrades schemas 1 through 7 to schema 8 through a staged rebuild. Library files retain format v1. Use the original snapshots and checked store operations for writes.

Schema 8 stores a compact list of file digests and switcher fields alongside a clean index. Warm searches and picker openings check the companion, filenames and full file contents, including Templates and Trash. A changed file triggers reconciliation on search. For queries with required words in every OR branch and filters local to each note, the search reads detailed projections only for candidate notes. Queries that resolve other notes still use the full inventory. The [quality audit](QUALITY.md#r03--search-and-switch-latency) gives timings and limits.

## Search text and filter notes

Pass one shell-quoted query to `find`. Use double quotes within it for phrases and field values that contain spaces. Use `--` before a query beginning with a hyphen.

```sh
mnemode --library PATH find '"replication lag" -windows folder:Linux #troubleshooting'
mnemode --library PATH find --json 'folder:Music/Jazz released:1960..1969 rating:>=9'
mnemode --library PATH find --time-zone Europe/Kaliningrad 'modified:30d OR created:2026-12-16'
mnemode --library PATH find -- '-windows folder:"Linux/Сеть"'
```

Adjacent terms and explicit `AND` require both sides. A leading `-` or uppercase `NOT` excludes one term before evaluating AND, then uppercase `OR`. For example, `postgresql backup OR "replication lag" -windows` matches either the pair of words or the phrase without Windows. Double quotes make an operator word literal. Within quotes, use `\"` for a literal double quote.

Search uses complete Unicode words with NFC normalization and full case folding. Accents remain significant. A phrase matches consecutive words in order within one Markdown block or one metadata value. Punctuation separates words except for underscores. A passage can span inline formatting or a soft line break. Title, aliases, tags, authored descriptions and indexed Markdown contribute words. Native links contribute their authored labels or unresolved topic text. Ordinary results exclude templates, Trash, revisions and Scratch.

| Filter | Example and behavior |
|---|---|
| Folder branch | `folder:Linux`, `folder:/Linux/Сеть` or `folder:"Music/Jazz Club"` matches that path and its descendants. Use `/` for the whole library. Escape a literal slash as `\/` and a literal backslash as `\\` in a component. |
| Names and tags | `title:"Study log"`, `alias:Monads`, `tag:reading` and `#reading` compare the full normalized value. Ambiguous names can match multiple notes and results show their folders. `id:t2j` selects by full ID or unique prefix. |
| Dates | `created:2026-12-16`, `modified:2026-12-01..2026-12-16` and `modified:2026` use inclusive local calendar dates or years. `modified:30d`, `modified:2w` and `modified:12h` end at the query time. Days and weeks use local calendar arithmetic and hours use elapsed time. The default zone is UTC. `--time-zone` accepts an IANA name from the installed Linux zoneinfo database. |
| Properties | `rating:>=9` compares a number. Use `=`, `!=`, `<`, `<=`, `>`, `>=` or an inclusive range such as `released:1960..1969`. Date properties accept inclusive days or years. Datetime properties also accept rolling windows. Use literal text, `true` or `false`, a URL or a full ID for other scalar types. A list matches if any item matches. |
| Property names | Reserved filters take precedence. Use `prop.title:Draft` to select the declared property called `title`, or `prop."день выпуска":2028-02-29` for a name with spaces. Property names preserve exact spelling and case. |
| Relationships | `links-to:a7f3k9m2` finds inline referrers, `linked-from:t2j7v4p6` finds inline destinations and `related:a7f3k9m2` finds sources with that curated entry. `references:ID` also searches typed note properties. Use a full ID, a unique prefix or an unambiguous exact title or alias. A full ID can find references to a missing target. |
| Tasks | `has:tasks` finds notes with any explicit task. `has:open-tasks` and `has:completed-tasks` select notes with a matching task state. `task:open`, `task:completed` and `task:all` express the same choices. Use Tab in the terminal search form to complete these filters. |
| Attachments | `has:attachments`, `has:managed-attachments` and `has:external-attachments` select notes by authored attachment kind. `attachment:pdf` and `attachment:"данные опыта"` match a case-folded substring in a basename, title or description. A missing file still matches its metadata. |
| Note state | `has:links`, `has:related`, `has:broken-links`, `is:bookmarked`, `is:overview` and `is:inbox` select those features. `status:` accepts the same values as `is:`, including `active`. |

Malformed operators return exit 2 with a suggested fix. The stderr span `query characters A..B` counts Unicode scalars in the submitted query starting at zero and excludes the endpoint. Use AND, OR or NOT in place of symbolic Boolean operators, and put numeric comparisons after the field colon. Parenthesized groups and wildcard searches are outside this grammar.

Plain output gives note IDs, virtual folders, source paths and titles, with one-based line and column numbers for snippets. `--json` returns an array in note ID order. Each hit includes the relative path, source SHA-256 digest and up to three passages. Each `span` addresses the original file with zero-based UTF-8 bytes and an exclusive end. `line` and Unicode scalar `column` also start at zero. Matches in decoded Markdown can cover the construct that produced the text. Metadata-only text is shown in `metadata_matches`, and `preview` is available for field-only matches. An empty successful search prints zero plain rows or `[]` with `--json`. Incomplete index coverage is reported on stderr.

Other clients can use `mnemode::index::find` with `FindOptions` to run the same query. Supply an evaluation time to reproduce relative-date results in tests. With no supplied time, each evaluation uses the current clock once.

## Find and edit tasks

Open **Tasks** from Home or choose **Open Tasks** from F1. The view starts with open tasks for the current library. Press **c** to include completed items. Press **f** to filter by a virtual folder and its descendants, a note ID or unique prefix, a note tag and a task state. Choose `completed` to see only completed items. Leave the folder, note and tag fields empty to search across the library.

A list item such as `- [ ] TODO Read` is open, and `- [x] TODO Read` or `- [X] TODO Read` is complete. A heading beginning with `TODO` or `DONE` marks its section. Other checkboxes stay with their note. The list excludes examples in code, templates, Trash and private Scratch.

Each row shows the state, the source file's line number, the task label, progress and the note. Styled edit and Read only also show progress beside task headings as you edit. **Steps** shows the completed fraction and percentage for the nearest task's local checklist. **Subtasks** shows completed and total immediate explicit children. Work still open below a completed child counts when deciding whether the parent is ready.

Press **Enter** on a task row to visit its marker or **Space** to change its state. In an editable note, place the cursor on a task heading or checkbox and choose **Toggle task or checklist item** from F1. When the last unfinished item is checked off, the terminal offers to complete the parent. Press **Enter** to accept or **Esc** to leave the parent open. Early completion opens a warning. Choose **Complete anyway** to change the parent while keeping child states, or press **Esc** to cancel. Reopening applies directly. Progress is calculated from Markdown and comes back when you reopen the file.

Each guided state change saves one exact marker edit as a revision. Direct Markdown edits update the heading counts immediately. Press **r** to refresh the Tasks view if the note changed since listing. Returning to a saved search reruns it, so a note drops out of an open-task query as soon as its last open task is completed.

```sh
mnemode --library ./notes tasks list
mnemode --library ./notes tasks list --folder /Linux --tag troubleshooting --state all --json
mnemode --library ./notes search save 'Unfinished Linux work' 'folder:Linux has:open-tasks'
```

In plain output, the first three tab-separated fields are the note ID, state marker byte and source digest. They precede the state, one-based file line, relative path, note title, label and progress. JSON includes the half-open `marker` and `span` ranges in full-file UTF-8 bytes, a zero-based `line` and the derived `progress` counts. Repeat `--tag` to require multiple tags.

Supply the note ID, marker start and digest from the same reviewed row. These commands run noninteractively. Omit `--allow-early` to refuse early completion and see a warning on stderr. Pass it to explicitly complete a parent and keep the children as they are. When a child edit makes the parent ready, the CLI reports the offer on stderr and leaves the parent open until a separate reviewed command completes it. Fresh source coordinates are required after an edit or a conflict.

```sh
mnemode --library ./notes tasks complete NOTE BYTE --expect DIGEST
mnemode --library ./notes tasks complete NOTE BYTE --expect DIGEST --allow-early
mnemode --library ./notes tasks reopen NOTE BYTE --expect DIGEST
CARGO_TARGET_DIR=target/09 cargo test --frozen --test cli w6_
python3 tests/tasks_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

The [Task 27 handoff](../sessions/27.md) records aggregation and stale-position checks. The [Task 28 handoff](../sessions/28.md) records assisted completion and W6.

## Find and open known notes

Press Ctrl+P to open the terminal switcher. Typing filters the list as it stood when you opened it. Enter checks the selected ID, title and virtual folder again before opening the current contents. Close and reopen the switcher to see notes added, renamed or moved in another process.

Both Ctrl+P and `switch list` can read directly from the library when the index is missing, stale or damaged. For repeated lookups in a large library, run `index rebuild` once or use `find` to refresh it. The switcher keeps the same ranking and private history after cache removal.

Use `switch list QUERY` to match partial names and abbreviations against titles, aliases, virtual folder paths and note IDs. A match can use consecutive text or characters in order. Exact titles and full IDs rank ahead of other matches. Other matches are ranked by text similarity, recent opens, open count, bookmarks and the most recent selection for the same normalized switcher query. Ties use recency and then ID. Each row gives the ID, folder path and title. Duplicate titles or shared aliases can appear in separate rows.

```sh
mnemode --library ./notes switch list mndtr
mnemode --library ./notes switch open a7f3k9m2 --query mndtr
mnemode --library ./notes switch list
mnemode --library ./notes bookmark add a7f3k9m2
mnemode --library ./notes bookmark list
mnemode --library ./notes bookmark remove a7f3k9m2
```

`switch open` writes the selected note's Markdown body and records an open. Pass `--query` to remember the selection for those search terms. An empty switcher query shows ordinary notes most recently opened through the switcher. Bookmarks keep their authored order in `library.json`. A target that becomes unavailable is shown by ID and can still be removed by its full ID. The shared `Library` operations are `quick_switch`, `open_switch_note`, `bookmarks` and `set_bookmark`.

## Save and run named searches

```sh
mnemode --library ./notes search save 'Haskell reading' 'folder:Programming/Haskell #theory'
mnemode --library ./notes search list
mnemode --library ./notes search run 'Haskell reading' --json
mnemode --library ./notes search edit 'Haskell reading' 'folder:Programming/Haskell level:>=2'
mnemode --library ./notes search rename 'Haskell reading' 'Haskell theory'
mnemode --library ./notes search history
mnemode --library ./notes search delete 'Haskell theory'
```

Save prints a permanent search ID. Edit, rename, delete and run accept that full ID or a name matched with Unicode normalization and case folding. Save and edit check query syntax and preserve the submitted text. Run resolves filters against the current library and supports the same output and time zone options as `find`. Named searches and bookmarks are portable format-v1 companion data and can be restored using revision history. Rebuilding the index reads the records from the companion.

Successful `find` and `search run` executions record their query in private state. `search history` prints up to 100 distinct query strings, newest first. Switcher ranking uses up to 200 recent notes and 100 query selections. That history is private to the canonical library root and library ID, including when a library is copied to another root. It lives in `discovery.json` in the library's user state directory and survives cache loss.

Clients can call `Library::saved_searches`, `save_search`, `edit_search`, `rename_search`, `delete_search`, `run_search` and `search_history`. `Library::search` runs an ad hoc query and records it for the client. The [terminal workspace](#keyboard-knowledge-navigation) uses the same operations. Smart-folder placement is [Task 38](../tasks/38.md).

## Edit and filter note metadata

Run the commands below with `mnemode --library PATH`. Use full note IDs or unique ID prefixes for inspection and edits.

| Command | Result |
|---|---|
| `metadata show ID [--preview-length N]` | Print one JSON object with the note's metadata and typed values. Use the authored description if present. Otherwise derive up to 200 Unicode characters of prose from the current body, with an optional length override. |
| `metadata aliases ID [ALIAS ...]` | Replace the aliases. Omit the list to clear it. |
| `metadata description ID [TEXT]` | Set an authored description or omit the text to clear it. |
| `metadata resolve NAME` | Find an ordinary note by an exact normalized title or alias. Ambiguous names return 4 and list candidate IDs and virtual folder paths. Select an ID for the next command. |
| `property list` | Print exact field names and types for the selected library. |
| `property define FIELD TYPE` | Define a field. Defining it again with a different type checks all its existing values, including those in templates and Trash. |
| `property set ID FIELD JSON` | Set one declared property from a JSON literal. A wrong type reports the path, field and position. |
| `property unset ID FIELD` | Remove a declared property value. |
| `tag add ID TAG` | Add a tag if its normalized key is absent from the note. |
| `tag complete [PREFIX] [--folder FOLDER] [--tag TAG ...]` | Print matching display tags with their note counts in the selected results. |
| `tag rename OLD NEW` or `tag merge OLD EXISTING` | Preview the destination and affected notes, including active templates. Repeat with `--expect TOKEN` from the first line to apply the entire group. Merge retains one destination tag on notes that carry both. |
| `index list [--folder FOLDER] [--tag TAG ...] [--phrase TEXT] [--facets]` | List ordinary notes matching every selected tag in the folder branch and optional phrase. Append `tag` rows with shared tag counts when requested. |

Use the following type names and JSON argument forms. Keep the shell quotes around JSON string literals and arrays.

| Type | Example argument |
|---|---|
| `text` | `'"Первая заметка"'` |
| `number` | `-2.5` |
| `boolean` | `true` |
| `date` | `'"2028-02-29"'` |
| `datetime` | `'"2026-12-16T19:00:00+02:00"'` |
| `url` | `'"https://example.org/путь"'` |
| `note` | `'"a7f3k9m2"'` |
| `list<T>` | `'["типы", "законы"]'` for `list<text>`, or `'[]'` for any scalar list type |

Field names are exact. Alias and tag matching trims whitespace, normalizes Unicode and folds case. Folder filters resolve full IDs, unique prefixes or absolute virtual paths. `/` includes all ordinary folders. Each facet counts matching notes once per tag, so adding a filter can narrow both the note set and the facet choices. Body hashtags, code and restorable Trash stay outside tag edits. Use `history undo` to reverse a tag group while its saved sources are still current. Use the [metadata form](#keyboard-knowledge-navigation) for note edits inside the terminal workspace.

Undeclared property values remain in the Markdown source. `doctor` and `metadata show` report them without typed interpretation. Generated previews stay in memory or the disposable database. URL values are validated as absolute internationalized identifiers and remain inert. The shared `Library` API exposes metadata inspection, checked metadata edits, alias candidates and tag plans. `NoteData::property_references` and `Snapshot::property_backlinks` expose indexed references from declared note fields, including list items. An ordinary source contributes one backlink per field for a given target even if a list repeats the ID.

## Follow and edit stable links

Run these commands with `mnemode --library PATH`. Results are JSON. Reads accept full IDs and unique ID prefixes. Choose a full destination ID for a write. Each occurrence gives its source ID, virtual and physical paths and source digest. Inline rows include a byte span, line, Unicode scalar column and excerpt. Metadata rows identify the field and list position where applicable. Coordinates address the entire note file, start at zero and use an exclusive end byte.

| Command | Result |
|---|---|
| `link outgoing SOURCE` | Read each native link in source order. The result gives its display label, status and available destination. A section destination includes its heading range. |
| `link backlinks ID` | Group inline occurrences, related entries and typed property fields by distinct ordinary source. A full ID also finds incoming references to a deleted target. |
| `link missing` | Group title-only topics by normalized spelling and rank by occurrence count. Each group gives its source count and candidates with IDs and virtual paths. |
| `link broken` | List each inline, Related notes and typed note-property occurrence with an absent ID or missing anchor. Ambiguous identities or anchors appear as conflicted. |
| `link trashed` | List all three kinds of references to notes in Trash. Restoration with the same ID makes those links usable again. |
| `link mentions [SOURCE]` | Suggest literal prose matching a title or alias. The result gives the range and each matching destination. Code, links and metadata are excluded from this scan. |
| `link source SOURCE` | Read the digest, body range and start byte of each heading in an active note. |
| `link insert SOURCE BYTE ID --expect DIGEST` | Insert a stable link at a body position. |
| `link bind SOURCE START END ID --expect DIGEST` | Bind the selected topic or prose mention. A prose mention keeps its original wording as a fixed label. |
| `link retarget SOURCE START END ID --expect DIGEST` | Change the target of an existing stable link and preserve any fixed label. |
| `link remove SOURCE START END --expect DIGEST` | Remove the selected native link. |
| `link to-topic SOURCE START END TEXT --expect DIGEST` | Convert the selected link to an explicitly unresolved topic. |
| `link repair SOURCE OLD --related INDEX --remove --expect DIGEST` | Remove one broken Related notes entry. Substitute `--to NEW_ID` for `--remove` to retarget it. |
| `link repair SOURCE OLD --property FIELD [--index INDEX] --to NEW_ID --expect DIGEST` | Retarget a broken note property. Supply the index for a list. Substitute `--remove` for `--to NEW_ID` to remove that occurrence. |
| `link refresh [--expect TOKEN]` | Preview stale automatic labels in live notes and templates. Repeat with the returned token to write the group. |

Use the span and digest shown for the selected occurrence. For a section destination, add `--heading BYTE --heading-expect TARGET_DIGEST` to insert, bind or retarget. Get both values from `link source ID`. The placement identifies one heading even if its title repeats. The first incoming section link adds its anchor in the same revision. A stale selection or preview requires fresh coordinates and a digest.

Following a topic displays the candidate paths. To start a new topic, use `note new` with the desired title and folder, then bind the selected occurrence to its returned ID. Each bind applies to the occurrence reviewed, so use fresh query output after editing another occurrence in the same note. Topic and mention queries are read-only over authored data. The views omit mention dates because source timestamps describe whole notes.

Automatic labels display the live note or heading title. A title or heading rename changes only the target note. A subsequent body save or capture refreshes representable colon fallbacks in the saved note. Bulk refresh previews the exact replacements and can be undone through its revision. Fixed labels and unresolved or unavailable targets retain their authored text. If a replacement would change Markdown interpretation, an existing fallback is retained. A new automatic link can use the bare ID form in that context.

Use `Snapshot::references` on an unfiltered `index::refresh` snapshot for reads. Use `Library::edit_link`, `Library::repair_reference`, `preview_fallback_refresh` and `apply_fallback_refresh` for checked writes. The mention view searches contiguous source prose. A phrase split by Markdown markup or a line break is outside that view.

### Repair a reference after purge

Run `mnemode --library PATH link broken`. Each row identifies one occurrence in an ordinary source note. Copy `source.id` as SOURCE, `source.digest` as DIGEST and `target.Note.id` as OLD. Use the full recorded ID even if another note now has the same title. For a replacement, inspect `note list --json` and choose the full ID of an active note outside Templates. A title match never rebinds a reference.

| Selected row | Action after `mnemode --library PATH` |
|---|---|
| `field.kind` is `related` | `link repair SOURCE OLD --related INDEX --remove --expect DIGEST` |
| `field.kind` is `property` and `field.index` is null | `link repair SOURCE OLD --property 'автор' --to NEW_ID --expect DIGEST` |
| A list property with a numeric `field.index` | `link repair SOURCE OLD --property 'книги' --index INDEX --remove --expect DIGEST` |
| Inline passage with `span` | Use `link retarget`, `link remove` or `link to-topic` above with the exact start and end. |

For a property, substitute the exact `field.name`. Positions use the zero-based `field.index` in the original sequence, including entries that still resolve. Each metadata command accepts either `--remove` or `--to NEW_ID`. Removing a scalar unsets it. Removing the last list item leaves an empty list. A repair changes only the chosen direction. Use normal Related notes actions to add a reverse entry separately.

**Keyboard** — Press F1, choose **Broken links** and press Enter on the source and field or passage. Check the recorded ID. For metadata, choose **Remove reference** and type `yes`, or **Choose replacement target**, select the note by path and ID, then confirm **Retarget to [ID]**. Press Esc to cancel before applying. Inline links also offer **Convert to unresolved topic**. Only this explicit conversion adds an item to **Missing notes**.

Run `link broken` again after each edit. A metadata repair stops if the digest or field type changed, or if the old ID is active or in Trash. Use `doctor` to investigate conflicted identities. Check remaining sources with `link backlinks OLD`. A repeated ID may have several broken rows and one diagnostic per source and target. Use `history undo OP` with the returned `operation` or find it in `history list`. Repairs after purge use the [exact inverse checks](#inspect-and-restore-revisions).

## Edit related notes and external references

Use `mnemode --library PATH` before these commands. Notes accept full IDs and unique ID prefixes.

| Command | Result |
|---|---|
| `related list NOTE` | Print the ordered array of curated note IDs as JSON. |
| `related add NOTE TARGET` | Add the target to the source list and offer to add the reverse entry if it is absent. |
| `related remove NOTE TARGET` | Remove the entry and offer to remove the reverse when both entries exist. Removing a one-way entry skips the question. |
| `reference list NOTE` | Print the ordered array of external citations as JSON. |
| `reference set NOTE JSON` | Replace the entire References list, in the supplied order. Use `[]` to clear it. |

Pass `--reciprocal` for Yes or `--one-way` for No. Without a flag or remembered answer, commands that need a choice ask on a terminal and return exit 2 in batch mode. Use `--remember` with an explicit choice, or answer the terminal follow-up, to save an answer for this library and action. An explicit flag overrides the remembered choice for the current run. If a preference write fails after the edit, the diagnostic identifies the committed revision.

Related edits check both selected notes before writing. A target that disappears after selection or whose contents change produces exit 4. A target missing at selection produces exit 3. For an absent ID use [the reviewed repair command](#repair-a-reference-after-purge). A changed list prints its revision ID, and a reciprocal edit that changes two lists puts both in one undo group. Repeating an edit with the same choice has no effect after the requested entries reach their intended state. `link backlinks TARGET` shows any remaining inline links, curated entries and typed note-property references, grouped by source.

For example, set one entry with a URL, title and optional comment:

```sh
mnemode --library PATH reference set NOTE '[{"url":"https://example.test/guide","title":"Справочник","comment":"Перечитать раздел о типах"}]'
```

URLs are stored as text. Reference edits validate absolute URLs and reject exact duplicate entries. Each set replaces the selected list, including any comments and formatting within that YAML field. Use `history` to inspect or undo the replacement.

## Attach and open files

```sh
mnemode --library PATH attachment import NOTE ./data.bin --title 'Measurements' --description 'March run'
mnemode --library PATH attachment link NOTE '/media/research/Data sheet.pdf'
mnemode --library PATH attachment paste-image NOTE --title 'Screenshot'
mnemode --library PATH attachment list NOTE --json
mnemode --library PATH attachment open NOTE 1
mnemode --library PATH find 'has:managed-attachments attachment:measurements'
```

Use a note ID or unique prefix. Each import accepts any regular file with a UTF-8 basename. Mnemode copies the bytes and stores one live object for identical content in the library. Different names, titles and descriptions can identify attachments that share those bytes. Retrying the same entry leaves it in place. The original can be edited, moved or deleted independently. `link` records an absolute path, resolving a relative input against the working directory. Listing and opening check the current external target. A missing target remains listed. A link can be recorded while its drive is unavailable.

In an open note, choose **Attachments** in F1 for the list and actions. Choose **Import attachment file**, **Link external file** or **Paste image from clipboard**. Tab moves between fields, Enter saves and Esc cancels. To open a file, choose its **Open** row. The inspector's **Attachments** tab also offers the actions and shows the note's saved entries. In the CLI, `attachment list` gives current one-based numbers for `attachment open`. Refresh the list after changing note metadata.

Opening is explicit and uses the Linux desktop's `xdg-open`. An external link opens the original path. A managed file opens as a verified copy with its suggested name in the library's private `attachment-opens` directory under XDG state. Copies remain available after the opener returns so desktop applications can read them. Clear these private copies after closing their applications. The CLI waits for the opener's status. [Desktop opener options](https://man.archlinux.org/man/xdg-open.1.en)

Image capture reads PNG data up to 32 MiB when explicitly invoked. It uses `wl-paste` on Wayland or `xclip` on X11. When clipboard data or the helper is unavailable, the action reports the failure and the same image can be imported from a file. File import, links and search work headlessly. [Wayland clipboard options](https://man.archlinux.org/man/wl-paste.1.en) · [X11 clipboard options](https://man.archlinux.org/man/xclip.1)

File matches come from the attachment records in Markdown and are rebuilt with the index. Use `doctor` to check managed object integrity and `attachment list` to check external paths. Run the keyboard check with `python3 tests/attachments_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"`. See [attachment recovery](RECOVERY.md) for all lifecycle commands and failure cases.

### Detach and recover files

Run `attachment detach NOTE NUMBER` with the one-based number from `attachment list NOTE --json`. Pass `--expect NOTE_SHA256` to bind the number to that listing. Detach prints a revision ID. The last active reference moves managed bytes to file Trash. External originals stay untouched. In the terminal use **Attachments → Detach**.

Use `attachment trash` to inspect counts and `attachment restore NOTE SHA256` to recover a file for an existing entry. Add `--name BASENAME` to attach it to a new destination. **Attachments → File Trash** offers individual recovery and permanent removal. Retained history blocks file purge. Read [expiry and backup consequences](RECOVERY.md#undo-expiry-and-permanent-removal) before removing any history.

Run W7 and the interruption checks with disposable libraries.

```sh
cargo test --frozen --test cli attachment_
cargo test --frozen --lib store::crash_tests
python3 tests/attachments_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

## Import a Markdown directory

Choose a source tree separate from the destination library. A single `.md` or `.markdown` file also works. In that case the parent directory is the asset root. Run the preview and review its folder and file destinations, collision decisions, links, asset choices and warnings. Apply the printed token with the same selections.

```sh
mnemode --library ./library import ./source --dry-run \
  --note A/Обзор.md --note B/Цель.md --asset assets/Выбран.svg

mnemode --library ./library import ./source --expect TOKEN \
  --note A/Обзор.md --note B/Цель.md --asset assets/Выбран.svg
```

Omit `--note` to include all discovered Markdown. Repeat either selection flag to include more paths. Only selected assets referenced by included notes can be copied. Assets default to excluded. Add `--rename` to review incoming title collisions with numeric suffixes. Without that choice, the preview skips colliding titles. Use `--json` on either invocation for structured output. An unchanged source path and byte digest are reported as a duplicate when the fingerprint is found in active notes or Trash. Duplicates are skipped. Changed content needs a fresh review.

In the terminal, open F1 and choose **Import Markdown**. Enter the source path, then use Tab to enter optional note and asset selections. Enter one relative path or a JSON array such as `["A/Обзор.md","B/Цель.md"]` in each field. Type `yes` in the last field to review automatic title suffixes. Enter opens the preview. Scroll through the report and choose **Apply reviewed import** at the end. Esc cancels the form or preview.

A declared folder maps to an existing folder ID or path when it resolves. Remaining notes follow their source directories, with root-level notes in Inbox. Valid, unreserved source IDs are kept. Duplicate or reserved IDs receive new IDs. The importer interprets safe title, aliases, tags and description fields and preserves the exact original fenced header in `imported_front_matter`. This includes malformed YAML, unknown fields and source timestamps. An unterminated header remains in the Markdown body. Fields that could imply application behavior, including templates, related IDs, typed properties and external files, stay in the archived header for inspection.

The second pass resolves unambiguous `[[title]]`, `[[path/name|label]]` and `[[path/name#heading|label]]` within the source set. Unique headings in newly imported notes get stable anchors. Markdown file links, unsupported embeds, unresolved wiki links, code and literal HTML remain in source. An unresolved native ID that could bind in the destination receives a shared dangling ID and a report entry. Selected compatible local Markdown asset references and path-based wiki embeds become references to managed copies. Existing identical managed bytes can be reused or restored from Trash. Paths escaping the source root, symlinks, special files and hidden tree entries are skipped. The importer never launches content.

An import publishes its new notes, companion folders, assets and one revision under the same journal. A stale token requires a fresh preview. After an interrupted apply, [reopen twice and check the report](#recover-an-interrupted-library-write) before retrying. Before the marker, recovery withdraws all new live files and restores the original companion. After the marker, it retains the full import. The live library may have empty support directories and hidden staging or retained copies after an interruption, as described in the recovery guide. Use Trash for later removal of imported notes.

Run the import half of W8 with `python3 tests/import_smoke.py target/09/release/mnemode` using a release binary built in that target directory. The smoke copies the fixture tree, compares the source bytes, selects notes and assets, checks link and metadata preservation, previews duplicates and exercises terminal cancellation. Verify portable output with the export workflow below.

## Export Markdown and transfer notes

Use a fresh destination directory with an existing parent outside the library. Review the paths, selected managed files and reference report before writing. Repeat the same options with the printed token. For machine-readable output add `--json`.

```sh
mnemode --library ./library export ./reading-copy --portable --folder '/Исследования' --dry-run
mnemode --library ./library export ./reading-copy --portable --folder '/Исследования' --expect TOKEN
```

Omit `--folder` and `--note` for the whole library, including active templates and empty virtual folders. Repeat `--note ID` to select notes by full ID or unique prefix. Use `--folder` with a folder ID or virtual path to include a subtree. Managed files referenced by selected notes are included by default. Repeat `--asset SHA256` to limit the managed files, or use `--no-assets` to exclude them. Exports omit Scratch, drafts, private state, history, Trash and external file contents. The report lists external paths as dependencies.

Original mode is the default and copies selected Markdown bytes exactly. Portable mode produces a reading copy with headings, metadata summaries and ordinary relative Markdown links. Open its files in a Markdown reader with inline HTML enabled for stable section anchors. Fixed labels keep their wording. Dynamic labels use the current title or heading. Existing relative Markdown links are rewritten when their targets and syntax can be checked. Missing topics, broken or ambiguous anchors, omitted targets, literal HTML and unresolved local references appear in the report. Unresolved source text remains visible. Raw HTML, highlights and renderer-specific fragments still depend on the viewer.

In both modes, `mnemode-export.json` lists the source library ID, output paths and payload digests, selected folder roles and reference report. Notes sit under `notes/` and managed files under `assets/`. Filename mapping keeps Unicode, replaces reserved path characters, trims unsafe names and shortens long components. Collisions under Unicode case folding and normalization add an ID suffix and then a number if needed. A fresh export is staged beside its destination and published in one rename that requires the destination to remain absent. A failed or interrupted preparation can leave a hidden `.mn-export-*.new` directory in that parent. Inspect the reported location before retrying to a new path.

In the terminal, choose **Export Markdown** from F1. The form starts with the active saved note or selected note or folder when available. Choose an ID, a JSON array, `folder:/Path` or leave the selection blank to export the library. Enter `original` or `portable`. The assets field accepts a digest, a JSON array, `none` or blank for all. Enter opens the preview. Scroll to **Write reviewed export** to apply, or press Esc to cancel.

### Transfer an original export into another library

```sh
mnemode --library ./library export ./transfer --note NOTE_ID --note LINKED_ID --dry-run
mnemode --library ./library export ./transfer --note NOTE_ID --note LINKED_ID --expect EXPORT_TOKEN
mnemode --library ./other-library import ./transfer --dry-run --rename
mnemode --library ./other-library import ./transfer --expect IMPORT_TOKEN --rename
```

Use **Import Markdown** in the terminal for the same transfer preview. Give the export directory containing its manifest. Select notes and assets by their listed relative paths when taking a smaller subset. In a native bundle, assets default to the bundled files referenced by the incoming notes. The ordinary Markdown import defaults still apply to sources without a manifest. A portable bundle is for reading. Use an original export to preserve native identities and metadata.

Transfer checks all listed payloads against the manifest and leaves the source in place. A free note ID is retained. A collision, including a reserved historical or dangling ID, gives the incoming note a fresh ID. Existing notes keep their identities. An active prior import from the same source library and note ID is reported as a duplicate and can serve as a reference target in a later selection. A duplicate in Trash remains excluded. Title collisions skip incoming notes by default or add numeric suffixes with `--rename`. Incompatible property definitions skip affected notes. The preview also stops a source folder from taking the name of a destination system folder with a different role.

Native links, Related notes and typed note-property values follow the incoming ID map. Section anchors and both forms of saved label are retained. Omitted targets stay unresolved. The preview reports a replacement dangling ID when the original could bind to unrelated destination content. Import maps folder ancestry and the Inbox and Templates folder roles, installs compatible used property definitions, and copies selected bookmarks, overviews, template defaults and template destinations when their targets are newly imported and the applicable roles are available. The destination keeps its Inbox note, capture target and existing folder roles. Managed attachments without selected payloads are omitted from the copied attachment metadata and reported. External attachment paths remain as metadata. Saved searches, unknown companion settings and private state belong to library recovery workflows.

Run the export and transfer half of W8 with `python3 tests/export_smoke.py target/09/release/mnemode`. The smoke reads exported files directly, checks relative links and managed bytes, verifies unresolved targets and transfers a note set into a library with colliding IDs. It also checks terminal preview and cancellation at 80×24.

## Move notes to Trash, restore or purge

Run the commands below with `mnemode --library PATH`. Use a disposable library for purge examples.

| Command | Result |
|---|---|
| `trash list` | List trashed notes as JSON with their IDs, titles, original folder IDs and source digests. |
| `trash preview move NOTE` | Review a move from active notes to Trash. |
| `trash move NOTE --expect TOKEN` | Apply the reviewed move using the preview's `expected` value. |
| `trash restore NOTE [--title TITLE] [--folder FOLDER]` | Restore the original ID and home. Choose a new title or existing destination if the original home is gone or its title is taken. |
| `trash preview purge NOTE` or `trash preview purge --all` | Review selected trashed notes, consequences and the backup option. |
| `trash purge NOTE --expect TOKEN --confirm [--backup NEW_DIRECTORY]` | Permanently remove the reviewed note. Use `--all` in place of NOTE to empty the note Trash. |

Use full note IDs or unique prefixes. A preview counts distinct source notes across ordinary notes, templates and Trash, including self-references. Each source row reports inline occurrences, curated Related notes and typed note-property fields. The preview also lists affected overview and default-template roles, retained revisions and current managed-file usage. A preview becomes stale if the checked library sources or the displayed impact change. The batch commands return exit code 2 for missing confirmation and 4 for stale previews or restore conflicts.

In a terminal, `trash move NOTE` and `trash purge NOTE` show the preview and ask for confirmation. Press Enter or decline to cancel with exit code 130. Purge requires typing `purge` at the prompt. With `--backup`, the destination must be a new directory outside the selected library. The command saves and syncs the exact selected Markdown and its preview before purging. These copies may contain private text. See [full-library backup and restore](RECOVERY.md#back-up-and-restore-a-library) for a complete recovery copy.

Moving a note clears its overview and default-template assignments. The Inbox note is required. Restore preserves the body, creation time, anchors and unknown fields. Restore into an available home without changing the title to recover the exact source bytes. Set folder roles again explicitly if needed. Links to the restored ID resolve again. After purge, [repair affected references](#repair-a-reference-after-purge) in `link broken` or **Broken links**. The list includes inline links, Related notes and typed note properties. Use `link backlinks ID` for a summary by source. Title-only links stay in `link missing` until explicitly resolved. Purge reserves removed IDs, leaves retained revisions readable and covers note Trash only.

Managed-file counts describe the current library. `active_notes` includes templates, `trashed_notes` counts restorable sources and `retained_revisions` counts each group once if either image references the digest. The move preview lists files losing their last active reference in `move_to_trash`. Restore reports referenced bytes in `trash/files/` for [individual recovery](RECOVERY.md) and flags missing or damaged bytes. Purging a note preserves managed bytes and retained revisions.
