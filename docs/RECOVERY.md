# Library and attachment recovery

## Back up and restore a library

**Keep the entire archive private.** It contains readable notes, deleted text, history, private Scratch, drafts and local paths. The files are unencrypted. Checksums detect damaged or missing data. Anyone able to replace both the files and the checksums can change the archive. Restore only from a trusted copy.

1. Save open work. Close editors and stop other writers, including external tools. Use the same user, library path and state directory as the original session so Mnemode can find private data. Run the following in a directory containing the source library `notes`. Choose a new backup name under an existing parent outside all libraries, backups, settings, state and cache directories. Keep the backup on separate storage if possible. Before any migration, create and verify a backup and test a fresh restore.

   ```sh
   mnemode --library ./notes backup create ./notes-backup
   mnemode backup verify ./notes-backup
   mnemode backup verify ./notes-backup --json
   ```

2. Check the counts and the private inventory. Copy any listed external files separately using your own storage tools. Keep `manifest.json`, `manifest.sha256`, `library/` and `private/` together, including an empty `private/`. Run verification again after moving the archive. Verification works offline without opening the source, creating settings or updating any index. Avoid opening the archive's `library/` as a working library. A normal open can create lock files that invalidate the inventory.

3. Choose a **new, absent** library path with an existing parent. Use a location outside other libraries and backups. Even an empty existing directory or a previous private registration for this library ID at that path prevents restore. The source library can be offline. Use the account that should own the recovered private state. Omit `--library` on verify and restore.

   ```sh
   mnemode restore ./notes-backup ./recovered
   mnemode --library ./recovered doctor
   mnemode --library ./recovered list
   mnemode --library ./recovered search list
   mnemode --library ./recovered tasks list --state all
   mnemode --library ./recovered history list
   mnemode --library ./recovered trash list
   mnemode --library ./recovered attachment trash
   mnemode --library ./recovered settings path --local
   ```

4. Restore verifies the full archive before staging any output. It rechecks the staged copies, publishes without replacement, opens the result and rebuilds SQLite. It compares note identities, titles, folders, link targets, metadata, tasks and attachment records with the verified source projections, then checks every durable file digest again. Check the reported totals against the backup. Inspect particular links with `link outgoing NOTE_ID` and saved results with `search run 'SEARCH NAME'`. See [draft review](BUILD.md#recover-an-interrupted-edit) before accepting any proposed text. Only switch to the new library after checking the results.

All three backup and restore commands accept `--json` to print the verified manifest. The sensitivity warning from creation goes to stderr. Totals for tasks and native links cover ordinary active notes. Links include unresolved topics. Attachment totals count distinct objects in each store. A file in Trash remains there until [individual recovery](#find-the-right-copy).

## What the archive includes

| Scope | Archived data |
|---|---|
| `library/library.json` | Exact companion bytes including identity, folders and empty branches, roles, bookmarks, saved queries, definitions, retired IDs and extensions. |
| `library/notes/` and `library/trash/notes/` | Active Markdown including Inbox and templates, and restorable Trash notes with original headers. Relative filenames, nested active note directories and unknown metadata survive. |
| `library/files/` and `library/trash/files/` | All managed objects, including unreferenced bytes. Each SHA-256 filename must match its contents. A digest can occupy only one location. |
| `library/history/` | Retained revision manifests and every immutable note and companion image. Either image can protect a managed file. |
| `private/` | Library overrides in `settings.json`, `discovery.json` with recents and queries, `terminal-tabs`, `related-add`, `related-remove`, `scratch.md`, `scratch-conversion.json`, complete draft checkpoints and pending external editor base and body files. The manifest lists the private paths actually present. |

The full library ID is preserved. The restored library gets a fresh random key under `$XDG_STATE_HOME/mnemode` (default `$HOME/.local/state/mnemode`) and a [separate disposable cache](BUILD.md#inspect-and-rebuild-the-index). Private data stays out of the recovered library directory. A restore never applies drafts, runs an editor or installs trusted user configuration.

The archive excludes the registry, global user settings, machine credentials, unrelated files in the private scope, settings reset copies, viewer copies, SQLite and sidecars, locks, pending journals, staging files and displaced sibling slots. Secrets written into notes and other included data remain in the archive. External attachments contribute their recorded paths to `external_dependencies` across active notes, Trash and retained revisions. Mnemode never reads the targets for backup or restoration. Citations and Markdown URLs remain text. Keep any external originals separately.

## If backup or restoration stops

- **Creation fails.** Ordinary open first recovers pending library operations. If that fails, follow [library write recovery](BUILD.md#recover-an-interrupted-library-write). For missing managed bytes, compare the reported digest with live and Trash storage, earlier copies and retained history. Preserve the originals. A missing object, even one used only in history or Trash, prevents a complete backup. A changed inventory, incomplete draft, damaged revision or unexpected file in a managed collection also needs review before retrying.
- **Verification fails.** Preserve the archive. Recopy the full archive from a trusted source or try another verified backup. For an unsupported version use a compatible reader. Never edit a version or regenerate a checksum to make verification succeed. Symlinks, aliases through hard links, special files, path traversal and unexpected payloads are refused.
- **A process stopped before publication.** Hidden sibling directories named `.mn-backup-*.new` or `.mn-restore-*.new`, a private random scope and a temporary registry file may remain. Protect them like the original. Use a fresh destination and retry from verified input. A partial archive without its final manifest checksum cannot pass verification.
- **A restore directory exists.** If `.mnemode/restore-pending` remains, the private registration may be incomplete. Mnemode blocks opening this copy. Preserve it and repeat the restore at a different fresh path. Never remove the marker to bypass this check. If publication finished but the index check failed, preserve the restored files, check space and permissions, then use `mnemode --library ./recovered doctor` and `mnemode --library ./recovered index rebuild`. Compare with a fresh verified restore before relying on the copy.

## Reproduce W9

From the repository root with the [offline build prerequisites](BUILD.md#prepare-the-build-environment) and Python 3.11 or later, run the disposable verification below. It removes only the restored copy's SQLite file for the reconstruction check. The original seed files stay unchanged.

```sh
cargo build --frozen
python3 tests/backup_smoke.py "${CARGO_TARGET_DIR:-target}/debug/mnemode"
cargo test --frozen --test cli w9_
cargo test --frozen --lib interrupted_backup_and_restore
```

## Recover managed attachments

Use `mnemode --library PATH` before each command below. Work in the library that owns the note. For an interrupted write, see [Restart after an interruption](#restart-after-an-interruption). For note text and drafts, see [editor recovery](BUILD.md#recover-an-interrupted-edit).

### Find the right copy

| What you see | What to do |
|---|---|
| An entry marked `available` | Open it with `attachment open NOTE NUMBER`. A managed file opens as a private copy. An external link opens the original. |
| A managed entry marked `trashed` | Run `attachment restore NOTE SHA256`. This returns the verified file to live storage and keeps the existing entry, including its name, title and description. |
| A detached entry is gone | Run `attachment trash` to see recoverable digests. Use `attachment restore NOTE SHA256 --name 'Копия.pdf'` to add a new entry to the selected note. To recover the original metadata, review the detach revision instead. |
| A managed entry marked `missing` | Look for a backup or an identical source. Importing matching bytes can repair the existing reference. Different bytes have a different digest. |
| An entry marked `unavailable` | Check permissions and run `doctor` for managed data. Preserve damaged or duplicate copies for comparison. An external drive may need to be reconnected. |
| A note is in Trash | Use [note restore](BUILD.md#move-notes-to-trash-restore-or-purge) first. It restores the Markdown and note ID. Follow the individual file recovery instructions for any objects still in Trash. |

Use the full 64-character lowercase digest from `attachment list NOTE --json`, `attachment trash` or the note header. The terminal **Attachments** menu offers a **Restore** row for a recoverable entry. To recover a detached file, open the destination note, choose **Attachments → File Trash**, choose the digest and select **Restore to this note**. Supply a basename if the note has no matching record. Returning an object to live storage makes it available to every existing reference to that digest.

### What moves and what stays

- `attachment detach NOTE NUMBER` removes one entry and prints its revision ID. Numbers start at one. Use `--expect NOTE_SHA256` with the `note_sha256` from the last JSON listing to reject a stale selection. In the terminal choose **Detach** and review the consequence before confirming.
- One managed copy lives at `files/<sha256>` while shared. References in templates count. Different names or labels on one note may share bytes. Removing one entry preserves all others. Detaching the final active reference or moving its note to Trash moves the object to `trash/files/<sha256>` in the same transaction. The note move preview lists these digests under `move_to_trash`.
- Importing the same bytes from another path compares the staged bytes with the existing object. A matching Trash object returns to live storage. An exact repeat can recover an existing entry without editing Markdown. A mismatch stops the import.
- Detaching an external link removes only its record. Note removal, history operations, rebuild and managed file purge never follow or modify the external target. Explicit listing checks its availability.
- `attachment trash` reports distinct active notes, trashed notes and retained revision groups per digest. Each group counts once even if both images or several members reference the file. Counts come from the current library files. Index rebuild preserves them. Direct edits outside Mnemode can strand objects. Rebuilding never moves or collects them.

### Undo, expiry and permanent removal

Use `history preview OP` and `history show OP NOTE --before` to check the original note. `history undo OP` reverses an unchanged saved group. After reviewing intervening edits use `history restore OP --before --expect TOKEN` when compatible. Reinstating a managed reference verifies its bytes and brings a recoverable copy back with the new revision. Reversing the last import can move the file to Trash again.

Both images of every retained revision protect managed bytes, even after the note is permanently removed. The [revision limit](BUILD.md#inspect-and-restore-revisions) defaults to 20 distinct saves per note. A lower limit can expire entire groups across the library on the next save. A later increase cannot bring them back. Expiry releases the group's protection and leaves the file in place. File Trash is emptied manually, one digest at a time. `trash purge --all` covers notes only.

**Permanent removal can leave a restored Trash note with a missing file.** Inspect the affected note IDs, incoming references, revision IDs and managed files before continuing. To cancel, stop at a preview or press Esc in the terminal.

1. Run `attachment preview purge SHA256`. If `blocked` reports active notes, restore the file or detach the references deliberately. If retained revisions protect it, keep the file or inspect each operation separately.
2. Run `attachment preview expire OP` for one listed operation. Expiry removes undo and restore for **every note in the group**, including other managed files' history and any companion changes. Review both sides with `history show`. To proceed, use `attachment expire OP --expect TOKEN --confirm --backup NEW_DIRECTORY`. This expires just the selected group. Recheck the file preview after each change.
3. When the file preview is unblocked, use its fresh `expected` token with `attachment purge SHA256 --expect TOKEN --confirm --backup NEW_DIRECTORY`. The library rechecks the preview under the write lock. Purge permanently removes that managed object. Other notes' links and external files stay intact.

The terminal offers **Review permanent removal** in **File Trash**. A blocked file lists the operations available for expiry review. For each destructive action, type the full displayed ID to confirm. A stale preview requires another review.

The optional backup destination must be a new directory outside the library. It receives `preview.json` and either the verified file named by digest or the revision manifest and images under `revision/`. A revision backup contains the saved note and companion images. Save the managed file separately before purging it. These limited copies may contain private information. They do not provide a complete library backup or secure erasure of other copies.

### Restart after an interruption

Run `doctor` for a read-only check, then `list` to recover under the library lock. Reopen twice and check the affected note, `attachment list NOTE`, `attachment trash` and `history list` before retrying. An interrupted purge may already have committed.

A [prepared plan](../decisions/FORMAT.md#publication-and-recovery) with no commit marker selects the previous state. A matching marker selects the saved state. Recovery checks the managed plan checksum, canonical paths and every participating object before changing a note. Purge retains the file in the transaction directory until the marker is durable. A stopped expiry can leave a retired group under `.mnemode/<operation>.expired`.

If recovery stops, stop all writers and preserve the entire directory, including hidden files. Resolve disk space or permissions first. Compare checksums on a separate copy. Preserve either side if a digest is missing, duplicated or changed. Never delete a journal or replace a competing version to clear an error. See the [write recovery guide](BUILD.md#recover-an-interrupted-library-write).
