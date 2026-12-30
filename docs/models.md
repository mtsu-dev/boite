# Models, effort and speed

Use the agent button below the message box to switch models or accounts. The
conversation stays open. Check [what carries over](#what-carries-over) before
changing providers during a long task.

## Let an agent request a change

An agent can propose a different model or reasoning effort for future turns.
Switching providers always needs your approval. The card names the account
and warns you if it bills by the token. If several connected accounts qualify,
the agent must name one with `--account <id>`. The current turn and any turn running in the other
conversation must finish successfully. You can also approve a change in
a conversation that already stopped or failed. Approval starts no new work.

For its own subagent, the parent agent can also ask for the change now. The
card then says the subagent's running turn will stop: after **Approve once**,
the subagent stops, switches and continues the same task on the new model. If
a subagent stops or fails while a request for it waits, the change applies
before the subagent is resumed.

- **Keep current settings** declines the request.
- **Approve once** changes the selection until you or the agent change it again.
- **Allow future model and effort changes** lets this agent make further changes
  in this conversation or the specific subagent you approved. Picking a different
  selection yourself, switching to another provider, archiving the conversation or
  restarting Boite ends that permission.

You can grant a subagent and its parent separate permissions to change the
subagent's model. Picking the subagent's settings yourself ends both permissions.
Other local conversations always need approval. Boite also asks again if a
change could lose a large, recent prompt cache or the current speed.
Changing the selection or starting another turn cancels a pending request.
Compacting history cancels it too. A successful cache ping leaves the card
open. If you approve during a ping, Boite waits for it to finish. Sending a
message before it finishes cancels the change, even after approval. A failed
or interrupted ping also cancels it.
Changing the requesting conversation's selection also cancels its requests
for other conversations and ends its permissions to change them. If you want
to approve two requests, approve the other conversation first.

## Pick a model

1. Open the agent chip under the message box (Provider and model). It opens
   on your favorites when you have some.
2. Choose an agent on the left, or across the top on a phone. Choose an
   account if the agent has more than one.
3. Type part of a name or ID in Search models. Open Legacy models if you
   need an older entry. One click on a model picks it.
4. Set the effort with the chip beside the agent chip: it lists the model's
   levels, and its lightning button cycles the Response speed. Its tooltip
   says what the level changes: a higher one thinks longer, answers slower
   and uses more quota. In the list, a lightning mark on a model says it has
   levels, and its tooltip names them.

![Search and favorite controls in the model picker](images/model-picker.png)

[See the model picker on a phone](images/phone/model-picker.png).

- The star on a model adds it to Favorites, which then heads the column.
  Your favorites follow you on every machine you own. A paired phone or
  browser shows them but cannot change them. If a starred model is no
  longer offered by the account or its agent is not available on this
  machine, it is marked Unavailable and clicking it explains why.
- The effort scale has one notch per level the model reports, from the
  lowest to the highest. Default lets the agent pick its own level for that
  model; with OpenCode it sits beside the scale instead of on it.
- With Douane, an OpenCode model the gateway routes shows the levels the
  gateway lists for it, such as Extra high and Max, and no Effort row when
  the gateway says it takes none.
- Some Codex models, GPT 6.3 Astra for instance, offer Persistent, a level
  that keeps working on a long task instead of stopping early. Boite puts no
  time limit on a turn; an update of the agent pauses it and resumes it, and it
  goes on through an update or a restart of Boite ([updates](updates.md)).
- The lightning button goes through the speeds the model offers, such as Fast
  and Ultrafast, then back to Standard speed. Each speed shows once, in the
  app's language.
- With Douane, Codex offers the speeds supported by every subscription that
  can serve the selected model for your connection.
- With Douane, an OpenCode model the gateway routes through OpenRouter offers
  Fast (fastest providers first) and Economy (cheapest providers first). A
  change of speed applies from the next message.
- Refresh models reads the agent's list again. The list also refreshes by
  itself when you reopen the picker after five minutes, and the next time you
  open it after the agent was updated or its settings file edited outside
  Boite: the picker shows the old list at once, then the new one.
- Signing in to an account, or signing in again with another plan or key,
  reads its list at once. A new message on that account then starts on a
  model offered by the new sign-in. A cancelled
  sign-in changes neither.
- If an agent lists no models at all, Boite still asks it for the chosen
  model for a few seconds while the list loads. When it still refuses, the
  message says the agent's model list did not load: check its configuration,
  or reinstall it from Settings, Providers.
- On a phone, the agent logos form a strip above the models instead of a
  column, and the search field waits for a tap.

## Starting a conversation

The composer remembers your last selection on the same account. Until you
pick one, Claude Code starts on Opus 5.6 at the Medium level, as it does in a
terminal. Existing conversations keep their own model and effort. When Claude
Code stops listing the model of a conversation, that conversation stays on it,
you can still change its effort, and the model moves to Legacy models. Helpers and
workflow steps inherit the conversation's model unless the request names
another model or profile.

## Change during a conversation

You can reopen the model picker while Boite saves a change. The chip shows
your latest choice. If you pick several models before the first change
finishes, Boite keeps only the last choice in line. Send stays unavailable
until Boite finishes saving. If the first change fails or you leave the
conversation, Boite drops the waiting choice.

A new model or account applies to your next message. A turn that is already
running, or a message waiting in the queue, keeps the one it started with. A
message still waiting on your device to be delivered, such as while offline,
goes to the conversation's current agent and account, and keeps its own model
settings only when both still match.

Effort and speed can reach the turn that is running, from its next model
request, when the agent allows it:

| Agent | Effort during a turn | Speed during a turn |
| --- | --- | --- |
| Claude Code | Next turn | Turning fast off, yes; on, next turn |
| Codex | Yes | Yes |
| ACP agents, such as OpenCode | As the agent applies it | Next turn |
| pi | Yes | Next turn |
| DeepSeek Harness | Yes | No speed setting |
| Antigravity | Next turn for model variants. During the turn when the agent provides a separate effort control | Next turn |
| Grok, Muse Code | Next turn | Next turn |

A change never interrupts a turn. A change of permission mode applies at once;
see [Permissions](permissions.md).

The conversation shows the change. As soon as you pick another model, effort,
speed or account, a dashed line under the last message says what changes, such
as "Opus 5.5 high" to "GPT 6.3 Astra medium". Pick the previous one back and it
goes. Once you send, the line stays above that message for good, on every
device. A conversation with no message yet shows nothing.

## What carries over

| Change | What happens |
| --- | --- |
| Model, same account | The agent keeps its session. |
| Account or agent | The new agent starts a fresh session with excerpts of the conversation. |
| Back to an account used before | A valid session resumes with what it missed. |

- The excerpts cover the opening and the most recent exchanges, about 20k
  tokens, plus tool results and recent images. Older details may be missing.
  After a compaction Boite made by asking for a summary, the summary goes
  first and the excerpts start after it. When a background copy replaces the
  session, the native summary stays with that agent. A fresh session, even on
  the same account if the original session was lost, gets the same excerpts as
  without one, and any interrupted request. Switching does not compact.
  Private reasoning and past approvals do not carry over.
- When the conversation holds more than 200,000 tokens, Boite asks before an
  account switch that starts a fresh session. It switches directly when the
  other account can resume its saved session.
- An agent that cannot read images goes on with the names of the images of the
  conversation, without their content.
- The conversation, its folder and its worktree stay where they are.
- After a change of account or agent, the line in the conversation says
  "context handed over". Select it to see how many messages went in full, how
  many were shortened or left out, and their size. If your account signs out or
  is removed, choose another account or sign back in to continue.
- The line is for you: the agent is not sent it and it is not a message.

## The prompt cache

Changing the model or the effort, or turning on Fast for Claude, can make
the provider read the whole conversation again without its cache, which uses
more of your quota. When the
conversation holds more than 100,000 tokens and was measured less than an hour
ago, Boite asks first: Change or Keep as is. See [Usage](usage.md) for the
cache timer.

## Words Claude Code acts on

With Claude Code on a Claude model, typing `ultrathink` anywhere in a prompt
asks for the deepest thinking on that turn, and `ultracode` lets the turn use
workflows when your account has them. The message box colours both words.
Another agent reads them as plain words.

## Limits

- A model the account no longer offers is refused by name, including a
  favorite. A conversation already on it keeps it, and so do the
  subagents it starts.
- An ACP agent that refuses the model you picked fails the turn before it
  runs, rather than running on the old model.
- Ultrathink is offered for Claude only.

## Going further

- [Supported agents](supported-agents.md): which agents Boite runs.
- [Accounts](accounts.md): several accounts for one agent.
- [Context](context.md): context usage and compaction.
- [Usage](usage.md): tokens, cost and limits.
- See the technical reference on [model switching](internals/model-switching.md).
