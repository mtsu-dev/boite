# BoiteOS host access

A mochi on BoiteOS that needs administrator access to the machine (a full
data disk, a stuck service) asks the owner on a card. The owner grants it for
15, 30 or 60 minutes, or refuses. BoiteOS's daemon holds the grant and runs
each command; Boite asks, answers, and follows every command into its journal
so the owner sees it on the card. Owner: `packages/core/src/host/`.

## Who may ask, who may grant

- A mochi asks only when its profile has `hostAccess`, the switch "May ask
  for access to this machine". Only the owner's own save turns it on or off
  (`AgentStore.saveProfile` with `owner`, which `agents.profile.save` passes
  for the owner and a paired device). An agent cannot call that method, a
  settings card cannot carry the key, and every other save keeps the flag as
  it was.
- The request comes from the mochi's own session thread: never a subagent's
  thread, an entrusted conversation or an ordinary one. The machine must have
  the agents socket (`BOITEOS_AGENTS_SOCKET`, else `/run/boiteos/agents.sock`).
  Each failed condition is one refusal line.
- `host.answer` is the owner's: the app, the owner CLI or a paired device.
  `access.ts` keeps it out of the agent methods and `PLUGIN_CLOSED` closes
  `host.` to plugins; `HostAccess.answer` refuses any other principal again.
- One pending request or open grant per thread.

## The agents socket

One JSON line per request, `{"op":"host","host":{"do":...},"accept":"application/json"}`,
answered by LF-terminated JSON lines (`host/agents-socket.ts`, no shelling
out). Boite sends `open-request` (`boite_thread`, `minutes`, `reason`),
`grant` (`id`, `minutes`, `by`: the card's request id), `deny`, `revoke` and
`follow`. A reply is read under `host` or bare; an object with a string
`error` is a refusal, worded by its `why`.

`follow` stays open: `open`, then a `run` line before each command starts and
an `exit` line when it ends, then `close` with the reason and the report of
watched files changed. The follower attaches right after `grant`, before the
agent is told, since BoiteOS runs no command without one. Boite answers each
`run` line with `{"ack":<n>}` on the same connection once the command is in
its journal; BoiteOS starts command `n` only after that ack. A line the
journal refuses is not acked, so its command never starts. Acks are the only
lines Boite sends back.

The journal's `host.run` event holds the argv and the working directory
whole, as BoiteOS runs them (it takes up to 1024 arguments and 32 KiB); a
`run` line whose argv is not a list of strings is not stored, so not acked.
Only the card shortens a command, to 200 arguments and 4000 characters, and
marks it `argvCut` ("Shortened" on the card).

`n` numbers each attempt and is never reused on a stream; numbers may skip.
BoiteOS runs one command at a time and writes the exit of each that started,
so a `run` with no `exit` before a later `run` never started: the card marks
it `noExit: 'not_started'` ("Not started"). At the close, a command still
without its exit is `not_started` when the report counts no more commands than
the exits received, else `unknown` ("No result"). Neither counts in the
commands the agent is told about.

`open-request` facts carry up to 10 alerts and `alerts_more`, the count left
out; the card shows it as "+N more" after the alerts.

## The card and the journal

The card is a `host-access` message part drawn in a new assistant message of
the running turn, or under the last one. Its state (`HostAccessCard` in
`contracts/src/host-access.ts`) moves from `pending` to `open`, `denied`,
`expired`, `withdrawn` or `closed`. Each change rewrites the part
(`message.part`), writes a `host.*` journal event (`host.request`,
`host.grant`, `host.deny`, `host.run`, `host.exit`, `host.open`,
`host.close`, `host.close_failed`, `host.expire`, `host.withdraw`,
`host.withdraw_failed`) and emits `host.updated`. The
card keeps the last 50 commands and the last 2000 characters of each output
tail. The pending and open cards are kept in the `host:cards` setting.

The agent is told by a message: granted (with how to run a command and how to
close early), refused, expired, and closed with the reason and the counts of
commands and failures Boite saw.

## Closing

- The owner, a paired device or the thread's own mochi calls `host.close`:
  a pending request is withdrawn, an open grant revoked. The card takes
  BoiteOS's close line and report when it comes within 5 seconds.
- A revoke BoiteOS refuses, or a socket that does not answer, closes
  nothing: `host.close` answers `closed: false` with the reason, the open
  card shows "Could not confirm the close" (`grant.closeError`, journal event
  `host.close_failed`) and keeps Close now, and the agent is told nothing.
  The card closes when BoiteOS's close line comes or the stream ends.
- A withdrawal BoiteOS refuses or leaves unanswered does not withdraw the
  request either: `host.close` answers `closed: false` with the reason, the
  pending card shows "Could not confirm taking this request back"
  (`withdrawError`, also in `host.updated`; journal event
  `host.withdraw_failed`), and the request waits for an answer or its 30
  minutes again.
- A request whose answer was under way when its time came, and failed,
  expires at once.
- A stream that ends with no close line: Boite revokes and closes the card as
  `stream_ended`.
- A core that starts with a card still open revokes it and closes the card as
  `core_restart`, with no report; a pending card waits again until its 30
  minutes are up.
- Archiving the thread closes its request or grant.

Push: a pending card asks for an answer (`questions`), without its reason; a
closed grant that changed a watched file says which.

## The app

`HostAccessCard.svelte` draws the part. A pending request or an open grant
stands over the composer (`ThreadDecision`, counted by `questionsWaiting`),
with a line in the timeline that brings it up; once it is denied, expired,
withdrawn or closed the timeline keeps its receipt with the reason, the
counts and the changed entries. The store (`lib/store/requests.svelte.ts`)
reads `host.list` on connect, merges `host.updated` (a request it has not
seen is read whole with `host.status`, since the event carries no reason or
facts), and answers with `host.answer` and `host.close`. Allow is never the
focused button and the duration starts on the agent's suggestion. The switch
is `AgentHostAccess.svelte` in the mochi's settings, saved at once.

The fake client has no agents socket. On `?fake=1&host=1` it seeds Keeper,
a mochi with the switch on, and its pending request, and answers
`host.answer` and `host.close` with three scripted commands
(`lib/fake-client/host-access.ts`); `host.request` stays refused there.
`tests/e2e/host-access.test.ts` walks the three states on a desktop and a
small phone.

## CLI

```sh
boite host request "<reason>" [--for 15|30|60]   # a mochi; returns at once
boite host status                                # this conversation's card
boite host close                                 # close it now
boite host list                                  # the owner: every card
boite host close <thread>                        # the owner
```
