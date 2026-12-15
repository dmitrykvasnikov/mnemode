# Format v1 golden examples

Use disposable copies. The [format record](../../decisions/FORMAT.md) defines how to read these files. Verify fixture integrity from this directory with `sha256sum -c SHA256SUMS`. The checksums cover inputs and expected output files. This directory is separate from the backup format.

## Baseline

Open only `library/` as the root. The [companion](library/library.json) and Markdown are enough to reconstruct the following results with no index. The adjacent `private/` directory models isolated user state. Leave the external path and URL untouched.

| Check | Expected result |
|---|---|
| Inventory | Five folders, three ordinary notes, one template, one trashed note, one retired ID. No history or pending writes. |
| Organization | Programming/Empty has no notes. Programming/Haskell has [Monad](library/notes/monad--a7f3k9m2.md) as overview, alias Monads and [Reading](library/notes/reading--d1t2p3l4.md) as default template. [Inbox](library/notes/inbox--i1n2b3x4.md) has a zero-byte body. |
| Identity and labels (#19–20) | [Study log](library/notes/study-log--t2j7v4p6.md) is bookmarked. It references Monad three times from one source. In order, display “Monad”, “monadic computation”, “Monad laws”. Prefix `a7f` selects `a7f3k9m2`. |
| Headings and topics (#21–22) | One real heading in Monad, anchored at `b2d8`. Category theory has one occurrence from Study. No broken links. The fenced sample contributes nothing. |
| Tasks (#33–35) | Two open headings in Study, no completed tasks. Review the examples has 1/2 local steps complete and 0/1 immediate child tasks done. Записать выводы is the child. No task rows from the template, [Trash](library/trash/notes/z1o2l3d4.md) or [Scratch](private/scratch.md). |
| Search | The saved query Open reading returns only Study. Only haskell, theory and reading count as tags. The two seed bodies match [Monad](../Monad.md) and [Study](../Study.md) byte for byte after the closing delimiter. |
| Attachments | Two managed references with different names use the [same bytes](library/files/e3ac43b23572483155878923a9eb092f3a7c296d622a84b00cfc57ddee183302). The digest equals the filename. One external dependency is intentionally absent from the fixture. |

## Heading transfer

Make a second copy of the baseline. Add only [Workshop](refile/before/workshop--w1r2k3p4.md) to its `notes/`. The `refile/` directories are overlays, never additional input roots.

- Workshop has two Notes headings. Only the first has anchor `b2d8`. Its self-link and the identical anchor spelling in Monad are independent. Workshop adds a second source for Monad and a fourth occurrence. Its bare link, related entry and typed property all point to Study from one source.
- Workshop adds a trashed link to `z1o2l3d4`, a broken link to retired `r1e2t3d4` and an explicitly unresolved topic named `a7f3k9m2`. The inline example contributes nothing. There are now two Missing topics with one occurrence each.
- The unchecked local item adds no global task. Take notes is open, Pack and Review are complete. Including Study gives three open tasks and two complete, both before and after transfer.
- Append Monad laws at level two to Workshop with one separating blank line and no source link. Use anchor candidate `c3e9` on collision and clock `2026-12-15T09:00:00Z`. Preserve the single blank line before the removed heading in Monad.
- Compare the three changed note files byte for byte against [Monad](refile/after/monad--a7f3k9m2.md), [Study](refile/after/study-log--t2j7v4p6.md) and [Workshop](refile/after/workshop--w1r2k3p4.md). The companion and all other original files stay unchanged. History is outside this comparison.
- Study now links twice to Monad and once to Workshop. Two links reach the moved anchor, including Workshop's fixed “законы | laws”. Its original Notes self-link still reaches `b2d8`. Undo restores the original content and targets.

For the other independent cases, follow the [move, duplicate, stale label and unknown-field traces](../../decisions/FORMAT.md#acceptance-traces-and-limits) on fresh baseline copies.
