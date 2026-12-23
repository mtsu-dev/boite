---
name: boite-report-issue
description: "Check whether Boite itself failed (a turn, a tool, the window, the shell, a phone) from its own logs, explain it, and draft a GitHub issue with an anonymized export that the user publishes."
---

# Diagnose and report a Boite problem

Use this when the user says Boite froze, crashed, lost or duplicated a message,
stopped a turn for no visible reason, or when a `boite` command, a tool call
or the panel failed in a way your project's code does not explain.

## 1. Read Boite's own logs

```sh
boite logs problems --since 2h          # warnings and errors grouped, with the threads they touched
boite logs --min-level warn --since 2h  # the same records one per line, oldest first
boite logs --mine --since 2h            # this thread and the threads it started, info and up
boite logs --search <word> --since 1d   # one subsystem, a pid, an error code
boite logs --min-level debug --since 15m --origin shell   # the desktop shell's detail
```

Each line is `time (UTC) LEVEL origin source/event [thread provider/model <parent turn=] (duration) message {data}`.
`origin` is `core` (the engine that runs agents), `shell` (the desktop
window: `shell.main-thread.blocked` is a frozen window) or `ui` (a client:
rendering errors, failed calls, reconnections). Paths, names and addresses
are placeholders such as `<project:3fa2c1>`, `~`, `<user>`, `<host:9e01aa>`.

If the command answers that agent access is off, tell the user Settings >
Diagnostics turns it on, and stop.

## 2. Explain before acting

Find the records closest to the time the user describes. Tell the user, in
plain words, what failed, since when and how often, quoting two or three
lines. Say whether it looks like a Boite bug, a provider outage, a network or
login problem, or the machine running out of memory or CPU. Only a Boite bug
goes to GitHub.

## 3. Draft, show, and let the user publish it

Write the description to a file: what the user did, what they expected, what
happened, when (UTC) and how often, and the lines that show it. Never paste
conversation content, secrets or file contents.

```sh
boite issue draft --title "<symptom in a few words>" --description-file <file>
```

Show the user the printed draft. It is anonymized but the issue is public on
github.com/mtsu-dev/boite; let them change anything. An agent never publishes
it: the issue goes out under the user's own GitHub account, by their hand.
The draft prints a link that opens GitHub with the issue filled in; give it
to the user (`boite browse <link>` opens it in the panel) so they submit it
there, signed in to their GitHub account, or from Settings > Diagnostics,
which creates it with `gh` when it is signed in. Give the path of the full
anonymized export too, which they can drag into the issue.

With `gh: ready`, look for an existing report first:
`gh issue list --repo mtsu-dev/boite --search "<words>" --state all`, and
give the user the matching issue so they comment there instead of opening a
duplicate.
