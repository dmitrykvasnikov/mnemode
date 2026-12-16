# How to run Mnemode

Open a terminal and go to the project directory.

```bash
cd ~/code/mnemode
```

The commands below use the release binary in this checkout. If it is missing, see [Run from source](#run-from-source).

## Create a library once

Choose a directory that does not yet exist. This example uses `~/mnemode-notes`. If you already have a Mnemode library, skip this step and use its path when launching the editor.

```bash
./target/07/release/mnemode --library ~/mnemode-notes library create
```

## Open the Inbox editor

```bash
./target/07/release/mnemode --library ~/mnemode-notes
```

Press Enter on Home to open Inbox. Type or paste text to edit. Mnemode saves automatically after two seconds without a text change.

| Key | Action |
|---|---|
| F1 | Open the command palette |
| F2 | Switch between open buffers |
| Ctrl+S | Save immediately |
| Ctrl+F | Find text, then press Enter to jump to a match |
| F3 | Jump to the next match |
| Ctrl+Q | Save and quit |

## Run from source

With [Rust and Cargo installed](docs/BUILD.md#prepare-the-build-environment), run the first command only if you need to create a new library.

```bash
cargo run -- --library ~/mnemode-notes library create
```

Open the editor with the following command.

```bash
cargo run -- --library ~/mnemode-notes
```
