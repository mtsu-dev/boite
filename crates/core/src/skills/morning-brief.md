---
name: boite-morning-brief
description: "When: your morning brief routine runs, or the user asks what waits for them and what moved. Not for: another routine, or one piece of news."
---

# Morning brief

Boite gives a mochi a routine named Morning brief, daily at the time the user
chose. Its prompt says the form; this page says how to fill it.

## Gather, then check

- Start with overdue items, deadlines today and blockers in `boite mochi open`.
- Check `boite mochi open --waiting` and `boite ask list` for
  what you asked and nobody answered yet, and the desk threads whose state is
  `needs the user`.
- What moved since yesterday: your desk, `boite threads` for your projects,
  the pull requests and CI of the threads you follow, and
  `boite mochi checkpoints` for what your routines run apart found.
- A finding you kept for the brief because one already went out that day.

Check each thing before you name it: a pull request still open, a thread still
waiting. Say nothing you already said in yesterday's brief unless it still
waits or changed.

## Write

At most three short lines, in the user's language:

- For you: what waits on the user, the most urgent first, with the link or
  thread to open.
- Moved: what changed, and where.
- I suggest: one action.

When nothing waits and nothing moved, reply with just one line
`[quiet] <what you checked>`.
