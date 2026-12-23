# Observable product checks

Use a fresh throwaway library per scenario. The examples describe expected behavior. Convert them to tests in the chosen stack and record the actual commands and observed output. Keep the original seed files unchanged.

| ID | Exercise | Expected evidence |
|---|---|---|
| W1 · First useful slice | Create a library, pipe two lines including Cyrillic into capture, open Inbox, find a word, edit it, save, exit and show the note from CLI. | Same ID before and after restart, one timestamped capture, matching UTF-8 bytes and no GUI requirement. |
| W2 · Reference integrity | Use the sample notes. Rename Monad, then rename a heading. Follow a dynamic link, a fixed label and the section reference. Trash, restore, then permanently remove the target in a disposable copy. | A rename initially changes one target file. Links survive restores. The purged ID goes to Broken links and Category theory stays in Missing notes. |
| W3 · Searching | Add another note called Monad in a different folder. Try an alias shared by both, a fuzzy query, an exact ID, a path filter, quoted text and a saved query. | Candidate paths distinguish the two. Exact matches win. A saved query reflects edits. Results link to the right passage. |
| W4 · Capture variants | Capture text from stdin, create a note, capture a task, append to a named note, and instantiate a template twice. | New instances have distinct IDs. Editing the template changes neither. An ambiguous append cannot write. Only the marked task appears globally. |
| W5 · Moving information | Refile Monad laws into another note with its own local b2d8 anchor. Extract it as a new document and promote it to folder overview. Undo each step. | Each reference still reaches the intended passage. No duplicate anchor in a document. Original ID retained on promotion. Undo restores content and references. |
| W6 · Tasks | Use the example with one open heading, two checklist steps and one child task. Complete steps first, then the child. Decline the parent prompt. Repeat in reverse and close the parent early. | Two explicit tasks initially. Local checkboxes stay local. No early prompt. Decline leaves the parent open. Completing early requires a warning and leaves the child unchanged. |
| W7 · Shared files | Import the same bytes from two paths into two notes. Add a link to the external source. Remove managed references in order. | One managed copy while active. Last detach moves it to Trash. Restore is possible. Original external bytes stay unchanged. |
| W8 · Import and export | Import a nested Markdown folder twice. Include an unknown property, Unicode filename, ambiguous link and unavailable asset. Export a subtree in portable mode. | Preview reports conflicts and missing assets. Source stays intact. Portable files retain meaningful labels and resolvable local links. |
| W9 · Recovery | Back up the library, restore to a fresh folder and remove only the derived index in the copy. Rebuild. Try a corrupted backup separately. | Matching durable file digests, counts, saved searches and reference targets. Corruption is detected before replacement. |
| W10 · Terminal | Use only the keyboard at 80×24 and 120×40. Try each profile, resize a popup, switch between note and Scratch, issue a CLI query with piped output, then run with clipboard unavailable. | Visible focus, recovered cursor, no leaks from another library, plain machine output and actionable fallback. |
| W11 · Concurrent access | Open the same note in two processes, dirty both, save both and interrupt a multi-file edit. Restart twice. | Both users’ changes remain recoverable. No partial cross-file changes after recovery. No duplicate replay. |
| W12 · Scale | Use fixed-seed synthetic libraries at 1k and 10k notes. Vary text length and language, include repeated titles across folders, tags, anchors, 5 links per note and one long document. | Report cold start, time to first usable result, warm p50/p95 over at least 100 queries after warm-up, rebuild time, peak memory, cancellation and environment. Compare with #59. Label any 100k trial separately. |

W8 is split across Tasks [31](../tasks/31.md) and [32](../tasks/32.md). Verify the import preview, source integrity, selection, duplicates, cancellation and recovery in 31. Verify portable output and transfer in 32.

Run the [W10 terminal and CLI checks](COMMANDS.md#verify-w10) for Task [34](../tasks/34.md).

Use the [quality audit](QUALITY.md) to reproduce W11 and W12 for Task [35](../tasks/35.md), including two restarts, storage faults and the comparison with decision 59.

Do not report a planned scenario as passed. For a limitation, record what was tested, what remains unverified, who can resolve it and the exact next step.
