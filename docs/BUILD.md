# Build and test Mnemode

Use Linux with a native linker and libc development files, stable Rust and Cargo 1.96 or later, and rustfmt. Task 03 used Rust and Cargo 1.96.0 with rustfmt 1.9.0-stable on x86-64 Arch Linux. The build uses one Cargo package. `Cargo.toml` pins clap to 4.5.53 and `Cargo.lock` pins the full dependency graph.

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

## CLI capture and retrieval

Use `--library PATH` for each library operation. The path applies to one invocation. Run `mnemode --help` for usage and `mnemode --version` for the package version. With terminal input and output, omit the subcommand to open the Inbox editor. Batch invocations require a subcommand. Packaging checks will cover the short `mn` name.

| Command | Result |
|---|---|
| `library create` | Initializes a fresh directory under an existing parent. |
| `capture [TEXT]` | Appends a UTC RFC 3339 heading and UTF-8 Markdown to Inbox. Prints the full Inbox ID. An omitted argument reads stdin through EOF. |
| `show [ID]` | Writes the note's Markdown body byte-for-byte. Omit the ID for Inbox. Full IDs and unique ID prefixes work. |
| `list` | Lists active notes in full ID order, with tab-separated note ID, folder ID and title. Titles escape control characters and backslashes. |

Quote text containing spaces and use `capture -- '…'` for text beginning with a hyphen. Pass quoted text or a pipe to capture. An empty or whitespace-only capture is a usage error. Commands print data to stdout and diagnostics to stderr.

| Exit | Meaning |
|---:|---|
| 0 | Success, including help, version and empty output. |
| 1 | Operation failure, such as a malformed library or an I/O failure. |
| 2 | Usage error, including missing commands and empty or non-UTF-8 capture input. |
| 3 | Missing library selection, path or note. |
| 4 | Ambiguous ID or write conflict, including an existing destination for library creation. |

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

## Terminal Inbox editor

Run `mnemode --library /path/to/library` from a terminal. The editor opens the Inbox selected by the library and displays its Markdown source. Use the arrow keys, Home, End, Page Up and Page Down to move. Type or paste to edit, and use Backspace or Delete to remove text.

| Key | Action |
|---|---|
| Ctrl+F | Open find. Type a case-sensitive literal and press Enter to move to a match. Esc cancels the prompt. |
| F3 | Move to the next match, wrapping at the end of the document. |
| Ctrl+S | Save immediately. The editor also saves after two seconds without a text change. |
| Ctrl+Q | Flush edits and quit. If saving fails, Esc returns to editing, `k` keeps a verified draft if available and `d` explicitly discards the edits. A competing edit opens the comparison described below. |

The editor periodically checks the open note by ID. A clean buffer reloads automatically. A dirty buffer keeps its text and stops autosaving on conflict. Each edit also checkpoints a private draft. **Unprotected draft** means that recovery cannot be relied on. Keep the editor open until you can save, copy the text or restore access to private storage. See [recovery](#recover-an-interrupted-edit) for the controls.

Run W1 and the single-note part of W11 on Linux with Python 3.11 or later. These tests use disposable CLI libraries, isolated private state and 80×24 pseudo-terminals.

```sh
cargo build --frozen
python3 tests/terminal_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
python3 tests/recovery_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

## Recover an interrupted edit

1. Reopen the same directory with `mnemode --library PATH` under the same user and state directory. Mnemode checks interrupted library writes first. The terminal then offers one abandoned Inbox draft at a time. Running sessions keep separate drafts. CLI `show` reads the recovered library and never applies private drafts.
2. **Recovered draft** means the original base still matches. **Conflict** means disk changed. Both views start read-only. Press Tab to switch between the draft and the disk snapshot. Use the arrow keys or Page Up and Page Down to inspect both bodies. The editor never appends a recovered capture again.
3. Choose an action from the table. Reopen to review any other abandoned drafts.

| In comparison | Effect |
|---|---|
| `r` | Resume a matching draft. Ctrl+S saves it, further edits enable idle saving and Ctrl+Q flushes it. Every save checks the base again. |
| Ctrl+N | Keep both. Create a separate note with the draft body in the original folder. Find the new ID in the status line or CLI `list`, then use `show ID`. The current Inbox stays intact. |
| Ctrl+Q | Keep the verified private draft and quit. Reopening offers it again. |
| Ctrl+D | Request discard. Press `d` to discard the private draft and quit or Esc to cancel. |

Private files live under `$XDG_STATE_HOME/mnemode`, defaulting to `$HOME/.local/state/mnemode`. Use a user-only directory outside the library. Each file in `registry/` maps the SHA-256 of the library ID followed by the absolute root path bytes to a random local key. Copies at different paths have separate keys. Inspect `<key>/drafts/<session>/<id>/` for `base.md`, `proposed.md` and `draft.json`. Both Markdown files include the header. Check their SHA-256 values against `base` and `proposed` in the JSON. Preserve damaged or unrecognized drafts and any temporary directories for manual comparison. Keep private copies out of the library and out of shared locations.

## Recover an interrupted library write

Normal opens and subsequent operations check for a pending transaction under `.mnemode/transactions/<operation>/`. Leave `.mnemode/lock` in place. Recovery takes exclusive access. It validates the single-note plan, the required images in `objects/`, the live path and its sibling slot. A prepared plan without a commit marker selects the previous state, including absence for a new note. A valid `committed` marker selects the new state. Reopening again leaves the result unchanged. Check `show` before retrying an interrupted capture. A fresh shell invocation is a new append.

- Keep hidden files alongside the notes. `.mn-<operation>-0.old` retains the displaced inode or the rolled-back proposal. An external program with an open handle may still write to it. Earlier saves may have a note ID in place of the ordinal. Unpublished `.part` files and `.building` directories can contain work that never reached preparation.
- If access or space runs out, restore it and retry opening. On a conflict, batch commands exit 4 with a diagnostic on stderr. Stop writers, preserve the complete directory including hidden files and private drafts, and investigate on a separate copy. Compare the live note, `.part`, `.new` or `.old` slot and the objects named by `prepared.json`. Use `sha256sum` on those files. The marker must contain the prepared file's SHA-256 and one line feed.
- Keep any third version separately. If the expected files can be independently verified, restore the matching pair on the copy, reopen twice and check both versions. For an older unclaimed `.new`, preserve it outside the copy's notes tree before reopening the copy. Never guess a marker, discard a suspect slot or edit a damaged plan to force recovery. If the pair is uncertain, keep the original evidence and recover the text manually into a fresh library.

## Shared library operations

The shared Rust API lives in `src/lib.rs`. `Library::create` takes a fresh path under an existing directory and initializes an empty Inbox. `Library::open` opens existing libraries. Use `inbox` or `read_note` to obtain a snapshot and pass it to `edit_note` with the title or body fields to change. `create_note` defaults to Inbox when given no folder ID.

Run `cargo test --frozen --test library` for the process-exit check and golden-fixture tests. Run `cargo test --frozen --lib store::crash_tests` for the disposable writer and recovery kills and `cargo test --frozen --test cli` for separate capture processes and conflict exit codes. The crash barriers exist only in the unit-test build. The store needs Linux no-replace rename, atomic exchange, file locking and directory sync. Single-note recovery currently retains displaced versions without pruning. Grouped changes and revision retention belong to Task 08.
