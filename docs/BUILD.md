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
| Ctrl+S | Save to the same note. If the note changed on disk, the editor reports the failed save and keeps the buffer open. |
| Ctrl+Q | Quit. If there are unsaved changes, press Esc to return to the buffer or `d` to discard the changes and quit. |

Run the W1 smoke test on Linux with Python 3.11 or later. It builds its disposable libraries through the CLI and drives the built application in an 80×24 pseudo-terminal.

```sh
cargo build --frozen
python3 tests/terminal_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
```

## Library operations in task 04

The shared Rust API lives in `src/lib.rs`. `Library::create` takes a fresh path under an existing directory and initializes an empty Inbox. `Library::open` opens existing libraries. Use `inbox` or `read_note` to obtain a snapshot and pass it to `edit_note` with the title or body fields to change. `create_note` defaults to Inbox when given no folder ID.

Run `cargo test --frozen --test library` for the process-exit check and golden-fixture tests. These tests use disposable copies. Saving uses Linux filesystem support for no-replace rename and atomic exchange. Keep any adjacent `.mn-…-<note-id>.old` file with the library. It retains the displaced inode, including writes through an external handle that was open during the save. An unresolved `.new` stage blocks normal operations and identifies the path to compare with the live note. Preserve both versions when investigating. Automatic recovery and revision management are scheduled for tasks 07 and 08.
