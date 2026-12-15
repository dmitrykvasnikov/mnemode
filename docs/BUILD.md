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

Use `cargo fmt --all` to apply formatting. Use `cargo test --frozen --test cli` to run just the smoke tests. They launch the executable with a cleared environment, null stdin and fresh working, home and XDG paths. The tests remove their disposable directories.

## CLI behavior in task 03

| Invocation | Exit | Output |
|---|---:|---|
| `mnemode --help` or `mnemode -h` | 0 | Usage and examples on stdout |
| `mnemode --version` or `mnemode -V` | 0 | Package name and version on stdout |
| `mnemode --unknown` or `mnemode --неизвестно` | 2 | Plain diagnostic on stderr |
| `mnemode` | 2 | Plain usage diagnostic on stderr |

The bare invocation is provisional until the TUI is introduced. Task 03 provides the long entry point, with the short `mn` name left for collision and packaging checks. The current CLI handles arguments before any library or settings access. It offers help and version only.

## Library operations in task 04

The shared Rust API lives in `src/lib.rs`. `Library::create` takes a fresh path under an existing directory and initializes an empty Inbox. `Library::open` opens existing libraries. Use `inbox` or `read_note` to obtain a snapshot and pass it to `edit_note` with the title or body fields to change. `create_note` defaults to Inbox when given no folder ID.

Run `cargo test --frozen --test library` for the process-exit check and golden-fixture tests. These tests use disposable copies. Saving uses Linux filesystem support for no-replace rename and atomic exchange. Keep any adjacent `.mn-…-<note-id>.old` file with the library. It retains the displaced inode, including writes through an external handle that was open during the save. An unresolved `.new` stage blocks normal operations and identifies the path to compare with the live note. Preserve both versions when investigating. Automatic recovery and revision management are scheduled for tasks 07 and 08.
