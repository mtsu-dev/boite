# Permissions

Choose Permissions below the message box. The button shows the current mode,
such as Ask first. The modes and the actions that require approval depend on
the agent. Check [your agent](#per-agent) before allowing unattended work.

## The modes

| Mode | What the agent may do without asking |
| --- | --- |
| Ask first | Reads freely, asks before editing a file or running a command |
| Edit freely | Edits files freely, asks before running a command |
| Auto | Runs all but what the agent flags as risky, anywhere on this computer |
| No limits | Approves every request, even the risky ones Auto still checks; your hooks still run |

- The chip offers these four on most agents. Codex offers three and pi none
  (see Per agent below).
- Plan (plans only, changes nothing) and Auto-deny (refuses anything that
  would need asking) are not offered on the chip. Claude can enter Plan by
  itself, and a conversation set to Plan or Auto-deny by an older version
  shows it on its chip until you pick another mode. On Codex, Auto-deny gives
  full access and never asks.
- Auto and No limits keep their chip in full ink rather than the
  muted one, since they reach the whole computer. Boite asks for no
  confirmation.
- Claude Code still raises its own safety checks in Auto, such as an `rm -rf`
  on a variable that may be empty. Auto does not show a card for them: the
  call is refused with Claude Code's reason, and the agent runs it in a safe
  form, here `"${DIR:?}"`. A hook of yours that asks still shows its card.
- If your Claude Code settings list paths its sandbox must ask about
  (`sandbox.filesystem.ask`), Boite shows no card for them. The path stays
  closed and Claude is told so. Open it in your Claude Code settings.
- No limits picks the agent's most permissive mode and also accepts every request
  that still reaches Boite, without a card. Your own hooks and plugin hooks
  still run.
- A mode never answers a question for you. No limits does not fill in a form or
  complete a sign-in.

![The permission menu for Claude with Ask first selected](images/permissions.png)

## Change the mode

1. Open the Permissions chip under the message box.
2. Pick a mode. The chip shows it, with its own icon; on a phone, a new
   draft's welcome also says it, for example "with edits allowed".

A new conversation starts in the last mode you picked on a draft.

The new mode counts at once, for a running turn too. A card that waits is
answered when the new mode allows or refuses such a request by itself. An agent
that cannot change its mode during a turn, such as Codex, is interrupted and
resumed with the new mode, in the same conversation.

## Per agent

| Agent | How the mode applies |
| --- | --- |
| Claude Code | All four modes, changed in place. When Claude moves to Plan by itself, the next turn puts your mode back. |
| Codex | No Edit freely. Its default reads This folder: it edits and runs commands in the folder without asking, and asks to go beyond it. |
| Muse Code | Edit freely approves a file write inside the conversation's folder once, without a card. |
| OpenCode, Grok and other ACP agents | Boite picks the agent's own mode with the same meaning. An agent that has no such mode runs the turn anyway. |
| Antigravity | No limits uses the agent's own option to skip permissions. |
| pi | No Permissions chip. pi never asks, so no mode can hold it back. |
| DeepSeek Harness | Ask first starts read-only. Plan mode rejects requests to write. Even No limits keeps the agent inside the project and its own account for file changes. |

## Approve a request

When the agent needs your approval, a card appears in the chat with one line
saying what it wants, such as Run a command or Change followed by the
file name.

1. Read the line, and open Technical details for the exact command or input.
2. Press Allow once, Always allow or Deny. When the request names a file or a
   folder, a fourth choice reads Always in followed by the folder's name; point
   at it for the full path.

The call then carries a shield with Allowed or Denied.

The same choices stand on the bar over the message box while the card is
scrolled out of view. The conversation's row in Activity offers Allow once,
Always allow and Deny. With several requests waiting, both say how many.
Sending a message while a card waits declines it first, as the empty message
box says.

With the message box empty and a card waiting, the keyboard answers it:

| Key | Choice |
| --- | --- |
| Enter | Allow once |
| Shift+Enter | Always allow |
| Ctrl+Shift+Enter (Cmd+Shift+Enter on macOS) | Always in the folder, when the card offers it |
| Escape | Deny |

With words in the message box, Enter sends them and Shift+Enter starts a new
line, as always.

Always allow lets the same call run again without a card for the rest of the
conversation: the same command, the same file for a file tool, or else the
very same input, for the same tool. A card already waiting for that same call
is allowed with it. Each time it runs, its line still reads Allowed. It ends when you change the conversation's mode, archive it, or close
Boite. A deny is never remembered.

Always in a folder goes further: the same tool may then reach any file in that
folder and the folders under it without a card, for example every PDF the agent
reads in a reports folder. Cards already waiting for that tool in that folder
are allowed with it. It lasts as long as Always allow: until you change the
conversation's mode, archive it, or close Boite. Only a card for a tool that
works on one file offers it, such as reading or editing a file.

What Always in a folder never covers:

- Another tool: allowing reads there does not allow edits there.
- A file outside the folder, including one reached through a link inside the
  folder that points elsewhere, or a folder whose name only starts the same.
- A command: a command names no folder, so its card offers no folder choice.
- The top of a drive or the whole home folder: a file there offers no folder
  choice.
- Another conversation.

While a card waits, the round Stop button stays at the end of the empty
message box. If you stop the turn or close Boite while a card is still open,
the agent is told no and the card reads Not answered, with a quiet shield:
nobody denied it. Through an update or a restart of Boite, the card keeps
waiting for your answer.

The time a card, a question or a secret waits on you is not the agent's work:
the reply's Worked for leaves it out and the same line says, for example,
waited 2m 30s for you.

With Codex in its default mode, a command or file change outside what This
folder allows, a wider sandbox (granted for the rest of the turn) and a tool
from an MCP server each draw a card. A request that needs a form, a link or a
device check is declined. Stop cancels an open Codex card rather than refusing it.
Boite asks you even if your Codex settings leave approvals to Codex's automatic
review. Only a policy your organization manages can still impose that review.

## Root commands on BoiteOS

On a BoiteOS machine whose owner turned on `root.enabled`, an agent can ask
to run one command as root. The card shows the exact command, the folder and
the time limit.

- Allow once runs that command once. There is no Always allow.
- In the app, you allow it on its card only. The bar above the composer, the
  Activity row and the Enter key can deny it or open it, never allow it.
- No mode answers it, No limits included. A plugin, or a script that runs with
  no terminal, can deny it, never allow it. You can also type `boite allow` in a
  terminal.
- Nothing runs if you deny it or BoiteOS stops waiting (ten minutes by default).

How it works: [BoiteOS root requests](internals/root-requests.md).

## Questions are not permissions

An agent can also ask you a question, under Asks you. No mode answers it, and
an agent that never asks for permission can still ask a question.

- Pick an option, or Answer in writing: the message box below becomes your
  answer, with any photos or files.
- Skip leaves the question unanswered.
- An agent can take back a question it asked by mistake or no longer needs: the
  card goes away, and the conversation says Withdrawn by the agent.
- A card headed Question does not stop the agent: it keeps working, and goes
  on with a default if you do not answer. Your answer reaches it as a message,
  even after it finished. Several questions asked together all show at once.
  Turn off Let agents ask without stopping, in Settings, General, Agent
  replies, to make the agent wait.
- Some questions still make the agent wait: a plan to approve, a secret, a
  form of an extension or an MCP server, and any question from Antigravity.
  An agent also waits when another agent needs its result: a subagent, the
  first turn of a conversation that an agent started, and a mochi that
  answers a request through Remote access.
- A question never takes over a message box you are typing in. It waits until
  the box is empty.

## What a mode does not hold

An agent's commands run as you, on your computer. Boite keeps an agent to its
own conversation when it asks Boite for something, but a command that reads
Boite's data folder can find the key that lets anything act as you in Boite.
A mode that asks before commands, or the agent's own sandbox, is what stops
that: give the modes that never ask only to agents you would let use your
account.

## Going further

- [Supported agents](supported-agents.md): which agents have plan mode and
  ask before acting.
- [Models](models.md): change the agent or model in a conversation.
- [Secrets](secrets.md): give an agent a key without pasting it in the chat.
- See the technical reference on [providers](internals/providers.md#permission-modes).
