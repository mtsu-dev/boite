# Agent brain

Settings > Brain connects an existing folder on the selected core's
machine. Browse opens the system folder dialog in the desktop app with a local
core, and Boite's folder list elsewhere; the path can also be typed. Then select
Connect folder.
Each core stores its own path, so the
same repository can live at different locations on different computers.

Only owners can inspect or configure a brain and synchronize it. A paired
device cannot call these methods. An owner using a phone-sized browser has the
same controls. The connected folder shows Synchronize and a Share instructions automatically
switch, which saves immediately. Change folder reveals the path editor and
Disconnect, which removes the setting and leaves the files alone.
Instructions, Skills and Plugins each have a tab with a count. Select a file
to expand its description and path; Git details stay under Sync details.

Manual skills marked `disable-model-invocation: true` appear in the composer's
slash menu as soon as a folder is connected. Sending `/name` expands the skill
body, preserving any following arguments. A native agent command with the same
name takes precedence. Turning automatic sharing off keeps these commands
available without adding the brain's instructions or skill catalog to each
turn. Disconnect the folder to remove its manual commands as well.

## Detection

Boite reads these instruction entrypoints at the folder root: `AGENTS.md`,
`.agents/AGENTS.md`, `CLAUDE.md` and `GEMINI.md`.

The catalog scans `skills`, `.agents/skills`, `.claude/skills`, `.codex/skills`,
`plugins`, `.claude/plugins` and `.codex/plugins`. A skill is a `SKILL.md` with
YAML frontmatter containing a nonempty name and description. An agent plugin
has a `.claude-plugin/plugin.json` or `.codex-plugin/plugin.json` manifest with
a nonempty name. Malformed entries remain visible with their file and reason.
The folders under a skill hold its scripts and assets, so the scan does not
enter them: a deep test corpus inside a skill neither reaches the depth bound
nor counts as more skills.

Links inside the folder are followed once; links outside it are reported and
not read. Git metadata, dependencies and secret directories are skipped.
Inventory is bounded to 500 entries, 2,000 directories, six nested levels and
64 KiB per file. Reaching a bound appears as a problem in the inventory.

Plugin detection does not install or enable a plugin. The agent's own plugin
manager still owns that operation. This catalog is separate from Boite's
native extensions in Settings > Plugins. It does not inventory other agent
profiles elsewhere on the machine.

Hooks have a card of their own on this page: each agent's hook sources, whether
its isolated accounts have them, and the runs that blocked or failed since the
core started ([hooks.md](hooks.md)).

## Instructions in conversations

When sharing is enabled, the core prepends the contents of the two `AGENTS.md`
entrypoints and the valid skill names, descriptions and absolute paths to
normal turns. Claude additionally gets `CLAUDE.md`; Antigravity gets `GEMINI.md`.
Claude Code already names every skill in `<config>/skills/<name>/SKILL.md` and
in the thread folder's `.claude/skills` to its model, so the catalog leaves out a
brain skill whose file, resolved through links, is one of those; other agents get the whole catalog. A context mode
without the Skill tool also gets it whole. Skill bodies stay on disk for the agent
to read when needed. Project instruction
files still follow each agent's native discovery rules, with one exception.
Claude Code reads them from the thread folder up to the filesystem root, so a
worktree under `<project>/.boite/worktrees` also finds the project root's own
copy. The CLI skips that copy only when the worktree's git common dir is
`<project>/.git`, and a sandbox that gives the thread a common dir of its own
(BoiteOS) breaks the match. The Claude driver therefore passes every
instruction file of the main checkout that the worktree also has (`AGENTS.md`,
`CLAUDE.md`, `.claude/CLAUDE.md`, `.claude/rules/**/*.md`) as the session's
`claudeMdExcludes`, found from the worktree's `.git` file
(`packages/core/src/drivers/claude/instructions.ts`). A file only the project
root has, such as an untracked `CLAUDE.local.md`, still loads.

The shared driver context carries the prefix once per native session: whole
on the session's first turn, then again only when its text changed, since the
session already holds it (`packages/core/src/threads/brain-context.ts`). The
core keeps, per thread, the hash of the text it last sent, the session
generation it went to and the turn that carried it. A new session (first turn,
account or provider switch, rewind, a background compaction taken, a
driver's fresh start or the core's retry on one), any compaction, a failed
or stopped turn that carried it, and a capacity retry that continues with a
short prompt all send it whole on the next turn. With a 16 KiB
AGENTS.md, ten turns of one session send 16,697 prompt bytes instead of
165,620 (`bun run bench/brain-instructions.ts`, 2026-11-07).
The user's journalled message remains unchanged. Each normal turn picks up
edits to the entry files and the catalog, so a refresh or process restart is
unnecessary. The core keeps its last scan and, before each turn, stats every
path that scan looked at: the entry files, each catalog folder and each skill
or plugin file, present or absent. Any difference in time or size means a new
scan. A path changed within two seconds of a scan is not trusted, so an edit on
a file system with coarse times is not missed. The scan result remains bounded by the
inventory limits above.
Missing folders or unreadable instruction files fail the turn instead of silently
dropping their content. The combined prefix is limited to 128 KiB.

### Boite guide

Boite injects its environment guide before the first request of every native
agent session, including when no brain is connected or sharing is disabled.
Claude takes it in its system prompt instead, appended to Claude Code's own
([providers](providers.md#claudes-system-prompt)): it then survives compaction
and no message carries it.
The guide covers the CLI, panel, attachments, tasks and project todos. It lives
in `packages/core/src/agent-guide.ts`; no instruction file is created. A resumed
session keeps the guide; a replacement session receives it again. The brain's
own instructions follow the same rule, and also come again when they change.
Coordination and delegation add compact feature instructions. Full command
formats stay behind `boite help` and `boite workflow help`.

The guide lists Boite's built-in skills, name, description and path, in the
same shape as a brain's skills. They live in `packages/core/src/builtin-skills.ts`
and are written to `<dataDir>/skills/<name>/SKILL.md` each time a guide names
them, so an agent's edit is undone by the next session.

| Skill | What it teaches |
|---|---|
| `boite-prove-it` | Check a change in proportion to its size, then put the proof in the answer: the deciding line, an attached capture or clip, or a `boite view` page. |
| `boite-visual` | Pick the drawing from the reader's question, draw it with `boite view`, and send a standalone HTML file with `boite attach` when the user wants one to keep. |
| `boite-design` | Create, import, edit and open multi-artboard UI mockups in `.boite/designs/` with `boite design`, and resolve user pin feedback. Listed to coding threads; omitted for mochis and read-only council members. |
| `boite-council` | The commands that ask several AIs to review a request alone and read-only, their defaults and their guards; members, efforts and what to do with the answers stay with the user's instructions ([council](council.md)). Listed to every thread but a council's member. |
| `boite-report-issue` | Read the app's anonymized logs, explain what failed, then draft a GitHub issue the user publishes ([trace](trace.md#structured-diagnostics)). Listed with the `boite logs problems` line only while agents may read diagnostics (`agentLogAccess`, on unless the owner turns it off). |

Boite writes these texts itself rather than adapting another project's skills.

The Boite guide switch retains its saved preference independently of sharing.
With the guide on, the separate `boite ask` note is not added, and with
"Asynchronous questions" off, the guide leaves its `boite ask` line out. The
test-only echo driver always omits that line because it parses question text
as a test directive. Real drivers follow the asynchronous-questions setting.
The guide exists only in the turn prefix: it is never written into the brain
folder, so the brain's Git status and the global links stay untouched, and a
harness started outside Boite never reads it.

Native slash commands, compaction and coordination turns in existing sessions
do not receive this prefix. Disconnecting a brain stops its instructions,
but keeps Boite's environment guide enabled unless its switch is off.
Instructions already in a session's history remain there; start a new thread
when previous instructions must leave the context.

Communication and delegation defaults come from the thread policy, independently
of a connected brain. Ordinary conversations enable both; saved owner restrictions
remain authoritative. Coordination and delegation instructions name authorized
contacts and profiles, messaging commands, shared-checkout rules and current
limits. A session receives each guide in full when it starts, after
compaction, or when that guide changes. Ordinary requests about delegation or
workflows can receive a short command reminder.
Delegation also teaches dynamic workflows: `after`, `forEach`, `when` and
`boite workflow extend`, with `boite workflow help` for the full format.

### Short answers

Settings > General > Short answers, on by default, puts a short reminder before
every normal turn: keep updates brief, lead with the result, and give a plain,
concise, self-contained final reply. It goes every turn
rather than once a session because harnesses ask for progress notes and a
style said once fades within a few answers. It is `SHORT_ANSWERS` in
`packages/core/src/agent-guide.ts`. Context modes without
guides, compaction and native slash commands do not receive it, and turning the
Boite guide off removes it with the rest of Boite's own text.

The setting also starts Claude with `CLAUDE_CODE_SILENT_TURN_REMINDER=0`. The
CLI otherwise slips "the user hasn't heard from you in a while" into a long
silent turn, which asks for routine progress notes this setting reduces. It applies
when a Claude process starts, so a warm session keeps its value until then.

## Global instructions

Global AGENTS.md links the brain's root `AGENTS.md` into the user profiles on
the core's machine. The switch is off by default and requires automatic sharing.
These links also apply outside Boite, when the harness loads its global rules.

| Harness | Default destination |
| --- | --- |
| Claude Code | `~/.claude/CLAUDE.md` |
| Codex | `~/.codex/AGENTS.md` |
| OpenCode | `~/.config/opencode/AGENTS.md` |
| pi | `~/.pi/agent/AGENTS.md` |
| Grok | `~/.grok/AGENTS.md` |
| Gemini / Antigravity | `~/.gemini/GEMINI.md` |
| Muse | `~/.config/muse/AGENTS.md` |

Profile overrides from the core's environment are honored: `CLAUDE_CONFIG_DIR`,
`CODEX_HOME`, `XDG_CONFIG_HOME`, `PI_CODING_AGENT_DIR`, `GROK_HOME` and
`GEMINI_HOME`. Separate account profiles still receive Boite's turn prefix;
this switch manages the global user profiles listed above.

Existing files move to a unique adjacent backup before linking. Disabling
global instructions, disabling sharing or disconnecting restores those files.
Boite leaves matching links created elsewhere alone. If a managed link was
replaced outside Boite, it preserves the replacement and backup and reports
the destination under Connected harnesses. Directories and higher-priority
`AGENTS.override.md` files in Codex or pi profiles are never replaced.

Boite repairs missing managed links at core startup and after synchronization.
Closing Boite leaves the links working. Git can replace `AGENTS.md` atomically
without breaking them. Windows requires file-symlink permission, normally
provided by Developer Mode; a refusal stays visible per harness.
When Windows refuses a file symlink with a privilege error, Connected harnesses
shows recovery steps in the app's language. On the computer hosting the brain,
press Win+R, open `ms-settings:developers`, enable Developer Mode and accept the
Windows confirmation. Return to Brain and select Try again to reapply the saved
configuration without switching sharing off. If Windows requires administrator
approval or an organization manages this setting, contact that computer's
administrator. Other link or restore errors also offer Try again, with their
original error and destination preserved. Failed installations restore the
original file where possible and keep any pending backup tracked.

The source must be a readable, nonempty file within the brain, at most 64 KiB.
Harness-specific size limits and discovery settings still apply. A running
agent may need a new session to reload global rules. Use absolute paths for
references that must work from different profile locations.

Native discovery references: [Claude](https://code.claude.com/docs/en/memory),
[Codex](https://learn.chatgpt.com/docs/agent-configuration/agents-md),
[OpenCode](https://opencode.ai/docs/rules/),
[pi](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/src/core/resource-loader.ts),
[Grok](https://docs.x.ai/build/features/project-rules), and
[Antigravity](https://antigravity.google/docs/rules-workflows).

## Skills in each harness

`BrainStatus.skills` (`packages/core/src/brain-skills.ts`) lists, for each
harness that lists skills from a folder of its own, how many of the brain's
valid skills that folder holds. A skill is keyed by its folder name, the first
of a repeated name winning, and counts as present when `<skills folder>/<name>`
exists in any form, a dangling link included. Missing names are sorted.

| Harness | Skills folder | Override |
| --- | --- | --- |
| Claude Code | `~/.claude/skills` | `CLAUDE_CONFIG_DIR` |
| Codex | `~/.codex/skills` | `CODEX_HOME` |
| OpenCode | `~/.config/opencode/skills` | `XDG_CONFIG_HOME` |
| pi | `~/.pi/agent/skills` | `PI_CODING_AGENT_DIR` |
| Grok | `~/.grok/skills` | `GROK_HOME` |

Both these folders and the Global AGENTS.md links derive from
`profileFolders` in `packages/core/src/brain-links.ts`, so an override added
there applies to both.

A harness gets a row only when its profile folder exists or its command
(`claude`, `codex`, `opencode`, `pi`, `grok`) is on the core's `PATH`.
The field appears once a brain folder is connected, independent of automatic
sharing and Global AGENTS.md; an older core omits it and the page hides the
block.

`brain.linkSkills` `{ harness }`, owner-only, creates the skills folder if
needed and one directory link per missing skill to the brain's skill folder: a
symlink on Linux and macOS, a junction on Windows, which needs no privilege. An
existing entry of that name is never replaced, moved or deleted, including one
created between the check and the link. Failures stay on that harness's row,
each naming its path, until its next Link; a Windows `EPERM` adds the Developer
Mode remedy. An unknown harness is refused with `InvalidParams` on `harness`;
no connected folder, or a harness with no row, is `Refused`. The result is the
new status. Boite does not track or remove these links: they are the
harness's own entries from then on.

## Synchronization

Use an existing Git checkout with a configured upstream on each computer.
Git and authentication must already work on the machine hosting that core.
A plain folder works for instruction sharing, without synchronization.

Synchronize fetches the configured remote, fast-forwards incoming commits and
pushes outgoing commits to the upstream branch. It never stages, commits,
stashes, resets, force-pushes or resolves conflicts. Local file changes,
diverging histories, detached HEAD and a missing upstream stop the operation.
Commit changes with Git before synchronizing. A second click cannot run a
concurrent synchronization, and the folder cannot change during one.
If the branch, upstream or HEAD changes during fetch, synchronization stops.
Outgoing pushes name the checked commit rather than a mutable HEAD.

Boite records the last successful synchronization for this folder. The commit
counts use local Git knowledge, refreshed by Synchronize. Authentication is
noninteractive, repository hooks are disabled for these operations, and each
Git command has a 30-second deadline. Git runs through the process registry
and is stopped when the core closes.

Pull automatically has two independent options, both off by default: At startup
and Periodically. The interval accepts 1 to 1440 minutes. Startup means starting
the core hosting this folder, not opening a client connected to that core.
Automatic pulls fetch and fast-forward only; they never push local commits.
They use the same dirty-folder and divergence checks as Synchronize. A failure
appears in the inventory and the next interval retries. The interval starts after
the previous attempt finishes, and a manual synchronization takes priority.
These settings apply even when automatic sharing is off. Disconnect stops pulls;
closing the core cancels the timer and drains its Git processes.

This version does not clone repositories, commit edits or copy files directly
between machines.

## Verification

`bun test packages/core/test/brain.test.ts` exercises detection, invalid entries,
links, owner access, instruction delivery and synchronization between two
temporary checkouts through a local bare remote. No personal brain is read.

`bun test packages/core/test/brain-links.test.ts` creates physical file symlinks
in temporary profiles and checks source replacement, backups, restoration,
profile overrides and preservation of user changes.

`bun test packages/core/test/brain-skills.test.ts` counts coverage and links
skills in a temporary home, checking that existing folders and links stay as
they were.

`bun test tests/e2e/brain.test.ts` exercises the settings flow, errors and
disconnect through the in-memory client. Desktop and phone captures go to
`tests/e2e/.artifacts/brain-*.png`. This does not test provider-side plugin
loading, a live model, hosted Git authentication or a second physical machine.
