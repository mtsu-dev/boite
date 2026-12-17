# Brain

Keep shared instructions and skills in one folder and connect it on each
machine that runs agents. Boite calls this folder the brain. Keep it in Git
if you want to [sync changes](#sync-between-computers) across computers.

## Connect a folder

1. Open Settings, Instructions and skills.
2. Press Browse and pick the folder, or type its path.
3. Press Connect folder.
4. Leave Share instructions automatically on to add the instructions and the
   skill catalog to each turn.

Each machine keeps its own path, so the same repository can live in different
places on different computers. Change folder opens the path field in the
folder's card, with the path selected so typing replaces it. Disconnect
removes the setting and leaves your files alone.

![Instructions and skills with the brain folder field and a summary of hooks by agent](images/settings-brain.png)

## What Boite reads

| In the folder | Read as |
| --- | --- |
| `AGENTS.md`, `.agents/AGENTS.md` | Instructions, for every agent |
| `CLAUDE.md` | Instructions, for Claude Code only |
| `GEMINI.md` | Instructions, for Antigravity only |
| `skills`, `.agents/skills`, `.claude/skills`, `.codex/skills` | Skills: each a `SKILL.md` with a name and a description |
| `plugins`, `.claude/plugins`, `.codex/plugins` | Agent plugins, listed only |

The page shows Instructions, Skills and Plugins tabs with a count each. The
filter field under them keeps the entries whose name, path or description
holds every word typed. Select a file to see its description and path. A malformed entry stays listed with
a red mark and what to change: a skill without its header shows the header to
add. An empty tab names the files it looks for.

- Edits apply on the next turn, with no restart.
- Skill bodies stay on disk; the agent reads one when it needs it.
- A skill marked `disable-model-invocation: true` becomes a `/name` command in
  the message box's slash menu, even with Share instructions automatically
  off. An agent's own command of the same name wins.
- Boite does not install the plugins it lists. Install them through their
  agent. Boite's own plugins are a separate thing, in Settings, Plugins.
- Your brain does not reach a [mochi](mochis.md#memory-and-brain): it works
  from its own brain folder. Conversations it starts read yours as any conversation does.

## Use it outside Boite too

Global AGENTS.md links the brain's `AGENTS.md` into the user profile of each
agent listed under Connected harnesses on this machine, as `CLAUDE.md` for
Claude Code and `GEMINI.md` for Antigravity, so the agents read it in a
terminal as well. It is off
by default and needs automatic sharing on; while that is off, its switch says
so. Existing files are backed up first and put back when you turn it off. If
the brain folder has no `AGENTS.md` (or an empty one, or one over 64 KiB), the
page says so once: add one at the top of the folder, or turn Global AGENTS.md
off.

On Windows, these links need Developer Mode. If Windows refuses them, press
Win+R, open `ms-settings:developers`, turn on Developer Mode, accept the
confirmation, then come back to Instructions and skills and press Try again.

### Skills in each agent

Skills in each agent shows one row per agent installed or set up on this
machine (Claude Code, Codex, OpenCode, pi, Grok), with how many of the brain's
skills sit in that agent's own skills folder, such as `0/38`. Each agent then
finds them in a terminal too, without Boite. The block opens by itself while an
agent misses some.

- Open the missing count under a row to see the names of the missing skills.
- Link creates the folder if needed and links each missing skill to its folder
  in the brain, so edits and pulls reach the agent at once.
- A folder or link already named like a skill counts as there: Link never
  replaces or deletes it.
- On Windows, if Windows refuses the links, turn on Developer Mode as above,
  then press Link again.

| Agent | Skills folder |
| --- | --- |
| Claude Code | `~/.claude/skills` |
| Codex | `~/.codex/skills` |
| OpenCode | `~/.config/opencode/skills` |
| pi | `~/.pi/agent/skills` |
| Grok | `~/.grok/skills` |

## Sync between computers

Use a Git checkout with an upstream branch on each computer, with Git and its
sign-in already working there. A plain folder still shares instructions, but
does not sync: Synchronize stays off, and the line under it says why.

- Synchronize fetches, fast-forwards incoming commits and pushes yours.
- It never commits, stashes, resets or force-pushes. Uncommitted changes,
  diverging histories or a missing upstream stop it: commit with Git first.
- Pull automatically has two options, both off: At startup, and Periodically,
  every 1 to 1440 minutes. Automatic pulls never push.
- Sync details shows what is waiting to send and receive and the last sync.

Boite does not clone a repository or commit your edits.

## The Boite guide

Separate from your brain, Boite gives every agent session a short guide to its
own commands and panel, about 300 tokens. The Boite guide switch, on the
connected folder's card, turns it off; it needs Share instructions
automatically on. Short answers, in Settings, General, Agent replies, on by
default, adds one paragraph to each turn asking for brief, plain answers;
turning the Boite guide off removes it too.

A mochi gets a longer guide of its own instead, the same for every mochi: who
it is, how it talks, its memory, its wakes and its settings. With the switch
off it keeps that guide, less the part on Boite's tools.

## Boite instructions

Settings, Instructions and skills, Boite instructions shows every block of
text Boite adds to what agents read, grouped by when it is sent: Every
message, Conversation start, Mochi prompt, Subagents and Coordination. Each
block shows the text agents get now.

- Edit opens the block in a text box; Save keeps your text. The block
  then carries an Edited mark.
- Save an empty block to leave it out: agents no longer get it.
- Reset puts one block back to Boite's text, and Reset all, at the
  top of the card, puts every block back. Both ask you to confirm first.
- Blocks marked Read-only are written by Boite itself and cannot be
  edited. Each shows its whole text; a highlighted part, such as the parent
  conversation or a skill's path, is a value Boite fills in for each conversation.
  A block whose text changes with the case, such as a subagent whose parent
  runs on another machine, lists each other form under the case that brings
  it. When coordination is paused, the pause notice stays even if you empty the
  Coordination guide.

A block that is only sent in some cases, such as Automatic goals or Teams,
says when under its name. Your text replaces Boite's in those same cases.

Edits apply to conversations you start after saving. Short answers and the
Subagents and Coordination blocks also reach open conversations on their next
message. The Conversation start and Mochi prompt blocks reach an open
conversation when its agent starts a new session. Each block holds up to
4,000 characters.
The Boite guide switch still turns the Conversation start blocks and Short
answers off as a whole.

## Hooks

A hook is a script an agent runs on its own events, such as before a tool
call or when a turn ends. Boite never runs one itself. It makes sure each of
your accounts finds your hooks, and shows what they did on the Hooks card of
this page, with or without a brain folder.

| Agent | Where its hooks live | Runs reported |
| --- | --- | --- |
| Claude Code | `hooks` in its `settings.json`, plus plugin hooks | Yes |
| Codex | `hooks.json`, each hook trusted in `config.toml` | Yes |
| Grok | `hooks/*.json`, and Claude's `~/.claude/settings.json` | No |
| pi | Its extensions | No |
| OpenCode and OpenCode 2 | Its plugins | No |

- Each agent has one row with what Boite found, such as "13 hooks". For
  Claude Code and Codex it also counts runs, blocked, failed and skipped.
  Open the row to see each source path.
- Recent lists the runs that blocked or failed, newest first, with the agent,
  event, hook and reason.
- A hook that refuses your prompt or stops the turn also shows in the
  conversation with its reason.
- Counts start when Boite starts on this machine.
- A Codex hook nobody reviewed counts as skipped. Review new hooks in your own
  Codex profile; the next start copies the trust to your other accounts.

Hooks still run in a mode that skips approvals. They are off in a Neutral
[subagent](subagents.md#context-modes), in a mochi's own turns on Claude Code
and Codex, and in Boite's own background checks.

## Limits

- Only the owner sees and changes the brain, from the desktop app or a
  browser of any size. A paired device cannot.
- Instructions already in a conversation stay there after you disconnect:
  start a new conversation to drop them.
- Instructions and catalog together are limited to 128 KiB: past that, the
  page says so before turns fail. The scan stops at 500 entries and 64 KiB
  per file, and says so. A folder with no instructions and no skill adds
  nothing to turns.
- Links that point outside the folder are reported and not read.

## Going further

- [Mochis](mochis.md): each mochi has a brain folder of its own, where its
  routines run apart leave a note per run under `runs/`.
- [Plugins](plugins.md): Boite's own extensions.
- [Accounts](accounts.md): separate accounts and what they share.
- [Subagents](subagents.md): context modes that leave the brain out.
- See the technical reference on [brain](internals/brain.md),
  [hooks](internals/hooks.md).
