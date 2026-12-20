# Task 02 · Durable format v1

**Decided for design · 15 December 2026 · Supersedes nothing.** This is the on-disk contract for the [Rust design](STACK.md#owner-decision). It follows the [architecture](ARCHITECTURE.md) and [roadmap](../Mnemode-roadmap.md) decisions 2–4, 7–26, 30–37, 39, 46–53 and 55–56. The [golden examples](../examples/format-v1/README.md) are data for future implementations.

## Reading a library without Mnemode

Open [library.json](../examples/format-v1/library/library.json). Follow each folder's `parent` to the root, reversing the names to get its display path. Open any Markdown file under `notes/`. The header's `folder` selects a branch and its `id` is the key to search for when following a link. For example, [Study log](../examples/format-v1/library/notes/study-log--t2j7v4p6.md) links to [Monad](../examples/format-v1/library/notes/monad--a7f3k9m2.md) by `a7f3k9m2`. Find `{#b2d8}` there for the section. Read everything after the second delimiter as ordinary Markdown. For a managed attachment, open the matching digest in `files/` as data using its suggested name on a copy.

| Relative to library root | Contents |
|---|---|
| `library.json` | Required portable companion. One schema version governs the collection. |
| `notes/<slug>--<id>.md` | Active notes, including Inbox and template notes. |
| `files/<sha256>` | Immutable managed bytes. |
| `trash/notes/<id>.md`, `trash/files/<sha256>` | Restorable notes with original headers, and detached bytes. |
| `history/<operation>/` | Retained revision groups. |
| `.mnemode/lock`, `.mnemode/transactions/<operation>/` | Stable coordination file and pending recovery material. |

Create the companion, Inbox, Templates folder and empty Inbox note together in a fresh root. Other collections can start absent. Only the private cache is expendable. Avoid physical folder trees that duplicate virtual membership and require renaming many files. One companion keeps empty folders and definitions easy to copy, at the cost of serializing structural edits. A database-only catalog would make index loss destructive.

For a new filename, lowercase the title, keep Unicode letters and digits and replace other runs with a single hyphen. Truncate at a complete character within 80 UTF-8 bytes, trim hyphens and fall back to `note` if empty. Append the ID as shown. Keep the filename on title or folder changes.

Discover regular `.md` files recursively inside `notes/`, including externally renamed files. The header wins over filename hints. Warn on a divergent suffix and rescan by ID. Never infer a virtual move from directories. Require absent destinations. On an unrelated filename conflict, try numeric suffixes on the slug. Reject unsafe paths, symlink traversal, ambiguous file aliases and escapes from each root. Report unexpected files without adopting or deleting them.

## Identities and names

- `library_id`, operation and session IDs are 32 lowercase hex digits from 16 random bytes. An ordinary restore preserves library identity. Isolate separate local copies even with the same ID.
- A full note ID is exactly eight ASCII characters matching `[a-z][a-z0-9]{7}` with at least one digit. This leaves eight-letter words available for topics. Folder and saved-search IDs use the same shape in separate namespaces. A heading anchor is exactly four ASCII characters matching `[a-z][a-z0-9]{3}`, local to its note. All are case-sensitive.
- Draw uniformly from the appropriate alphabet with system randomness, rejecting invalid or taken candidates. Check again under the library lock against disk and the entire plan. Reserve active, template, trashed, retired and pending identities, retained history and dangling targets, including referenced but absent anchors in their destination. For a genuine restore or undo verify lineage before reclaiming an ID. Retry collisions, fail safely on exhaustion or unavailable randomness. Never truncate a longer identity to manufacture a valid one.
- Store only full IDs. CLI ID lookup accepts a nonempty leading substring in the requested namespace. With zero matches report missing, with multiple matches list full candidates and paths and refuse to choose. A full ID never falls through to title lookup. Duplicate physical claimants are a conflict even for an exact match.
- Compare names by trimming Unicode whitespace, NFC, full default Unicode case folding, then NFC again. Preserve authored spelling and bytes. Reject empty keys and line breaks in names. Use this key for titles per home, folder names per parent, tags per library and named searches per library. Allow identical titles across homes and non-unique aliases. Show paths and request a choice for ambiguous aliases. Escape literal slash and backslash in displayed paths with backslash. Compare path components, so `Art` excludes `Articles`.

## Companion

Use UTF-8 JSON with unique member names. All fields below are required except where marked optional. Empty arrays and objects are valid. Unknown members have the same preservation rule as unknown YAML. A new required interpretation needs a new format number.

| Member | v1 value |
|---|---|
| `format`, `library_id` | Integer `1` and the permanent library ID. |
| `folders` | Array of objects with unique `id`, `parent` (folder ID or JSON null for root level), `name`, optional `overview` and optional `default_template` (note IDs). Every parent chain terminates at null. |
| `inbox_folder`, `templates_folder`, `inbox_note` | Two distinct root folder IDs and the capture document ID. Initialize as Inbox, Templates and Inbox in Inbox. Validate these roles by identity. Require a valid replacement before removing a required role. |
| `capture_note` | Optional ordinary active note ID for quick capture. Defaults to `inbox_note`. |
| `template_destinations` | Optional object keyed by template note ID, with an ordinary destination folder ID as each value. Used when explicitly selecting that template. |
| `property_types` | Object keyed by exact property name with the type strings below. |
| `searches` | Array of objects with permanent `id`, `name` and verbatim `query`. Evaluate on demand with the shared query rules and configured time zone. |
| `bookmarks` | Ordered unique note IDs. Show unavailable targets explicitly. |
| `retired_notes` | Unique note IDs permanently withdrawn from allocation, including purges. Contains no note text. |

Each active note has exactly one existing home. An overview must be a regular note directly in that folder. Clearing the role leaves the note intact. If it leaves the folder, clear the role in the same transaction. On a folder-local title collision offer rename, explicit merge or cancel. Promotion creates a child folder, moves the note and sets the overview, keeping ID, creation time, tags and references.

Preview a branch rename or move, check sibling uniqueness and reject cycles. Change the folder record alone for an ordinary rename. Show affected path-based saved filters and offer an explicit previewed query edit. Never silently reinterpret or rewrite the stored text. Recheck template classification and defaults when crossing the Templates boundary. Refile children or cancel before removing a populated folder.

Templates are ordinary notes anywhere below or directly in the Templates folder. A default must point there and applies to creation in that folder. Copy authored metadata when saving or instantiating a template, allocate a fresh ID and dates, and validate the chosen home and title. An explicit destination folder takes precedence over a selected template's configured destination. An ordinary folder default uses its own folder as the destination. Allow a blank override. Substitute literal `{{title}}`, `{{date}}`, `{{time}}`, `{{datetime}}`, `{{folder}}`, `{{clipboard}}` and `{{cursor}}` once in template body text. The first cursor token marks a position and all cursor tokens emit no text. Read clipboard only on explicit invocation requesting it. Never evaluate substitutions or content as commands.

Quick capture appends a blank-line-separated timestamp heading such as `## 2026-12-15T09:00:00Z` and the supplied text to the configured note, defaulting to `inbox_note`. Task capture writes a marked list item in Inbox. A configured quick capture note or template destination may become unavailable after an external edit, a move or removal. The capture fails without retargeting by name. The configuration can be updated or cleared, and for a template instance an explicit folder can override a missing destination.

## Note envelope and editing

UTF-8 Markdown. New files use LF without BOM. Accept an initial UTF-8 BOM and LF or CRLF. Start with a line exactly `---` and close on the next such line at column zero. The closing line's terminator belongs to the header. Everything after it, including blank lines and any final newline, belongs to the body, which may be zero bytes. Use half-open byte ranges in the original file. Never normalize a body for storage.

Use one YAML mapping with unique string keys, ordinary nested mappings, sequences and scalars. New writers quote ambiguous strings, dates and timestamps with JSON-style double quotes. Read plain names and IDs as strings. Use decimal numbers and literal `true` or `false` for their declared types. No implicit date conversion, object construction, directives, merges, alias expansion or custom tag evaluation. Preserve unsupported syntax for inspection. If parsing or patch boundaries are uncertain, refuse the write and identify the file and range.

| Key | Meaning |
|---|---|
| `id`, `title`, `folder` | Required permanent note ID, display title and folder ID. |
| `created`, `modified` | Required quoted RFC 3339 timestamps with offset. Write UTC with Z. Keep creation time on edits and moves. Stamp actual note changes, never reads, index rebuilds or no-ops. Compare raw SHA-256 digests for conflicts. |
| `aliases`, `tags`, `description` | Optional string arrays and optional authored string respectively. Tags are flat and unique by comparison key. Body hashtags are text. |
| `properties` | Optional mapping of library-defined names to typed values. |
| `related` | Optional ordered unique full note IDs. Each direction is independently authored. |
| `references` | Optional array of objects with `url`, `title` and optional `comment` strings. External URLs are inert. |
| `attachments` | Optional array of managed or external objects described below. |

Absent collections mean empty. Types are `text` (string), `number` (finite decimal), `boolean`, `date` (quoted valid YYYY-MM-DD), `datetime` (as above), `url` (absolute URL string), `note` (full ID) or `list<T>` for one scalar type T, including empty lists. Reject wrong typed edits at the offending field. Preserve undeclared values as opaque, report missing definitions and omit their typed interpretation. Related entries and note properties, including list elements, contribute backlinks. Offer reciprocal adds and removals as explicit grouped edits per decisions 23–25. Never remove inline text as a side effect.

Retain the original bytes. Patch only proven changed spans, including necessary separators, automatic label refreshes and `modified`. Reparse and check identity, intended changes and untouched slices before committing. Keep ordering, comments, unknown nested keys, quoting, block styles, whitespace and line endings elsewhere byte-for-byte. A no-op returns the entire input unchanged. Require an explicit resolution for an edit that would discard unknown data. Never round-trip the whole file through a value serializer.

## Internal links and anchors

Parse the original source in Markdown text, skipping front matter, literal HTML, code blocks, inline code and escaped openers. Tokens fit on one line. An unescaped `[[` opens and an unescaped `]]` closes. Backslash quotes the next `\`, `[`, `]`, `#`, `:`, `|` or `?`. Recognize delimiters before decoding escapes, once. For example `[[a7f3k9m2|a\|b\]c]]` displays fixed `a|b]c`. Write reserved characters in text escaped. Treat labels as plain text. Empty labels, invalid anchor syntax, nested openers or incomplete tokens stay literal with diagnostics. Never repair by guessing.

```text
link      = "[[" ( target [ (":" / "|") label ] / "?" topic / topic ) "]]"
target    = full-note-id [ "#" local-anchor ]
```

A leading unescaped `?` forces a topic, even `[[?a7f3k9m2]]`. Otherwise an entire full ID or a full ID followed by an unescaped separator selects the target grammar even when absent. Other nonempty text without unescaped reserved delimiters is a topic, including `[[Category theory]]`. Escape delimiters in topics such as `[[C\#]]`. Prefix lookup never runs inside notes.

- `[[a7f3k9m2:Monad]]` displays the live title or the saved fallback. With an anchor use the current heading text without the anchor. Refresh colon labels only on a referring save or confirmed bulk refresh, and only for resolved targets.
- `[[a7f3k9m2|monadic computation]]` always displays the fixed wording. `[[a7f3k9m2]]` uses the live title or the target token. Show status separately. Normal editing hides resolved IDs, raw mode exposes source.
- Resolve ID first, then anchor. Distinguish active, in Trash, broken (absent ID or missing anchor) and conflicted (duplicate or unreadable target). Never bind a broken ID by name. Only an explicit conversion makes it a topic.
- Topics stay unresolved even if a title matches. Group by comparison key in Missing notes, rank by occurrence count, retain distinct sources, excerpts and offsets. Show first/last mention times only with reliable evidence. Offer create or choose on follow, preview matching occurrences, disambiguate by path and bind only those chosen. No placeholder file. Bare prose matches are suggestions only.
- On first incoming section link append a space and `{#b2d8}` with a fresh local ID at the end of heading text, before optional closing hashes or a Setext underline. Commit anchor and link together. Only an unescaped terminal marker separated by whitespace counts. Duplicate headings are legal. Duplicate local IDs block ambiguous edits. Keep anchors on rename and reorder.
- Move the heading through the byte before the next heading of equal or shallower depth, or EOF. Relevel descendants together or refuse unrepresentable depths. Map each old (note, anchor) to its new pair, keeping free anchors and replacing conflicts. Scan all current referrers including self-links, moved text, templates and restorable Trash, even if excluded from search. Patch only bound targets, preserve label mode and leave unrelated links alone. Include any requested source link and history in one reversible change. Keep historical snapshots immutable. On merge, also map whole-note references, properties, related entries and companion roles after resolving field conflicts. Never proceed on incomplete reference coverage.

Task 13 uses the complete source digest with each selected byte range. The first section link publishes its anchor and source together using the existing revision group. Automatic fallback edits reparse the proposed Markdown and retain the saved fallback if its replacement would alter native link interpretation in context. The disposable index uses schema 3 for reference context and prose ranges. Format v1 and its golden examples still apply.

## Task source

Use parsed Markdown list items and headings. A leading checkbox followed by the separate uppercase word `TODO` marks a standalone task. `- [ ] TODO Read` is open, `- [x] TODO Read` is complete (accept X too). Toggle only the box. Other checkboxes stay local. An initial uppercase word `TODO` or `DONE` in a heading marks the entire section. Toggle only the keyword. Require whitespace or end of text after a marker. Code examples are literal.

Each explicit task counts once. Assign checklist steps to their nearest task and count immediate explicit children separately. Offer parent completion only after all steps and subordinate tasks finish. Warn before early completion and leave children untouched. Progress, percentages, task rows and source positions are projections.

Task 27 keeps marker ranges, labels and source line numbers in disposable index schema 5. A task action checks the full note ID, full-file digest and parsed marker start in an ordinary note. Completion changes only the checkbox state character or the heading keyword in the body and uses normal revision publication.

Task 28 adds derived checklist and immediate subtask counts to disposable index schema 6. Guided state edits can also target a local checkbox. Completion offers use the newly saved source digest and byte, and a confirmed early completion changes only the selected marker.

## Attachments, Trash and private state

A managed entry has `kind: managed`, `sha256` (64 lowercase hex digits over the exact bytes) and `name` (suggested basename only). An external entry has `kind: external` and `path` (literal UTF-8 absolute path). Both allow optional string `title` and `description`. Never use display names as trusted paths. External paths may disclose personal information. Never expand, copy, delete or launch external targets on open, import or rebuild. Report inaccessible paths when checked explicitly.

Copy managed imports to staging, verify digest and compare actual bytes before reusing a digest, including a copy already in Trash. Stop on mismatch. Count references in active notes including templates. Keep a single live copy while referenced. Last detach or removal moves bytes to Trash in the same transaction. Re-import of identical bytes can move that copy back. Verify the digest again before restoring. A trashed attachment can be restored individually to a selected note. A restored note with bytes still in Trash shows a recoverable missing attachment and the individual restore action. No automatic combined restore.

Task 29 keeps these format-v1 attachment records and adds their filename, title, description and kind to disposable index schema 7. The authored order is the list order. Managed bytes use the existing digest path. [Task 30](../docs/RECOVERY.md) verifies any matching Trash object and moves it back during re-import. Duplicate live and Trash objects require comparison before a move.

Before trashing a note, show distinct incoming sources, attachment impact and affected roles. Move the file intact, clear its overview and retain incoming IDs. Restore with its ID to the original home where valid. Offer rename, another destination or cancel on title conflict or missing home. Never overwrite another claimant. Permanent deletion requires preview, warning, backup offer and confirmation. Reserve the purged ID in `retired_notes`, keep references broken and disclose any retained history. Manual emptying is the default. Block purging bytes needed by live notes, retained revisions or pending recovery. Require explicit expiry of affected history first. Never collect files on the strength of incomplete scans.

Keep private data outside the library. Use a user-only local registry mapping each canonical root and library ID to a distinct random 32-hex local key. Use separate directories for durable state and cache keyed by that key. The example [private directory](../examples/format-v1/private/settings.json) represents one durable scope.

- `settings.json` contains `format: 1`, `library_id` and optional validated overrides. Task 21 reads `profile`, `color`, `tabs`, `revision_limit`, `navigation_keys` and `editor_keys`. Other fields are reserved for future use. Use versioned JSON for local recents, query and navigation history too. The trusted user file under XDG config uses the same format without a library ID and may specify the external editor program and argument array. Imported settings confer no trust. See [settings paths and precedence](../docs/BUILD.md#preferences-and-keyboard-profiles).
- `discovery.json` contains `format: 1`, `library_id`, most recent note opens with counts, latest note selections by normalized switcher query and recently executed search text. The arrays are newest first and bounded. Updates use a private scope lock and a synced staged replacement. The registry scope keeps history private to this local copy. The durable `searches` and `bookmarks` arrays remain in the portable companion.
- `scratch.md` is persistent UTF-8 text with no note envelope or ID. Keep undo for clear. Convert by committing a fresh regular note first, then clearing only the matching Scratch version. A synced private `scratch-conversion.json` records format 1, the planned note ID and title, and the Scratch SHA-256 before note publication. On an explicit retry, compare the recorded identity and body before clearing Scratch or reusing the planned ID. `terminal-tabs` stores the optional tab bar preference as a private `yes` or `no` line.
- `drafts/<session>/<id>/` holds `base.md`, `proposed.md` and `draft.json` with format, library ID, session, note ID and both digests. External-edit handoffs use `external-edits/<session>/` with the complete `base.md` and an editable `Note body.md`. Stage and sync private writes with base checks. Recover after store recovery, compare with current bytes, keep both on uncertainty and never silently replay.
- Task 14 stores the two recalled reciprocal choices in `related-add` and `related-remove` under the same private scope. Each holds a single `yes` or `no` line. The preference is written separately after a successful note operation and is outside revision history.
- Only the cache scope contains `index.sqlite` and its sidecars. No knowledge, preferences or recovery inputs may depend on them. Task 10 publishes the database at `mnemode/indexes/<key>/current/index.sqlite` under the trusted cache root. A rebuild publishes the complete cache directory so that SQLite sidecars stay with their own database. The cache schema can change independently of format v1.

## Publication and recovery

Use the [store protocol](ARCHITECTURE.md#transaction-and-restart-rules) for all shared writes. The lock stays in place. Use synchronized exclusive recovery before serving ordinary reads if a journal is pending. Read-only diagnostics report it without modifying anything.

1. Recheck exact base bytes, absent paths, dependencies and choices under the lock. A stale save stops for comparison. Stage beside destinations under reserved names such as `.mn-<operation>-<ordinal>.new` and retain displaced files in sibling `.old` slots. Refuse publication if actual displaced versions cannot be retained.
2. In the operation's transaction directory store immutable byte images under `objects/<sha256>`. Publish `prepared.json` after syncing inputs. It contains `format`, `library_id`, `operation` and an ordered `changes` array. Each entry has a unique safe root-relative `path`, `before` and `after` (digest or null for absence). Zero-based array index gives the slot ordinal. Include history writes. Validate path scope, journal identity, digests and complete recovery inputs. A corrupt or incomplete plan cannot authorize writes.
3. Publish and verify the full set, sync files and directories, then durably publish `committed` containing the prepared file's SHA-256 plus LF. A valid prepared plan with no marker selects before, a matching marker selects after. Skip matches, restore verified opposite states only. Check every slot first. Unexpected absence, third versions, damaged markers or unsupported schemas stop recovery. Retain all versions and report paths. Disk full or permission failure requires space or access restored before retry. Verify and sync the selected set before retiring the journal. Restart twice yields the same set. Keep uncertain displaced or unclaimed material for inspection.
4. For retained groups use `history/<operation>/revision.json` with the same plan fields, UTC `saved` timestamp and affected note IDs in `notes`. Include only content changes, never recursive history. Retain note and companion images by digest in the group's `objects/`. Managed digests in the plan or retained notes pin the single copy in live storage or Trash. Coalesce rapid autosaves after commit. Default to 20 distinct revisions per note, retaining whole groups while needed by any member. Preview and restore or undo as a new checked group. Resolve intervening changes before applying any inverse.

Task 15 uses a `lifecycle` field in a pending journal. Its values are `trash`, `restore` and `purge`. Trash and restore each pair one removal with one creation. Trash uses identical Markdown bytes. Restore can change the title, home and modification time. The companion clears affected overview and default-template roles on Trash, and appends the purged IDs to `retired_notes` on purge. Each removal retains its inode in a sibling slot through classification and marker sync. After the marker is durable, recovery can finish reclaiming the checked slot with the immutable images still in the journal. Lifecycle operations use Trash as their recovery surface. Retained edit revisions remain readable, and the journal covers crashes during all three operations. An older reader must refuse a pending lifecycle journal whose removal entries it cannot validate.

Task 25 extends [revision groups for transfers](REVISIONS.md#task-25--exact-transfer-inverses). A transfer can include in-place edits to canonical Trash referrers and the checked withdrawal of one previously extracted note. A reversal restores the exact reviewed sources and records its own save time. Older clients that cannot validate this revision encoding must preserve it and use a compatible reader. The library version, Markdown syntax and portable companion schema stay unchanged. [Task 26](REVISIONS.md#task-26--reversible-merge-and-demotion) adds a canonical active-to-Trash path pair for a merge source and its inverse. Both paths carry the same stored image.

Task 30 appends managed changes after authored and history entries in a prepared plan. A move pairs removal from `files/<sha256>` with creation at `trash/files/<sha256>` or the reverse. Both entries use that digest. The single immutable object serves as its own recovery image. A managed plan also has `managed.sha256` beside `prepared.json`, containing the plan checksum and LF. This checks completeness before commit. Only `committed` selects the saved side. A file-only restore has one pair. A file-only purge has one Trash removal and retains the verified object under its digest in the transaction directory until commit. Older clients that cannot validate these plans must stop. The library version and permanent revision encoding stay unchanged. See [attachment recovery](../docs/RECOVERY.md).

Task 31 adds a managed installation to the pending plan for a group of new notes. Its one change has `path: files/<sha256>`, an absent before image and the digest as its after image. That key must be pinned by the new note images. Before publication the verified inode lives at `<transaction>/<sha256>`. Move it without replacement and classify both locations before replay. Rollback moves it back into the journal and reclaims it only after journal retirement. Existing managed objects reuse the ordinary live or Trash rules. The same `managed.sha256` and `committed` checks apply. Earlier readers must refuse a pending installation they cannot validate.

## Compatibility and interchange

| Input seen by a v1 reader | Action |
|---|---|
| Valid format 1 | Read and patch supported spans. Preserve optional extensions, report any unrecognized semantics. |
| Missing companion or unversioned Markdown | Never initialize over it. Inspect as raw files. Offer explicit import or recovery of the missing companion. |
| Malformed data, conflicting names or duplicate IDs | Isolate affected paths, mark coverage incomplete, keep unrelated valid notes discoverable. Block changes relying on uncertain identities or references. |
| Unknown library version, required type or recovery encoding | Report observed and supported versions. Allow raw inspection and copying only. No ordinary open, replay, rewrite, migration by guess or cache publication. Use a compatible reader. |
| Incompatible private state or backup | Preserve unsupported state and report it. Refuse incompatible restore before writing the destination. |
| Missing, stale or incompatible index only | Rebuild offline from validated sources. No library migration. |

**Import and transfer.** Preview in two passes. Cancellation leaves both sides untouched. Never connect libraries live.

1. Inventory source paths, metadata, assets, duplicates and destination conflicts. Use declared membership when mappable, otherwise source directories. Preserve unsupported text literally and report it. Do not follow paths outside the source root without explicit choice. Preserve valid free IDs. Allocate fresh ones for incoming collisions, never for existing residents. Key the map by source library and identity, requiring path-specific choices for duplicate sources. Recheck likely duplicates on re-import.
2. Translate internal links, anchors, typed references, related IDs, folder roles and selected companion references through that map. Preserve native topics. Resolve unambiguous ordinary imported wiki titles only with the previewed import policy. For omitted targets reserve a fresh dangling ID if the old ID could bind locally, report the mapping and keep the link broken unless explicitly matched. For example, transferring Study alone into a library with an unrelated `a7f3k9m2` requires one shared replacement ID for all three occurrences. Preserve the anchor, fixed wording and fallback text.

**Ordinary Markdown sources.** Task 31 persists `import_fingerprint` as an opaque SHA-256 string over the root-relative source path, a NUL and the original source checksum. A matching fingerprint in an active or trashed note discloses a duplicate. This check is independent of the index and remains available after editing the imported body. The new note records its own timestamps. `imported_front_matter` stores the complete original front matter as an inert quoted string, including delimiters, unsupported fields and original line endings. Portable manifests and native companion or role remapping follow in Task 32.

**Export.** Original mode copies selected Markdown bytes with identity and mapping information. Portable mode projects folders to safe directories, renders resolvable links relative to the output, preserves fixed text and anchor destinations and includes referenced managed files. Report changed names, unresolved or excluded targets, external dependencies and unsupported constructs. Never overwrite unrelated files. Exclude private state, history and Trash.

**Backup.** Take a consistent recovered snapshot. A self-contained backup has `manifest.json` with integer `backup_format: 1`, library format and ID, a unique relative path, byte length and SHA-256 for every payload file, a private-state inventory and external dependencies. Include the companion, notes, managed files, Trash, retained history and explicitly disclosed private data including Scratch. Warn about sensitive text. Exclude cache, transient coordination, credentials and external file contents. Verify versions, safe paths, completeness, lengths and hashes before restoring to a fresh root and isolated private scope. Compare counts, identities, edges and attachment digests after reconstruction.

**Upgrade and rollback example.** Suppose v2 splits `searches` into `searches.json`. This is a migration exercise only. Quiesce writers, finish recovery, preview and offer a verified v1 backup. Work in a fresh copy. Move the array with all IDs, queries and unknown members intact, validate both companion files and publish version 2 last in staging. Keep historical v1 images readable by their original schema or refuse migration. Rebuild and compare the saved search results, note hashes, links, history, Trash and managed digests before switching roots. On interruption discard or isolate the staging copy and reopen unchanged v1. After switching, freeze and preserve any new v2 work, select the untouched v1 root or restore the verified backup to a fresh location, reopen with v1 and repeat comparisons. Later edits need explicit compatible transfer. Never just decrement a version number.

## Reconstruction after index loss

1. On a disposable copy record durable hashes and set aside only its cache while clients are closed. Ordinary open checks version and completes pending recovery first. Start a fresh projection with the library identity and cache schema.
2. Read the companion and enumerate active and trashed files from disk. Validate IDs, membership, names, roles, anchors, property definitions and managed hashes. Track templates, Trash and retained pins separately. Report malformed files, conflicts and missing dependencies with paths. Do not repair them during rebuild.
3. Parse source ranges, then join references against the complete identity map. Derive search text, headings, tags, aliases, typed values, tasks, counts, backlinks, missing topics, broken links and attachment usage. Compute fallback previews from meaningful prose, initially 200 characters. Keep saved queries and bookmarks from the companion. Exclude templates, Trash, revisions and Scratch from ordinary results, task totals and ordinary backlink sources.
4. Recheck the file inventory and digests before publishing. Retry changed inputs, mark incomplete results visibly and keep the previous view on cancellation. Reconcile additions, renames, edits and removals incrementally thereafter. Rescan after missed events. Never write projection data or refreshed labels into source. Compare durable hashes and the [expected results](../examples/format-v1/README.md) again.

## Acceptance traces and limits

Use independent copies of the golden library.

1. **Move.** Rename Programming to Languages. Only the folder name changes in the companion. Monad displays under Languages/Haskell. Move Monad to Empty by changing its `folder` to `f4e5m6p7` and `modified`, clearing the Haskell overview in the same group. Its path on disk, creation time, ID and Study links stay unchanged. A colliding title requires rename, explicit merge or cancel.
2. **Duplicate ID.** Add a second copy of Monad under another filename. Both claim `a7f3k9m2`. List both paths, refuse lookup by that ID and mark Study's three references conflicted. Keep Study readable. After comparison the user may remove the accidental copy or give it a fresh ID with reviewed references. Recheck the overview and rebuild.
3. **Stale label.** Rename Monad to Monads in context. Only the target note changes. Study still stores `[[a7f3k9m2:Monad]]`, renders the new title and keeps “monadic computation”. On a subsequent Study save refresh the colon fallback to `Monads in context`. Rename the heading in place and apply the same rule to its section label. Trash and restore retain the ID. Purge leaves three broken occurrences and only Category theory in Missing notes.
4. **Transfer.** In the [refile case](../examples/format-v1/README.md#heading-transfer), Workshop already has `b2d8`. Move Monad laws to `w1r2k3p4#c3e9`. Change Study's section target and Workshop's fixed-label target together, preserving its original self-link. Undo restores all three original bodies and links. Before commit recover the old set, after commit the new one.
5. **Unknown metadata.** Compare Monad before and after transfer. The whole `x-reader` block, including the comment, quoted code and multiline Cyrillic, survives unchanged. Companion edits likewise preserve `x-example`. If an edit cannot keep these slices intact, stop before publication.

These are design expectations. Tasks 04 and 09 must prove byte preservation and source mapping. Tasks 07–08 must test concurrent displacement and repeated crash recovery. Tasks 10, 25 and 33 must demonstrate rebuild, grouped remapping and verified restore on real implementations.
