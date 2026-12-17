# Working preview review

**17 December 2026 · Usable offline for capture, editing, search and link repair on Linux.** This review covers the working preview through [Task 23](../tasks/23.md). Use disposable libraries. Full release acceptance is still pending.

## Five-minute demo

Start in the repository root with the [release build](BUILD.md#format-test-and-build-offline) available. Run these blocks in the same Bash session. The subshell keeps the demo paths separate from your usual settings.

**Minute 1 — Create two libraries and pipe a thought.** The first link deliberately points to an absent ID. The second names a future topic.

```sh
bash
demo=$(mktemp -d) || exit 1
export XDG_CONFIG_HOME="$demo/config" XDG_STATE_HOME="$demo/state" XDG_CACHE_HOME="$demo/cache"
binary="${CARGO_TARGET_DIR:-target}/release/mnemode"
preview_a() { "$binary" --library "$demo/A" "$@"; }
preview_b() { "$binary" --library "$demo/B" "$@"; }
preview_a library create
preview_b library create
preview_b capture 'Вторая библиотека'
printf '%s\n' 'Привет мир' '[[a7f3k9m2|Законы]] и [[Категории]]' | preview_a capture
preview_a capture --note --title Монада 'Описание'
```

**Minute 2 — Reopen and search.** Look for one timestamped entry, an Inbox passage in A and empty output in B. Copy the printed B path for the terminal switch.

```sh
preview_a show
preview_a find 'folder:Inbox "Привет мир"'
preview_b find 'folder:Inbox "Привет мир"'
printf '%s\n' "$demo/B" "$demo/A"
preview_a
```

**Minute 3 — Repair one occurrence.** From Home press F1, type `Broken links` and press Enter. Open **Broken · Законы** and select **Choose replacement target**. Type `Монада`, select that note, then **Whole note**. Wait for **Saved link change**. The final choice writes immediately.

**Minute 4 — Switch without quitting.** Press Ctrl+L, paste the absolute B path and press Enter. Press Enter again for Inbox. Expect only `Вторая библиотека`. Repeat with A and check for `Привет мир`. Quit with Ctrl+Q.

**Minute 5 — Rebuild from source.** With both clients closed, set aside only the demo cache. Expect missing, then current with complete coverage. The same query should return the same passage. The raw body should show the new ID and original fixed label. Broken links should be empty and Missing notes should still contain Категории.

```sh
mv "$demo/cache" "$demo/old-cache"
preview_a index status
preview_a index rebuild
preview_a find 'folder:Inbox "Привет мир"'
preview_a show
preview_a link broken
preview_a link missing
printf 'Disposable directory for inspection: %s\n' "$demo"
exit
```

## Interaction findings

- Piped capture takes one command and returns the ID without a title or confirmation prompt. Enter opens Inbox from Home. Each switch takes a path and two Enter presses. Keeping both paths handy helps because Ctrl+L asks for a directory.
- F1 finds commands by name. Ctrl+F searches the current view. Use **Search library** for structured queries. In the CLI, `find` runs a query and `search` manages saved ones. Top-level help lists both. `link --help` calls repair `retarget`. The [CLI edit](BUILD.md#follow-and-edit-stable-links) needs a byte span and digest, so the picker is quicker for one repair.
- No unexpected prompts appeared. Repair takes four selections including the palette command. Use [history](BUILD.md#inspect-and-restore-revisions) to reverse a saved change. Trash required review and permanent removal rejected a wrong ID. A one-way related-note removal skipped the reciprocal prompt.

## Evidence and regression checks

Tested Mnemode 0.1.0 from `7d6744f`, format v1, Linux 7.3.8-arch1-1 x86_64, Rust and Cargo 1.96.0 and Python 3.14.10. Frozen builds used cached dependencies. Tests used local files, isolated XDG paths and Linux pseudo-terminals. No server, desktop or online service was required. Network access was not independently traced.

| Exercise | Observed result |
|---|---|
| [Integrated demo](../tests/preview_smoke.py) | Two new roots, A → B → A at 80×24. The saved source matched the original with only the target ID and allowed modification timestamp change. B stayed byte-identical. After cache loss the query output matched byte for byte, the new target resolved, the topic remained missing and every file in A matched its pre-rebuild bytes. |
| [W1](../tests/terminal_smoke.py) | Cyrillic find, edit, save and reopen retained identity and exact body bytes. Copied libraries with matching IDs kept results separate. |
| [W2 and W3](../tests/knowledge_smoke.py) | Rename changed one target file. Dynamic, fixed and section references survived restore. Purge produced three broken links separate from the missing topic. Duplicate aliases showed different paths and search opened the selected passage. |
| [W4 capture paths](../tests/capture_smoke.py) | Separate template instances, literal TODO, clipboard opt-in and rejected ambiguous append with unchanged source and history. Global task aggregation remains pending. |
| [Recovery](../tests/recovery_smoke.py) and [CLI](../tests/cli.rs) | Competing drafts, interrupted editing, cancelled rebuild and cache reconstruction passed their regression cases. |

Run `python3 tests/preview_smoke.py "${CARGO_TARGET_DIR:-target}/release/mnemode"` after building. The [session record](../sessions/23.md) lists the full verification commands and results. No reproducible integration defect surfaced in these runs.

## Remaining limits

- Tasks 24–26 cover outline restructuring, extraction, refile and merge. Tasks 27–28 cover global task controls and assisted completion. Home task counts and TODO capture cover only part of that workflow.
- Tasks 29–33 cover managed attachment workflows, import, export, transfer and verified backup and restore. Rebuilding the cache cannot replace lost Markdown. W5–W9 remain open as complete scenarios.
- Tasks 34–37 still need to audit command parity, run full W10–W12 including scale and recovery, check packaging and review release readiness. Search and rendering are synchronous. Repeat the clipboard and editor checks on real desktops and terminals during that audit. This review used controlled helpers. The demo time is a guide, without a timed human trial.
- Smart-folder shortcuts follow in Task 38. GUI and sync remain future work.
