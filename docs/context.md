# Context, queued messages and side questions

Open the ring beside the message box to check how much of the conversation
the agent can still read. [Compact it](#compact-the-conversation) to make
room, [queue a message](#queue-a-message-while-the-agent-works) to steer the
task or [ask a side question](#ask-a-side-question) without adding it to the
conversation.

## Read the context meter

The context ring appears at the right of the message bar after you send
the first message in a new conversation. You can open it before the agent
reports its first measurement. From 70% used,
it also shows the percentage of context left, when the message bar has room
for the words. Hover it, tap it, or press Enter or Space on it to
see the exact counts:

- The share used, and the tokens available before the model's limit, or before
  auto-compaction when you set a token limit. Past that limit, the line says by
  how many tokens.
- Input, Cached input and Output, when the agent reports that breakdown.
- Compactions and Messages sent in this conversation. Messages sent counts what
  you sent: not compactions, nor the repeats of a loop or a goal.

The numbers come from the agent itself: Boite never estimates them. The ring
stays empty, a plain outline, until the agent sends a first measurement. After a compaction, on
every agent, the ring drops at once to what the agent reports is left. An agent
that reports nothing yet leaves the ring empty, its hover text saying the
new size is not measured yet, until its next answer measures it. When Claude uses
a server tool such as its advisor, the meter shows what the main model saw on
its last pass. On a Claude conversation, `/clear` empties it at once, and What the agent sees opens the system
prompt and tool definitions of the last request, with an estimated size.

## Compact the conversation

Compaction replaces the history with a summary, so the next turn starts
smaller. A compaction can count as usage.

1. Open the context meter.
2. Press Compact context. The line under it says what it does.

The button is off while a turn runs and before the first message. An agent
with no compaction of its own, such as Antigravity, is asked for a summary
instead: its next turn starts from that summary and the messages after it. Stop cancels it. A compaction shows in
the chat as a Compact context note, then a line with the token counts before and after. It is not a message of
yours: `/undo` passes over it. When the conversation is still
too short to summarize, or was just summarized, a line says so and nothing changes.

### Automatic compaction

Open Settings, System. Under Compaction defaults by agent type, choose
Common for shared defaults or select Conversations, Subagents or Mochis.
Automatic compaction lets you set a token limit and choose idle moments.

![Automatic compaction and idle moments in System settings](images/settings-advanced.png)

By default, automatic compaction is on and Boite selects only Before the
prompt cache expires under Idle moments. If you turn it off, each agent
keeps its own behavior.

| Setting | What it does |
| --- | --- |
| Token limit | Compacts when the context reaches it, from 1,000 to 10,000,000 tokens. |
| As soon as the agent has finished | Two seconds after an answer that left nothing running. A message sent right after waits. |
| While the agent waits on background work | After an answer that left a command or a monitor running. |
| Before the prompt cache expires | One minute before the provider drops the cached conversation, from its smallest context and on a cache that lives long enough. |
| Smallest context compacted before the cache expires | Below it, that moment leaves the conversation alone. 100k by default; Any size turns the floor off. |
| Shortest cache compacted before it expires | A conversation whose prompt cache lives less is left alone by that moment. 1 h by default, so Claude's 5 minute cache and OpenAI's 30 minute one wait for your next message; Any lifetime compacts before every cache. |

- With a token limit, As soon as the agent has finished and While the agent
  waits on background work wait until 80% of it, and at least 64,000 tokens.
  Before the prompt cache expires does not depend on the limit, only on its
  own smallest context and shortest cache.
- Compaction defaults by agent type keeps separate settings for
  Conversations, Subagents and Mochis. Each uses Common until you turn on its
  Customize switch, such as Customize Subagents.
- Claude summary instructions replaces the summary prompt of Claude.
  `/compact` followed by your own instructions wins over it.
- Automatic compactions wait while a goal or a loop is active.
- On a phone connected as the owner, Automatic compaction is a card under
  [Settings, System](images/compaction-phone.png).

Background compaction is off by default. In Settings, System, select the
machine and turn on Background compaction under Automatic compaction.
Use the common setting or customize it for each conversation type. An
automatic compaction then runs on a copy of the session when one can start,
and otherwise compacts the conversation as usual. With a copy,
no compaction shows in the conversation, which stays free and takes the
summary once it is ready, behind a small divider. With a token limit, the copy
also starts once the conversation reaches 85% of it, while you keep working. It works with Claude, and with Codex through a subscription gateway;
Codex signed in directly uses its own once it knows the context window and
has a token limit. Until then, Boite can still make a copy. OpenCode 2 uses
its own. Copies spend the same account and are not counted in usage.

### Resuming after a long pause

When you write to a conversation of 60,000 tokens or more after the provider
dropped its cached copy, the agent would read the whole conversation again
at the full price. Before sending, Boite asks:

- Compact, then send: the conversation is summarized first, and your message
  goes as soon as the summary is ready. This turn costs a little more, every
  later one less. If the summary fails, your message waits in the queue above
  the box: send it from there, or compact again, then send it. Send now goes without waiting
  for the summary.
- Send as is: the message goes now, with the whole conversation.
- Cancel: the message stays in the box.

If another device compacts or writes to the conversation while the question
is open, your answer sends the message as is: there is nothing left to
summarize first.

Tick Remember my choice on this device to stop the question. Settings,
General, In the conversation, Resuming a long conversation changes or takes
back that choice; on a phone the same row sits in the Conversations page.
Boite does not ask for an agent that cannot compact, for a command, or when
the message goes to another model or account: the summary would come from the
old one.

### When compaction cannot help

Claude Code stops a turn when three compactions in a row refilled the context
to its limit within three turns ("Autocompact is thrashing"). What every
request carries is then too big for a summary to shrink, most often an
instruction file such as `AGENTS.md` or `CLAUDE.md`. The error names each one
over 40,000 bytes in the conversation's folder and its parents. Boite does not
resume such a turn by itself, since a resume fails the same way. Shrink the
named files, or raise the token limit, then write to the conversation.

## Queue a message while the agent works

1. Press Enter while a turn runs. The message waits above the box with a
   dashed outline.
2. The agent receives it after its next tool when it supports live input.
   When Claude is waiting on a single long shell command, Boite moves that
   command to the background after a few seconds so Claude can read your
   message right away while the command keeps running, and wakes Claude
   once the command finishes. For Antigravity and other ACP agents without
   live input, Boite waits for the tools in progress to finish, then starts
   a new turn in the same conversation. When the current turn needs to
   finish first, the message goes out at its end.
3. To change it, press Up in the empty box or click it. The box shows
   Editing a queued message above it; Escape puts the message back in the
   queue unchanged, without stopping the turn.
4. To send it now, press Send now or Enter in the empty box. This stops the
   current turn.

Escape stops the current turn. When Escape first closes a menu or a popover,
press it again to stop. While you answer an agent's question, Escape stops
nothing: Skip and the stop button still end the turn. On a phone, Enter writes a new line and the send
button sends. When the machine is offline, your messages wait on the device
and go out in order once it is back.

## Goals and loops

- `/goal <objective>` keeps the agent working, turn after turn, until it says
  the objective is reached and verified. See [Goals](goals.md).
- `/loop 2 <prompt>` runs the prompt twice, from 1 to 1000 times.
- `/loop 5m <prompt>` repeats it 5 minutes after each finished turn. Use `s`,
  `m` or `h`, from one second to 24 hours. A loop needs a count or an
  interval. Each of its turns shows as the command with that count or
  interval, such as `/loop 2x <prompt>`.

Both work with every agent and keep running when you switch conversations or
close the app. The bar above the box can pause, resume or remove them;
removing one also stops the turn it is running.
While a turn of a loop runs, the bar's Stop the turn and pause the loop
button is its one stop; Escape does the same. Both go on through an update or
a restart of Boite. After you closed Boite, or when it was stopped for more
than an hour (Go on by itself after an outage, in Settings, General, changes
that), press resume to continue. Archiving the conversation pauses
them. Undoing a loop's turns takes them off its count: a finished loop waits
paused, ready to resume, and putting the turns back returns them.

In a Claude conversation, a job Claude schedules for itself keeps it running
after the turn until the job is over or removed. Stop or archiving the
conversation ends it.

## Ask a side question

In a Claude Code or pi conversation, type `/btw <question>` to ask something
while the agent keeps working, even while it waits for input.

- The answer shows above the box. Escape or the close button dismisses it.
- It does not enter the conversation or change the context meter.
- Fork opens a new conversation that starts from that answer.
- Side questions take text only and need the machine online. Other agents do
  not offer `/btw`.

## Edit a sent message

Edit a message you sent to replace it and everything after it. Boite also
restores the files the removed turns changed, unless something else edited
them since or another agent still works in the folder. The line above the box
says so while you edit, and a Files restored notice counts the files that came
back once you send. File backups cover the
newest 50 turns of a conversation, and are deleted once it has been archived
or marked Done for more than seven days.

A Git operation that moved HEAD during the removed turns, such as a pull, a
merge, a rebase or a checkout, is not undone. The files it changed stay as it
left them, and Boite restores only the agent's own edits, including commits the
agent made. A file that both the Git operation and another edit changed is left
as it is, and a "Files left as they are" notice names it. So is a file you save
in the moment after a turn ends, before Boite has copied what it left.

Claude Code, Codex, Muse Code, pi and DeepSeek Harness can resume their saved
sessions when the edit keeps a completed turn with its session history. Other
edits carry the retained conversation into a new session.

To take back only the last exchange, type `/undo` in the empty box once the
agent has finished and nothing is queued. Boite removes your last message and
everything after it, restores the files those turns changed as an edit does,
and puts the message back in the box: Send runs it again, and clearing the box
leaves it out. With nothing to take back, `/undo` says so and sends nothing to
the agent; so does `/redo`.

Changed your mind? Until you send another message, Boite keeps what `/undo`
removed. Click Put back on the notice that follows, or type `/redo`, to put
back the same answer and the files as it left them; the message leaves the
box again. If you edited one of those files since, Boite names it and changes
nothing. A restart of Boite also ends the way back.

## Going further

- [Models](models.md): what carries over when you change model.
- [Usage](usage.md): tokens, cost and the prompt cache timer.
- [Goals](goals.md): start, pause and resume an objective.
- See the technical reference on [context](internals/context.md),
  [prompt cache](internals/prompt-cache.md).
