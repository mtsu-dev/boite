---
name: boite-watching-routine
description: "When: you create or edit a routine that watches for something (new issues, a failing build, a price, a reply) or searches. Not for: a reminder, or a routine whose point is to tell the user something."
---

# A watching routine

A routine that only watches should wake you only when something changed: give
it a check, and run it apart when it searches.

## A check

`"check"` is a shell command Boite runs in your folder each time the routine
is due. It wakes you only when it prints something it did not print the time
before, and the turn carries that output. Nothing new costs no turn, so prefer
it to waking up just to say `[quiet] nothing changed`.

- Print only what should wake you, nothing when all is as before.
- A check that fails wakes you with its error.
- Checks need full access; without it, ask the user to add one in the
  routine's editor.

```json
{"name":"New issues","prompt":"Triage what is new.","schedule":{"kind":"interval","everyMinutes":30},"check":"gh issue list --repo owner/repo --state open --json number,title"}
```

## Apart

`"apart":true`: a pass with a fresh context prepares the routine and looks
without acting, and you hear only what it found, once, as an event. Use it for
a routine that watches or searches; `boite mochi checkpoints [routine]` reads
what its passes left. Keep a reminder, or a routine whose point is to tell the
user something, in your own conversation.

## Save it

`boite mochi schedule <json>` saves it (name, prompt, schedule; with "id",
an edit keeps what it leaves out), `boite mochi routines` lists yours and
`boite mochi unschedule <routine-id>` removes one. When your block names a
watch pace, keep your routines that have a check at that interval.
