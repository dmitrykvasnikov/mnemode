# Git setup

**Documentation complete · 15 December 2026.** The owner initialized Git on `master`. `git status --short --branch` showed no commits and the existing project files were untracked.

Updated [`.gitignore`](../.gitignore) for Cargo output, root-local AWS files and editor artifacts. Added dedicated task branches, local merges into `master` and ongoing ignore-file maintenance to [AGENTS.md](../AGENTS.md). Used `task/<id>` so a branch maps directly to its task file.

`git check-ignore` matched representative build output, AWS credentials and editor artifacts. `git ls-files --others --exclude-standard` confirmed that Git still sees `Cargo.lock`, source, tasks and all golden fixture files. This change only affects repository housekeeping.

The initial commit on `master` needs owner approval. After it exists, the next task is [04](../tasks/04.md) on `task/04`.

The owner also requested `[done]` markers in completed task headings. Added the rule to `AGENTS.md` and `STATUS.md`. Verified that the marked task files are exactly 00–03 and that they match the ledger's `done` entries.

## Pasteable restart prompt

Check that local `master` has an initial commit. Start or resume `task/04` following AGENTS.md, then use the task 04 restart prompt in sessions/03.md. Verify the task and update its handoff before merging the committed task branch into local `master`.
