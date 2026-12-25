# Mnemode command reference

Run `mnemode --help` for the command list, `mnemode note edit --help` for an operation's options and `mnemode --version` for the package version. Use `--library PATH` to select the working library for that invocation. A bare terminal invocation opens Home and offers to create or open a library. With `--library PATH`, it opens Home in that library. The [Linux package](INSTALL.md) supplies `mn` as a short name for the same executable.

For a duplicate note title, see [resolve a title collision](BUILD.md#resolve-a-title-collision) for retries, merge review and batch commands.

## Start with a separate demo library

From the repository root, build using the [offline prerequisites](BUILD.md#prepare-the-build-environment). This example runs in a subshell with fresh configuration, cache and state directories. The setup script accepts an explicit executable and a fresh destination. It seeds a reading note, a task, a tag and an Inbox link.

```sh
(
  set -eu
  cargo build --frozen
  bin="${CARGO_TARGET_DIR:-target}/debug/mnemode"
  demo="$(mktemp -d)"
  trap 'rm -rf -- "$demo"' EXIT
  export HOME="$demo/home" XDG_CONFIG_HOME="$demo/config"
  export XDG_STATE_HOME="$demo/state" XDG_CACHE_HOME="$demo/cache"
  unset VISUAL EDITOR DISPLAY WAYLAND_DISPLAY
  sh examples/demo-library.sh "$bin" "$demo/notes"

  mn_demo() { "$bin" --library "$demo/notes" "$@"; }
  "$bin" library list "$demo" --json
  mn_demo note show '/Reading/Reading notes'
  printf '%s\n' 'Ещё одна мысль' | mn_demo capture
  mn_demo find '"field notes" tag:reading' --json
  mn_demo tasks list --json
  mn_demo doctor --json
  mn_demo --profile default --color false
)
```

The final command needs terminal input and output. For a headless run, end the example after `doctor`.

## Keyboard tour

1. On Home, use Up and Down to move the `>` selection. Press Enter on **Inbox** and read the link. Use F1 then **Follow link at cursor** on the link, or use **Quick switcher** and type `rdng` to open *Reading notes*.
2. Use F1 then **Search library** and enter `"field notes" tag:reading`. Select a result with Enter to go to its passage. F4 and F5 navigate backward and forward in the default bindings.
3. In the note, move the cursor within the Cyrillic line. Use F1 then **Open Scratch**. Paste two lines of trial text. F2 lists open buffers. Choose *Reading notes* and continue at the saved cursor. Scratch is private to the current library and stays out of normal search, tasks and exports.
4. Open F1, type `Show active key bindings`, and resize from 80×24 to 120×40 and back before pressing Enter. Esc dismisses the help and returns focus. Use **Toggle navigation sidebar**, **Toggle inspector** and **Cycle focus** to follow the pane labels. **Toggle focus mode** hides both sidebars.
5. In **Quick capture**, press Ctrl+V with an empty in-app clipboard and the display variables unset. Read the fallback hint, paste or type the text directly, then preview and save with Enter or cancel with Esc. Ctrl+Q requests a safe exit.

F1 also offers **Keyboard tour**, **Check library health** and **Show effective settings**. Health lists source issues and cache freshness. To repair or rebuild, use the commands under [Diagnostics and recovery](#diagnostics-and-recovery).

### Profiles and accessibility

Launch with `--profile default`, `--profile emacs` or `--profile vim`. Try the same movement, search, save and buffer steps in each profile. F1, F2 and Ctrl+Q are available in the built-in profiles. F1 **Show active key bindings** gives the effective shortcuts after overrides. The [build guide](BUILD.md#preferences-and-keyboard-profiles) includes settings examples, custom keys and reset.

| Profile | Try in an open note |
|---|---|
| Default | Arrows to move, Shift+Right to select, Ctrl+F to find, Ctrl+S to save, Ctrl+Z to undo. |
| Emacs | Ctrl+B / Ctrl+F to move, Ctrl+S to find, Ctrl+X then Ctrl+S to save, Alt+U to undo. |
| Vim | `h j k l` in Normal mode, `v` to select, `i` to enter Insert, Esc to return to Normal, `/` to find and `:w` then Enter to save. |

Use `--color false` for monochrome. State, selection and pane focus remain visible as text. For a narrow terminal, use **Toggle focus mode** and open the inspector on demand. Try bracketed multiline paste with `Привет é 中` and compare the saved text using `note show`. The [quality audit](QUALITY.md) lists tested sizes and accessibility limits.

## Map of operations

The CLI examples use `mn_demo` from the demo setup. Replace it with `mnemode --library PATH` in other shells. Get live IDs and byte coordinates from the listed reads. Refer to the linked recipes for required confirmation, token and option details. Palette names are in bold.

| Work | CLI command family and runnable example | Terminal route |
|---|---|---|
| Libraries | `library create`, `library open`, `library list [DIRECTORY]` and `library capture-target [NOTE]`. List scans direct children for v1 companions and a notes directory. It skips symbolic links and staging names and reports invalid candidates on stderr. | Bare Home to create or open. Ctrl+L or **Open library** to switch. **Quick capture destination** sets the target. |
| Notes and capture | `mn_demo note list --json`, `mn_demo note show '/Reading/Reading notes'`, plus `note new/edit/move/rename` and `capture`. Top-level `show` and `list` also work. See [capture and template preview](BUILD.md#capture-and-template-preview). | Home, **Quick capture**, **Capture as note**, **Capture as task**, **Append to note**, **New note**. Use **Edit metadata** and **Edit in external editor** from an open note. |
| Folders and overviews | `mn_demo tree --json`. Use `folder create/overview/rename/move/delete/demote`. Use `folder rename FOLDER NAME` and `folder move FOLDER PARENT` to preview. See [folder recipes](BUILD.md#navigate-and-edit-virtual-folders). | **Browse folders** or the navigation sidebar. Choose a folder to see rename, move, overview, delete and demotion actions. |
| Discovery | `mn_demo switch list rdng --json`, `mn_demo find '"field notes" tag:reading' --json`. `switch open` records a selection and writes Markdown. `bookmark list/add/remove` and `search list/save/edit/rename/delete/run/history` manage discovery. See [query syntax](BUILD.md#search-text-and-filter-notes) and [named searches](BUILD.md#save-and-run-named-searches). | **Quick switcher**, **Search library**, **Search options**, **Saved searches**, **Open Recent**, **Open bookmarks**, **Toggle bookmark**. |
| Metadata and tags | `mn_demo metadata resolve 'Reading notes'` and `mn_demo tag complete read --json`. Use `metadata show/aliases/description`, `property list/define/set/unset` and `tag add/complete/rename/merge`. See [typed metadata recipes](BUILD.md#edit-and-filter-note-metadata). | **Edit metadata**, **Define property**, **Browse tags**. The inspector shows current values. Use the CLI for bulk tag rename and merge. |
| Links and citations | `mn_demo link missing`. Use `link source/outgoing/backlinks/broken/trashed/mentions`, and checked `link insert/bind/retarget/remove/to-topic/repair/refresh`. Use `related list/add/remove` and `reference list/set`. See [link recipes](BUILD.md#follow-and-edit-stable-links), [repairs after purge](BUILD.md#repair-a-reference-after-purge) and [relationships](BUILD.md#edit-related-notes-and-external-references). | **Follow link at cursor**, **Insert link**, **Edit link at cursor**, **Backlinks**, **Related notes**, **References**, **Missing notes**, **Broken links**. Use the CLI for bulk fallback refresh and mention discovery. |
| Templates | `mn_demo template list --json`. Use `template save/default/destination` and `note new --template` or `capture --template`. See [capture recipes](BUILD.md#capture-and-template-preview). | **Browse templates**, **Save as template**, **Use a template**, **Folder default template**, **Template destination**. |
| Structure and revisions | `mn_demo history list --json`. Use `note extract/refile/promote/merge` and `history preview/show/undo/restore`. See [transfers](BUILD.md#extract-promote-and-refile), [merge](BUILD.md#merge-notes-and-demote-folders) and [history](BUILD.md#inspect-and-restore-revisions). | **Open outline**, section and fold commands, **Refile section**, **Extract selection**, **Extract section**, **Promote note to folder**, **Merge note**, **Undo last transfer**. Use the CLI for general saved revision inspection and restore. |
| Tasks | `mn_demo tasks list --state all --json`. Use `tasks complete/reopen` with marker byte and digest. See [task recipes](BUILD.md#find-and-edit-tasks). | Home Tasks or **Open Tasks**. Enter jumps to a source, Space changes state. In a note use **Toggle task or checklist item**. |
| Attachments and Trash | `mn_demo attachment trash` and `mn_demo trash list`. Use `attachment import/link/paste-image/list/open/detach/restore/preview/expire/purge` and `trash preview/move/restore/purge`. See [attachment recovery](RECOVERY.md#recover-managed-attachments) and [note Trash](BUILD.md#move-notes-to-trash-restore-or-purge). | **Attachments**, **Move note to Trash**, **Open Trash**. Preview and confirm in the relevant view. Use the CLI for bulk note purge. |
| Import, export and backup | `mn_demo export "$demo/reading-copy" --portable --dry-run --json`. Use `import` and `export` with reviewed plans, and `backup create`, `backup verify`, top-level `restore`. See [interchange](BUILD.md#import-a-markdown-directory) and [backup and restore](RECOVERY.md#back-up-and-restore-a-library). | **Import Markdown** and **Export Markdown**. Use the CLI for backup, verification and whole-library restore. |
| Settings and health | `mn_demo settings --json`, `mn_demo doctor --json`, `mn_demo index status --json`. Use `settings path/reset` and `index list/rebuild`. | **Show effective settings**, **Show active key bindings**, **Reload settings**, **Reset user settings**, **Reset library settings**, **Check library health**. Rebuild through the CLI. |

## Automation and output

Prefer a full ID from a JSON listing when planning a write. `show` and `note show/edit/move/rename` also accept a unique ID prefix or an absolute virtual path such as `'/Reading/Reading notes'`. Other commands specify their target syntax in help. Absolute virtual paths are composed of folder names and titles. Escape literal slashes and backslashes as `\/` and `\\`. An ambiguous match requires selection by ID. Fuzzy switcher matches are suggestions.

Examples within the demo shell

```sh
printf '%s\n' 'Привет из скрипта' 'вторая строка' |
  mn_demo note edit '/Reading/Reading notes' --stdin
mn_demo note show '/Reading/Reading notes' > "$demo/reading.md"
mn_demo find --json '"Привет из скрипта"' > "$demo/hits.json"
mn_demo doctor --json > "$demo/health.json" 2> "$demo/doctor.log"
```

`note edit --stdin` replaces the complete body and prints its ID on success. UTF-8 bytes are read through EOF. Empty input clears the body. The save compares against the note seen before reading stdin. Without `--stdin`, `note edit` requires a terminal and a trusted external editor. For new notes or capture, pass quoted text or a pipe. Use `--` before a positional value beginning with a hyphen.

Stdout carries the requested data. Diagnostics and rebuild progress go to stderr. Structured responses are a single JSON document with a trailing line feed. Empty lists return `[]`. Commands that emit raw Markdown or saved source preserve its content, including authored whitespace. Legacy text reports remain available when a command offers `--json`. JSON fields may grow as the product adds information.

| Output | Commands |
|---|---|
| JSON by default | `metadata show/resolve`, `link` subcommands, `related list`, `reference list`, `trash list/preview`, `attachment trash/preview`, `capture --preview`, `note new --preview`, `note extract/refile/promote/merge`. |
| JSON with `--json` | `library list`, `list`, `note list`, `tree`, `folder rename/move/delete/demote`, `index list/status/rebuild`, `doctor`, `find`, `switch list`, `bookmark list`, `search list/run/history`, `property list`, `tag complete/rename/merge`, `history list/preview`, `tasks list`, `settings`, `template list`, `attachment list`, `import`, `export`, `backup create/verify`, `restore`. |
| Raw body or source | `show`, `note show`, `switch open`, `history show`. |

For repeatable scripts, set any needed flags and use a known HOME and XDG environment. Capture, edits, queries, imports, exports and recovery run without a display. Desktop clipboard and attachment open are explicit actions with local helper requirements. Destructive operations use a reviewed token, and purge or expiry requires explicit confirmation. For reciprocal related-note changes pass `--reciprocal` or `--one-way` to select behavior independently of stored answers. Ordinary opens can finish a previously prepared transaction. Indexed reads can rebuild projections. Successful searches and switcher opens can update private history.

| Exit | Meaning |
|---:|---|
| 0 | Success, including help, version, empty results and an available health report containing issues. |
| 1 | Operation failure, such as a malformed library, invalid stored data or a failed helper. |
| 2 | Usage error, such as invalid command arguments or query syntax, missing confirmation in batch mode, or invalid piped UTF-8. |
| 3 | Missing required library selection, input path or target. |
| 4 | Ambiguous match, conflicting destination, changed source or stale preview. |
| 130 | Cancelled index rebuild or declined interactive Trash action. |

## Diagnostics and recovery

Check `doctor --json` for `index`, `complete`, `files`, `active`, `templates`, `trash`, `pending_recovery`, `conflicted_ids` and `issues`. Issues carry a path and detail. Inspect issues even when the index is current. Malformed files and duplicate IDs can make coverage incomplete. Health also checks broken references and missing managed attachments. The CLI health check keeps the library and private state read-only.

- For a missing or stale cache, use [index rebuild](BUILD.md#inspect-and-rebuild-the-index) once source issues are understood.
- For a damaged file or duplicate ID, preserve both copies and compare the original sources before an explicit repair. Use the [library recovery guide](RECOVERY.md) for missing managed bytes or backup restoration.
- For a pending write, follow [interrupted library recovery](BUILD.md#recover-an-interrupted-library-write). For an abandoned edit, see [draft review](BUILD.md#recover-an-interrupted-edit).
- For a configuration or shortcut problem, run `settings --json` to see origins and warnings, or open **Show effective settings** and **Show active key bindings**. Use the [settings reset procedure](BUILD.md#preferences-and-keyboard-profiles) to retain a backup.

Mnemode runs locally. The health report and command diagnostics can contain paths and names. Store any redirected reports privately.

## Verify W10

Run from the repository root on Linux with Python 3.11 or later and the [offline build dependencies](BUILD.md#prepare-the-build-environment).

```sh
cargo build --frozen
bin="${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/contract_smoke.py "$bin"
python3 tests/preferences_smoke.py "$bin"
python3 tests/recovery_smoke.py "$bin"
cargo test --frozen --test cli
```

The contract check walks command help, checks actual JSON and exit codes in a clean batch environment and drives all three profiles through a Linux pseudo-terminal. The settings and recovery checks cover precedence, custom key reset, external edit conflicts, abandoned drafts and terminal cleanup.
