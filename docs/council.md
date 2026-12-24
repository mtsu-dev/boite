# Council

Ask a council to review a plan, design or change. Members work independently
with read-only access. Each returns comments and a score out of 10. Open the
salon to read individual answers as they arrive.

Each pass counts as one round. The conversation that asked for the review
receives the answers. Tell the agent which members to ask, how many rounds
to run and what you want it to do with the results.

## Start a council

1. In a conversation, ask the agent for a council review, for example "ask a
   council to review this migration plan". You can name the models.
2. The conversation shows a council card: the members' faces, the request,
   the round or state, and Open the salon. A council you start yourself
   between two turns, such as with `boite delegate council` in the
   conversation's terminal, puts its card after the last turn.
3. When every member has answered, the agent gets one message with each answer
   and its score, then a table of scores by round. The conversation marks
   it with a "Council round" line that has its own Open the salon button,
   so the salon opens from the end of the conversation too.
4. The agent can ask the same members for another round. They review the
   whole work again from scratch. Between rounds, the salon reminds you to
   ask for another round in the conversation.

Unless you or your instructions name others, the members are one model each
from Claude Code and Antigravity at the Xhigh reasoning level, and one from
Codex at Medium. A model without that level runs at its strongest level below
it, or at its default when it has no levels. When an agent no longer offers the
model Boite picks, its newest similar model takes the seat, and the
conversation is told. A level named for one member must exist on its model, or
the council does not start.

A council needs no Git, no pull request and no code: it works on a plan, an
idea or a design choice as well as on a diff. A member reads the request and
the project's folder, not your conversation.

## Follow it in the salon

![A council in round two with earlier scores and individual replies](images/council.png)

[See the salon on a phone](images/council-phone.png).

Press Open the salon on the card or on a round's line. It opens in the right
panel on a desktop and full screen on a phone. It shows each round, each
member's answer with its score, and the table of rounds under them. A
conversation has one salon tab: opening another council's salon moves the tab
to that council, and the tab's name is the request of the council it shows.
Opening a salon from the command palette or a link opens the conversation that
started it, with the salon in its panel. A post from an earlier day shows its
date beside its time.

- Write to every member, or type `@` to address one AI. A member reads your
  message at the start of the next round, so it never changes a review under
  way.
- Close this round ends the round now. A reply still being written is
  dropped: a member keeps only the replies it finished in this round, and one
  with none is absent from it.
- Stop the council ends it. A round under way then sends nothing back.
- What you type in the salon stays there, like a conversation's draft, when
  you close the panel or restart the app. A message not sent before the
  council ended stays readable under the notice until you dismiss it.

## The scores

| Shown | Meaning |
| --- | --- |
| `7/10` | The score the member wrote |
| `none` | The member said a score means nothing for this request |
| `no score` | The member gave no score line, or finished no reply in time |

Boite never makes a score up and runs no summary of its own. What a member
writes is an answer to read: it approves nothing in your place.

## How read-only is kept

| Agent | Read-only by |
| --- | --- |
| Claude Code, Codex, Muse Code, Grok, OpenCode, OpenCode 2 | Plan mode |
| Antigravity, Hermes Agent, Mistral Vibe | Boite refuses every permission it asks |
| pi | Only the instruction to change nothing |

Each member is also told to change nothing and start no subagent. OpenCode's
plan mode refuses edits but allows every command, so only that instruction
holds its commands back. A warning says so whenever read-only is weaker than
plan mode.

## Limits

- 2 to 6 members. Each round has 30 minutes by default, 1 to 120.
- Each member can have its own reasoning level and a short text only it reads,
  and the same provider can sit more than once
  ([technical reference](internals/council.md#start-a-council)).
- The request and each update hold up to 12,000 characters.
- A member that is not installed or cannot run refuses the whole council.
  Boite never swaps in another model for one you named.
- A member past the time loses the reply it was still writing and keeps only
  the replies it finished in that round. One with none is absent from that
  round and asked again in the next.
- Only a top-level conversation starts a council: not a subagent,
  an archived conversation or one whose subagents are paused.
- Stopping the conversation's subagents or archiving it stops a round under
  way.
- Deleting the conversation deletes its salons with it. Undoing the delete
  brings them back.
- An update, a restart or a crash of Boite lets a running round go on. If you
  close Boite during a round, its members stop, and the agent reads what became
  of it with your next message.

## Going further

- [Subagents](subagents.md): handing work to one child at a time.
- [Workflows](workflows.md): plans of many steps.
- See the technical reference on [council](internals/council.md).
