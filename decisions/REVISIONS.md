# Task 08 · Revision groups in format v1

**Implemented 15 December 2026.** This clarifies [format v1](FORMAT.md#publication-and-recovery) for active note edits and creation under the [transaction rules](ARCHITECTURE.md#transaction-and-restart-rules). It supersedes no product decision. The [handoff](../sessions/08.md) records verification and limits.

## Publication

A new prepared plan lists the note files in edit order, then `history/<operation>/revision.json` and every `history/<operation>/objects/<sha256>` in digest order. Each history entry is a creation with an absent base. The journal stores all images by digest, including the revision manifest. Notes use individual sibling slots. The complete immutable history directory uses one slot at `revision/` in the journal and one no-replace directory rename to its live name. This keeps incomplete groups out of the history namespace and requires the journal and history to share a filesystem.

Recovery validates both the structure and bytes of the group against the plan, including every note ID and image, before touching any live file. The marker selects the same side for the notes and revision. Rollback moves a published group back into the journal. Ordinary readers take the library lock and recover first. A writer that saved history separately after commit could lose the entire undo record in a crash.

Task 11 adds an optional `library.json` replacement after the note entries and before the history entries. A companion-only group has an empty `notes` array. The companion and notes share the same prepared plan and commit marker. Both companion images must parse as format v1 with the same library ID. Note images may differ in home while retaining the same note ID and creation time. Ordinary opens reread the selected companion after recovering pending work.

## Coalescing and expiry

The manifest records the operation, library ID, format, saved UTC time, ordered note IDs and content changes. It never contains history writes. Two optional fields refine the v1 record for autosaves.

- `autosave: true` identifies an idle save of one existing note.
- `coalesces` names the previous autosave operation when the two saves are consecutive, at most 30 seconds apart with increasing timestamps, and have a matching path and exact connecting source. The interval is an implementation choice. It spans multiple two-second idle saves. Explicit changes remain separate.

Every save commits independently. The journal's before image is always the last disk version. A coalesced revision instead carries the first before image and the newest after image, so undo reverses the burst. The predecessor stays intact until journal retirement. Readers can suppress a superseded group even if cleanup stopped after retirement. The predecessor ID remains in the manifest after expiry and is unnecessary for ordinary restore.

Expiry keeps a whole group while a note needs it among its latest distinct raw source digests or the companion needs it among its latest saves. The companion uses the same configured count as each note. Both sides of retained note revisions pin managed bytes. A moved group is revalidated under its `.expired` name before removal. Cleanup is best effort after commit. A later write retries retention according to its own limit. Backwards time or tied save times can defer expiry. Retained sibling inodes are outside the revision limit because independent processes may still hold them open.

## Current editing boundary

A grouped edit accepts checked snapshots and title or body changes. Metadata edits, including tag rename and merge, use the same journal and revision format. A restore binds confirmation to the local directory, manifest and each current source and path. For a revision that changed metadata, restoration selects the reviewed header once the current metadata matches one of the recorded headers. Title, folder and modification time use their own checks. An intervening metadata change causes a conflict. For a title or body revision, the current header supplies the other fields. Undo requires exact saved sources. Ordinary note creation has no deletion inverse. The transfer rules below cover extracted notes. Task 15 adds [checked lifecycle plans](FORMAT.md#publication-and-recovery) for Trash, restore and purge. Use Trash to recover a moved note. Existing edit revisions stay available for inspection after purge. Attachment moves are covered by Task 30.

## Task 25 · Exact transfer inverses

**Implemented 18 December 2026.** This extends the [format-v1 publication rules](FORMAT.md#publication-and-recovery) for extraction, refile and promotion. Ordinary creation still has no automatic deletion inverse. The [transfer commands](../docs/BUILD.md#extract-promote-and-refile) share one plan for notes, optional companion and immutable history. A revision manifest can carry `transfer` with `unaffected` (a SHA-256 digest) and `withdraw` (a Boolean). An older implementation that cannot validate the manifest must stop and preserve it.

A transfer changes at least one existing active note. It may also replace a referring `trash/notes/<id>.md` in place with the same identity and creation time. Task 25 transfer groups only edit existing Trash paths. Task 26 adds a separately validated relocation. An extraction adds one active path with an absent before image. Its checked undo has `withdraw: true` and precisely one absent after image. The store verifies that the direction, paths and images agree with the manifest and prepared journal. Publication moves the withdrawn file to its retained sibling slot. Recovery before the commit marker puts it back. Recovery after the marker verifies its absence and keeps the slot for possible external writers. This leaves an immutable history image and no extra active or trashed note.

Preview binds the local root, all active and Trash source paths and digests, companion, choices, allocated IDs and proposed effects. Applying rechecks the plan under the library lock. For later undo or restore, each affected path must match the opposite side exactly, including any required absence. The guard covers the other current sources referring to group members through inline links, Related notes or typed properties. It also covers the companion when the group has no companion images. A new referrer, changed role or stale participant requires review. Unrelated note edits can remain. Validate the resulting navigation before publishing.

The inverse restores exact original bytes, including note modification times. This lets undo step backwards through successive transfers without invalidating the preceding group's saved digest. The new group records its own current UTC save time. Retention counts a transfer by operation ID instead of collapsing repeated source digests that belong to different inverse operations. The existing per-note limit and whole-group retention still apply. The history API exposes directional images through `RevisionEntry::original` and `saved`. See [Task 25 evidence](../sessions/25.md).


## Task 26 · Reversible merge and demotion

**Implemented 20 December 2026.** A merge keeps the destination ID and stores the original source at `trash/notes/<id>.md`. The same prepared revision includes destination and referrer edits and any companion changes. The optional `transfer.trash` member names the source ID. The manifest contains opposite creation and removal entries for its active path and canonical Trash path against the same immutable note image. `withdraw` distinguishes the direction. History presents this path pair as one note and keeps both journal entries subject to the same commit marker. Group validation requires the canonical pair and the matching image before recovery can select either side. Readers that cannot validate this revision extension must preserve the library and use a compatible reader.

Undo compares the complete active and Trash images, path roles and live dependency guard. It restores the source at its original path and restores all other participants byte for byte. The inverse records its own group and can be reversed again. Demotion uses the same exact inverse rules with a companion replacement and the moved note versions. It removes the container after rehoming its direct notes and child folders. The demoted overview keeps identity. A template configured to create notes in the removed folder follows the chosen destination. Saved query rewrites remain an explicit choice.

The merge retains destination identity, order of bodies and existing heading anchors. It binds the chosen field sides and overview action to the preview. Conflicting source anchors are allocated within the destination’s reserved anchor set, including dangling references, so older links cannot silently bind new content. Typed references are remapped according to the current field definitions. Undefined properties remain opaque YAML. See the [commands](../docs/BUILD.md#merge-notes-and-demote-folders) and [verification](../sessions/26.md).

## R01 · Exact undo for reference repairs

[Reference repairs](../docs/BUILD.md#repair-a-reference-after-purge) reuse the transfer guard without withdrawal, relocation or companion edits. Metadata repairs and edits to inline links targeting retired IDs record the referring note and any destination receiving a new anchor. The guard checks the companion and other referrers on undo. This restores the original source bytes, including modification times, and dates the inverse separately. There is no format change. Ordinary saves and live reciprocal relationship edits retain their existing history rules.


## R02 · Merge proposed note content

A collision merge for a proposed note uses the same planner as a saved-note merge. The proposed document exists in memory for Markdown and metadata checks. Preview binds the rendered body, template, exact destination, inventory and field choices. Confirmation rebuilds the plan under the write lock. The guarded revision contains the changed destination and any affected library state. Undo restores those versions. Only a merge of saved notes records a source withdrawal to Trash.
