# Release repair planning

24 December 2026 · Planning complete · Release on hold

Verified Task 37 on local master at `fbb08f3` with a clean tree before creating `task/release-plan`. The integration note in the original review handoff is historical.

Added tasks/R01.md through tasks/R06.md. Split decision 59 into measured latency and cancellation work. Updated README.md, STATUS.md, docs/COVERAGE.md and tasks/38.md. R06 repeats acceptance after the five corrective tasks. No product decisions or application code changed.

Checked with `git rev-parse --short master`, `git diff --check`, `git status -sb` and a Python Markdown consistency check for local links, task order, ledger entries and coverage of the six failed or unverified decisions. No runtime tests were needed for planning. All release findings remain open. The owner approved local integration with the manual.

## Restart prompt

Read AGENTS.md, README.md, STATUS.md and sessions/release-plan.md. Verify the plan is integrated into master before starting task/R01. Run only tasks/R01.md using the Task 37 purge reproduction. Record results in sessions/R01.md and STATUS.md. Stop after R01.
