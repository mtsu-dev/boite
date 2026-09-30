# Importing a session

Enable Claude Code session import in Settings > Experiments, then choose
Import a Claude Code session in a project's Manage project menu or the command
palette. The same menu is available from the phone's project header. The
dialog lists sessions from the accounts on the machine that owns the project.
Choosing one creates a thread with its history and native session id, so the
next turn continues the CLI's own conversation. Already imported sessions
remain readable and cannot be imported twice.

## Where the sessions come from

Claude Code writes one file per session under its config directory:
`<config dir>/projects/<folder>/<session id>.jsonl`, where `<folder>` is the
working directory with every character outside `A-Za-z0-9` replaced by `-`
(`D:\Dev\Collab\boite` becomes `D--Dev-Collab-boite`). The config directory is
the account's: its isolation directory for an isolated account, `~/.claude`
(or `CLAUDE_CONFIG_DIR`) for the default login ([accounts.md](accounts.md)).
For names over 200 characters, Claude Code truncates the readable prefix to
200 and appends the absolute value of its signed 32-bit path hash in base 36.
Boite also checks the older
untruncated folder for existing sessions.

`imports.list` takes a project and walks that folder for every Claude account,
newest file first. Each entry names the account, the session id, the file, its
size and last write, the time of the first prompt, the title, and the thread
that already carries the session if one does. A file with no prompt is left
out, and one whose first prompt was recorded in another directory is skipped
with a line on the log. A missing or unreadable file does not prevent the
other sessions from appearing; the core logs its path and the read failure.
The listing streams the first real prompt and title records without keeping
assistant payloads. It reads the whole file because a chosen `custom-title`
can occur long before a later automatic title. The core keeps each file's
entry while its size and last write stay the
same, and a second `imports.list` for a project that is still being listed
waits for the same answer, so reopening the list reads only what changed.

Only Claude Code keeps transcripts Boite reads today. OpenCode, Codex, pi,
Antigravity, Grok and Muse Code have their own stores; none is read yet.

## What is imported

`imports.run` reads the whole file and writes one thread in one transaction,
so no client ever sees it empty:

- one finished turn per prompt, timed on the transcript's own timestamps, with
  the user's text and images;
- one assistant message per turn holding, in order, the reasoning (`thinking`
  parts), the tool calls (`tool` parts with the input, the result the CLI
  recorded, `done` or `error` as the CLI marked it, the output cut at 20 KB)
  and the text, consecutive text blocks joined;
- subagent conversations (the `isSidechain` records) left out;
- technical user records marked `isMeta` or `isCompactSummary` left out;
- a call the transcript never answered closed as an error, "no result in the
  transcript";
- the title: the last chosen `custom-title` (source `user`), otherwise the
  CLI's latest `ai-title` or `summary` (source `agent`), otherwise the first
  line of the first prompt (source `prompt`, [titles.md](titles.md));
- the model the last answer names when the provider lists it, the default
  otherwise;
- `sessionId` set, so the first turn started on the thread passes `resume` to
  the CLI and the conversation goes on where the terminal left it.

Usage is not recovered: the turns carry none, and the Usage page counts only
what Boite ran itself.

## Errors and retries

If listing or importing fails, the dialog stays open with the error and Try
again. A failure does not erase its session list. Closing and reopening the
dialog invalidates previous reads, including reads of the same project, so an
old answer cannot clear a new list or close a reopened dialog. Rows stay
disabled while an import runs.

## What is refused, by name

- the account's agent is not Claude;
- the session id carries anything but letters, digits, dashes and underscores;
- no file at the path the folder rule gives, which the error prints;
- the file has no prompt;
- the first real prompt belongs to a different working directory;
- the session is already a thread, which the error names.

## Proof

`packages/core/test/imports.test.ts` files a fixture transcript under an
isolated account and checks current folder names, custom titles, metadata,
missing files, caching, the import, the second attempt and each refusal.
The UI tests cover stale reads and retries. The production browser scenario
imports a renamed session from the project menu at phone width and captures
the dialog at desktop and phone widths. `claude.session.test.ts` checks that
the imported thread resumes its original id on its original isolated account
through a scripted SDK. `claude.live.test.ts`, behind `BOITE_E2E_CLAUDE=1`, runs one real turn,
removes the project so the session is free, imports it from the user's own
`~/.claude/projects` and resumes it: the agent repeats the word it said.
