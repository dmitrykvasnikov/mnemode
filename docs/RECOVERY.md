# Recover managed attachments

Use `mnemode --library PATH` before each command below. Work in the library that owns the note. For an interrupted write, see [Restart after an interruption](#restart-after-an-interruption). For note text and drafts, see [editor recovery](BUILD.md#recover-an-interrupted-edit).

## Find the right copy

| What you see | What to do |
|---|---|
| An entry marked `available` | Open it with `attachment open NOTE NUMBER`. A managed file opens as a private copy. An external link opens the original. |
| A managed entry marked `trashed` | Run `attachment restore NOTE SHA256`. This returns the verified file to live storage and keeps the existing entry, including its name, title and description. |
| A detached entry is gone | Run `attachment trash` to see recoverable digests. Use `attachment restore NOTE SHA256 --name 'Копия.pdf'` to add a new entry to the selected note. To recover the original metadata, review the detach revision instead. |
| A managed entry marked `missing` | Look for a backup or an identical source. Importing matching bytes can repair the existing reference. Different bytes have a different digest. |
| An entry marked `unavailable` | Check permissions and run `doctor` for managed data. Preserve damaged or duplicate copies for comparison. An external drive may need to be reconnected. |
| A note is in Trash | Use [note restore](BUILD.md#move-notes-to-trash-restore-or-purge) first. It restores the Markdown and note ID. Follow the individual file recovery instructions for any objects still in Trash. |

Use the full 64-character lowercase digest from `attachment list NOTE --json`, `attachment trash` or the note header. The terminal **Attachments** menu offers a **Restore** row for a recoverable entry. To recover a detached file, open the destination note, choose **Attachments → File Trash**, choose the digest and select **Restore to this note**. Supply a basename if the note has no matching record. Returning an object to live storage makes it available to every existing reference to that digest.

## What moves and what stays

- `attachment detach NOTE NUMBER` removes one entry and prints its revision ID. Numbers start at one. Use `--expect NOTE_SHA256` with the `note_sha256` from the last JSON listing to reject a stale selection. In the terminal choose **Detach** and review the consequence before confirming.
- One managed copy lives at `files/<sha256>` while shared. References in templates count. Different names or labels on one note may share bytes. Removing one entry preserves all others. Detaching the final active reference or moving its note to Trash moves the object to `trash/files/<sha256>` in the same transaction. The note move preview lists these digests under `move_to_trash`.
- Importing the same bytes from another path compares the staged bytes with the existing object. A matching Trash object returns to live storage. An exact repeat can recover an existing entry without editing Markdown. A mismatch stops the import.
- Detaching an external link removes only its record. Note removal, history operations, rebuild and managed file purge never follow or modify the external target. Explicit listing checks its availability.
- `attachment trash` reports distinct active notes, trashed notes and retained revision groups per digest. Each group counts once even if both images or several members reference the file. Counts come from the current library files. Index rebuild preserves them. Direct edits outside Mnemode can strand objects. Rebuilding never moves or collects them.

## Undo, expiry and permanent removal

Use `history preview OP` and `history show OP NOTE --before` to check the original note. `history undo OP` reverses an unchanged saved group. After reviewing intervening edits use `history restore OP --before --expect TOKEN` when compatible. Reinstating a managed reference verifies its bytes and brings a recoverable copy back with the new revision. Reversing the last import can move the file to Trash again.

Both images of every retained revision protect managed bytes, even after the note is permanently removed. The [revision limit](BUILD.md#inspect-and-restore-revisions) defaults to 20 distinct saves per note. A lower limit can expire entire groups across the library on the next save. A later increase cannot bring them back. Expiry releases the group's protection and leaves the file in place. File Trash is emptied manually, one digest at a time. `trash purge --all` covers notes only.

**Permanent removal can leave a restored Trash note with a missing file.** Inspect the affected note IDs, incoming references, revision IDs and managed files before continuing. To cancel, stop at a preview or press Esc in the terminal.

1. Run `attachment preview purge SHA256`. If `blocked` reports active notes, restore the file or detach the references deliberately. If retained revisions protect it, keep the file or inspect each operation separately.
2. Run `attachment preview expire OP` for one listed operation. Expiry removes undo and restore for **every note in the group**, including other managed files' history and any companion changes. Review both sides with `history show`. To proceed, use `attachment expire OP --expect TOKEN --confirm --backup NEW_DIRECTORY`. This expires just the selected group. Recheck the file preview after each change.
3. When the file preview is unblocked, use its fresh `expected` token with `attachment purge SHA256 --expect TOKEN --confirm --backup NEW_DIRECTORY`. The library rechecks the preview under the write lock. Purge permanently removes that managed object. Other notes' links and external files stay intact.

The terminal offers **Review permanent removal** in **File Trash**. A blocked file lists the operations available for expiry review. For each destructive action, type the full displayed ID to confirm. A stale preview requires another review.

The optional backup destination must be a new directory outside the library. It receives `preview.json` and either the verified file named by digest or the revision manifest and images under `revision/`. A revision backup contains the saved note and companion images. Save the managed file separately before purging it. These limited copies may contain private information. They do not provide a complete library backup or secure erasure of other copies.

## Restart after an interruption

Run `doctor` for a read-only check, then `list` to recover under the library lock. Reopen twice and check the affected note, `attachment list NOTE`, `attachment trash` and `history list` before retrying. An interrupted purge may already have committed.

A [prepared plan](../decisions/FORMAT.md#publication-and-recovery) with no commit marker selects the previous state. A matching marker selects the saved state. Recovery checks the managed plan checksum, canonical paths and every participating object before changing a note. Purge retains the file in the transaction directory until the marker is durable. A stopped expiry can leave a retired group under `.mnemode/<operation>.expired`.

If recovery stops, stop all writers and preserve the entire directory, including hidden files. Resolve disk space or permissions first. Compare checksums on a separate copy. Preserve either side if a digest is missing, duplicated or changed. Never delete a journal or replace a competing version to clear an error. See the [write recovery guide](BUILD.md#recover-an-interrupted-library-write).
