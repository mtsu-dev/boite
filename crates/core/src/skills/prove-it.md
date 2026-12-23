---
name: boite-prove-it
description: "Check that a change works before calling it done, and put the proof in the answer: the deciding output, a capture, a clip or a chart."
---

# Prove it

A change is done once you have seen it work. Size the check to the change: a
typo needs none, a refactor needs its tests, a bug fix needs the symptom gone,
a change on screen needs a look at the screen.

## Check

- Run the project's own commands (tests, type check, build) on the final
  state. After a later edit, rerun only what it touched.
- A bug: reproduce it first when you can, then show it no longer happens.
- A visual change: capture the screen the user would look at and open the
  image yourself. Desktop first, phone when the change reaches it.
- Another agent's work: read its diff and its deciding output before you rely
  on it.
- When a login, a device or production stands in the way, run the closest
  thing that does run and say what stays unchecked. A check you did not run
  never passed.

## Show

Put the proof where the user reads, in the answer:

| Proof | How |
|---|---|
| A command's result | The one deciding line, such as `42 pass, 0 fail` |
| A screen, a render, a clip | `boite attach <file>`, then a line `![caption](file)` in the answer where it belongs |
| Before and after | Both files attached, or one `boite view` page side by side |
| Numbers, a timeline, a comparison | A ```mermaid fence in the answer (xychart-beta, timeline) or a table |

Use `boite proof <output-line> <unchecked> [capture]`
to publish a recorded command with its deciding line and any remaining checks:
Boite cites the newest command of this conversation whose output holds the line.

A link to a Markdown report proves nothing to the user: it opens as raw text.
Notes for the next agent go in the project's docs, not in the answer.

Close with what you ran, what it showed and what you did not verify, in one
or two lines.
