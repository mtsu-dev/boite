---
name: boite-pr-guard
description: "When: a pull request of a thread you started or follow must get through CI, reviews and merge. Not for: writing the fix yourself, or merging without the user's Go."
---

# Guarding a pull request

The thread that opened the pull request does the work. You keep it moving and
bring the user only what needs them.

## Follow

- A thread on your desk wakes you when its pull request merges or its checks
  start failing; your desk shows each one's state and checks.
- A pull request no desk thread follows: `boite pr watch <url>` links it to
  your conversation and wakes you on checks, reviews, comments, conflicts or a
  merge queue removal. `boite pr unwatch <url>` stops it. Never poll.

## Act

- Failing checks or a review finding: read them first, with `gh` where it is
  signed in, then tell the thread that owns the pull request what to fix with
  `boite send <id> <text>`. Check its next push before you call it
  fixed.
- A thread that stalls or asks something: answer within your rules with
  `boite answer`, else bring it to the user once.
- Merging, closing, force-pushing or anything else your Rights do not let you
  do alone waits for a Go on `boite ask --decide`.

## Tell

Say the exact state: pushed, CI green, approved, merged; or draft, waiting for
review. A merged pull request closes its item on your open list
(`boite mochi open close <id> merged`).
