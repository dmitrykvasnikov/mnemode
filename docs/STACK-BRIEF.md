# Technology selection brief

## Owner and context

Dmitry works on Linux, uses Emacs and likes Haskell. He is learning Python and agent workflows. He wants a tool that people without an editor background can also use. Favor a maintainable single-developer project. A mature editing component may save more work than a fast renderer. Validate this against actual capabilities. No budget or language preference has been set as a hard constraint.

## Compare three complete approaches

Include Haskell and two competitive alternatives. Rust and Python are convenient starting candidates. Go or another language may replace either with a stated reason. Use the same workflows and evidence for each. Check current upstream documentation and repositories for the terminal framework, editor, Markdown support, front matter round trips, search, Unicode, filesystem behavior, test harness, packaging and GUI reuse. Discuss a shared core, in-process calls and process boundaries as trade-offs. Do not choose a server by default.

| Criterion | Weight | Evidence to collect |
|---|---:|---|
| TUI editing and terminal behavior | 25 | Selection, undo, raw/styled source mapping, resize, paste, Unicode widths, custom controls, keyboard profiles, editor integration and terminal restoration. |
| Safe, portable storage | 20 | Lossless front matter edits, file replacement, simultaneous writers, interruption recovery, schema migrations and backup/restore. |
| Solo delivery and upkeep | 15 | Learning cost, debugging, test ergonomics, documentation, release activity, dependency risks and license compatibility. |
| Markdown and structural editing | 15 | Precise source ranges, fenced examples, headings, extensions, nested sections, safe refile and cursor restoration. |
| Offline search and distribution | 15 | Rebuildable full text and typed filters, startup, headless CLI, installation on Debian and Arch, runtime and native dependencies. |
| Future GUI and sync | 10 | Reuse of behavior and data contracts, stable IDs, concurrency model and replaceable UI boundaries. |

Rate each criterion 1–5. Compute the total out of 100 as the sum of weight × rating ÷ 5. Cite evidence per score, label estimates and identify low-confidence items. Do not infer benchmarks from language reputation. Show how the winner changes if ten points shift from GUI reuse to TUI editing. If an approach depends on mandatory networking, opaque-only notes or an always-running GUI, explain why it fails the product requirements regardless of score.

## Tests that can change the decision

1. Display and edit `Привет — café — 中` with combining marks at 80×24. Toggle markup, move the cursor within a styled link, resize and undo. Check the actual file and terminal state.
2. Refile a heading linked from another note, preserving custom YAML fields and a fenced example containing a fake heading. Inject an interruption and recover.
3. Pipe input to the CLI while the Inbox is dirty in the TUI. Reopen offline and confirm both edits remain accessible.
4. Search the same 10,000 synthetic notes after deleting a derived index. Record cold and warm costs and document the machine.

Task 00 identifies the cheapest decisive test and its pass/fail outcome. Experiments may be requested after the comparison if a material uncertainty remains. Document what was actually executed and what remains a hypothesis.

## Output expected in decisions/STACK.md

Provide a comparison including actual package names, source links, verification dates, maintenance and redistribution concerns, toolchain constraints, weights, sensitivities, known gaps, one recommendation, the strongest reason to reject it and confidence. Tie each major risk to a specific test and fallback. Keep a clear distinction between recommendation and approval. The first joint decision is the language and complete stack, followed by architecture and durable formats.
