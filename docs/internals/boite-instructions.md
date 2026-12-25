# Boite instructions

What Boite writes into an agent's context, block by block, and the owner's
edits to it. User guide: [Brain, Boite instructions](../brain.md#boite-instructions).

## Blocks

`packages/contracts/src/boite-instructions.ts` lists every block
(`BOITE_INSTRUCTION_BLOCKS`): an id, a group, a default text and whether it is
editable. The core builds prompts from these defaults and the Settings card
reads the same list, so the two never part. Adding a block means adding it
there, placing it in the core with `boiteInstruction(edits, id)` under the
condition that already decides whether it is sent, and giving it a label in
`lib/strings/<language>/boiteInstructions.ts`. [The Rust core](rust.md) reads the
editable blocks from `crates/core/src/guide/blocks.txt`: a new one, and each change
of a text, goes there too, and `instruction-blocks.test.ts` of the UI fails until
it does.

| Group | Where it is written | Blocks |
| --- | --- | --- |
| `every` | Ahead of each normal turn while Short answers is on (`threads/turn-context.ts`) | `every.shortAnswers` |
| `agent` | The Boite guide, once a session (`agentGuide` in `agent-guide.ts`) | `agent.intro`, `agent.where`, `agent.pr`, `agent.done`, `agent.panel`, `agent.web`, `agent.windows`, `agent.desktop`, `agent.visuals`, `agent.view`, `agent.decisions`, `agent.ask`, `agent.secrets`, `agent.state`, `agent.tasks`, `agent.goals`, `agent.projects`, `agent.skills`; read-only `agent.logs`, `agent.skillList`, `agent.plugins` |
| `mochi` | A mochi's own prompt (`mochiGuide`), and its context block while the guide is off (`unguidedMochiGuide`) | `mochi.intro`, `mochi.who`, `mochi.talk`, `mochi.alone`, `mochi.memory`, `mochi.wakes`, `mochi.threads`, `mochi.tools`, `mochi.settings` |
| `delegation` | The subagents guide and reminders (`delegation/guide.ts`) | `delegation.head`, `delegation.off`, `delegation.brief`, `delegation.results`, `delegation.workflow`, `delegation.council`, `delegation.reminderWorkflow`, `delegation.reminderDelegate`; read-only `delegation.spawn`, `delegation.pausedByOwner`, `delegation.pausedByAgent`, `delegation.pausedByRestart`, `delegation.pausedByStop`, `delegation.role`, `delegation.workflowStep`, `delegation.reviewer`, `delegation.councilMember`, `delegation.routineApart` |
| `coordination` | The coordination guide (`coordinationGuide` in `coordination-letter.ts`) | `coordination.guide`, `coordination.contactsList`, `coordination.contactsAsk`, `coordination.contactsSelf`, `coordination.contactsLimits`; read-only `coordination.paused` |

A block keeps its condition: `agent.done` only in a top-level conversation,
`agent.desktop` only on Linux, `agent.ask` while asynchronous questions are on,
`agent.decisions` while the
`decisions-note` experiment is on, `delegation.off` when subagents are off, the reminders on a request
that names workflows, subagents or a council, and each contacts block in the
case `coordinationGuide` picks it. An edit replaces the text only where the
default would have been sent.

`agent.skills` is the heading of the skill list; the list itself stays
Boite's. `coordination.guide` is the text after `Boite coordination: ` (or
`Boite coordination (paused by the user): `), a prefix the core keeps while
the block has text. Emptied while coordination is paused, the guide becomes
`Boite coordination (paused by the user).` alone, before any contacts block.

### Read-only blocks

A read-only block's `text` is the whole template the core writes, each
`{label}` a value it fills for one conversation (`<...>` stays command syntax
the agent reads as is). The card highlights the labels. A block with other
forms lists them in `variants`: each fragment the core puts in or swaps in,
under a condition the card names. The core refuses an edit.

The spawn line, a subagent's role and a workflow step's role are built in
contracts (`delegateSpawnLine`, `subagentRoleText`, `workflowStepRoleText`)
from the same fragments the blocks list; the core calls those builders, so
the card and the prompt cannot drift. `test/boite-instructions.test.ts`
fills the templates, checks each variant appears in the matching output and
compares the pause notices with `pauseLine`.

- `agent.logs`: the report-issue skill's name and path.
- `agent.skillList`: where the skills are, once, then one entry per skill.
- `agent.plugins`: one entry per plugin command, plugin skill and plugin prompt.
- `delegation.spawn`: shown for any model and no other machine; variants for
  a model held to the conversation's, profiles and the group's machines.
- `delegation.pausedBy*`: the four pause notices (`pauseLine` reads them).
- `delegation.role`: the parent's id and the child's checkout; variants for a
  shared checkout and a parent on another machine.
- `delegation.workflowStep`: a workflow step's role; variants for a step with
  an output shape, here or on another machine.
- `coordination.paused`: the pause notice that heads the coordination guide.
- `delegation.reviewer`, `delegation.councilMember`, `delegation.routineApart`:
  fixed text, kept read-only because Boite reads those agents' answers itself
  (the reviewer's `VERDICT` line, the collected council answers).

Messages between agents (`letterPrompt`, `delegationPrompt`), the note on
which app sent a prompt and the `boite ask` note for agents without the guide
are not blocks: they frame data or one message rather than guide the agent.

## The setting

`Settings.boiteInstructions` is an optional map of block id to text, on the
machine's own core (not synced to a group's settings home).

- A missing map or id keeps the default; an empty string leaves the block out.
- `checkBoiteInstructions` (shared by the core and `lib/fake-client.ts`
  through `checkSettingsPatch`) accepts editable ids only, a string each, at
  most `BOITE_INSTRUCTION_MAX` (4,000) characters per block and
  `BOITE_INSTRUCTIONS_TOTAL_MAX` (40,000) in all. A refusal names the field,
  for example `boiteInstructions.agent.nope must be the id of an editable
  block, one of ...`. Line endings are stored as `\n`.
- Save and Reset send `settings.boiteInstruction` with one `id` and its
  `text`, or null to reset. The core applies it to the map it holds at that
  moment (`withBoiteInstruction`), so two windows saving different blocks
  keep both. Reset all is `settings.set` with `{}`, which replaces the map.
- The core announces both in `features.boiteInstructions`. The app shows the
  card only on a core that does: an older core has no `settings.boiteInstruction`,
  and an editor there would fail every Save.

## When an edit applies

The core reads the setting each time it composes a prompt.

- `every.shortAnswers` rides every normal turn, so the next message carries it.
- The `agent` blocks and a mochi's prompt are sent when a session starts (or
  in the system prompt of a driver that takes one): new conversations get the
  edit, open ones at their next fresh session.
- The `delegation` and `coordination` guides are sent again when their text
  changes (`threads/coordination-context.ts` compares a hash), so an open
  conversation gets the edit on its next turn.
- The Boite guide switch and a context mode without guides still turn the
  `every` and `agent` blocks off as a whole.

## The BoiteOS guide

On a BoiteOS machine the Boite guide ends with BoiteOS's own guide to its `os`
command (`boiteos-guide.ts`), for every protocol but Claude Code, which reads
that file itself as managed policy, and echo. The core reads
`/usr/share/boiteos/agent-guide.md`, else `/etc/claude-code/CLAUDE.md` while
it starts with `# BoiteOS agent guide` (older images), again whenever the file
changes. It is BoiteOS's text, not a block: no setting edits it, and the Boite
guide switch turns it off with the rest. `BOITE_BOITEOS_GUIDE` names another
file, or turns it off when empty (the test preload does).

Tests: `packages/core/test/boite-instructions.test.ts` (an echo turn's prompt
with an edit, an empty block and a reset; refusals),
`packages/ui/src/components/BoiteInstructionsCard.svelte.test.ts` (the card).
