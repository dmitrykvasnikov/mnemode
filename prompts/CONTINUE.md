# Starting another session

Keep the same extracted project, including changes made by earlier sessions. Replace the bracketed fields. Choose the recommended settings before sending a prompt.

## Record the owner's choice

```text
Resume task 00 in this project. I choose [exact stack and any conditions]. Read AGENTS.md, STATUS.md, decisions/STACK.md and sessions/00.md. Record my choice and its trade-offs, resolve any clearly implied details, then update the handoff. Do not start implementation.
```

## Run one task

```text
Run only task [NN] from tasks/[NN].md. Read AGENTS.md, STATUS.md, the assigned task, its roadmap decisions, accepted design records and previous handoff. Check the actual tree. Complete the task, run its verification, and leave evidence, status and a pasteable next-session prompt. Respect any unresolved approval in the stack decision. Stop after this task.
```

## Continue unfinished work

```text
Resume task [NN]. Read AGENTS.md, STATUS.md, tasks/[NN].md and sessions/[NN].md. Inspect existing work first, verify what is already complete, finish the outstanding acceptance checks and refresh the handoff. Leave unrelated tasks alone.
```

## Ask for a review session

```text
Review task [NN] against its acceptance criteria, roadmap and design records. Check the implementation, reproduce relevant edge cases in disposable data and report concrete findings by severity with file locations. Record evidence and recommend the smallest repair. Leave implementation changes to the task session.
```
