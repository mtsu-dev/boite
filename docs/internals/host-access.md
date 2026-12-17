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
agent is told, since BoiteOS runs no command without one.

## The card and the journal

The card is a `host-access` message part drawn in a new assistant message of
the running turn, or under the last one. Its state (`HostAccessCard` in
`contracts/src/host-access.ts`) moves from `pending` to `open`, `denied`,
`expired`, `withdrawn` or `closed`. Each change rewrites the part
(`message.part`), writes a `host.*` journal event (`host.request`,
`host.grant`, `host.deny`, `host.run`, `host.exit`, `host.open`,
`host.close`, `host.expire`, `host.withdraw`) and emits `host.updated`. The
card keeps the last 50 commands and the last 2000 characters of each output
tail. The pending and open cards are kept in the `host:cards` setting.

The agent is told by a message: granted (with how to run a command and how to
close early), refused, expired, and closed with the reason and the counts of
commands and failures Boite saw.

## Closing

- The owner, a paired device or the thread's own mochi calls `host.close`:
  a pending request is withdrawn, an open grant revoked. The card takes
  BoiteOS's close line and report when it comes within 5 seconds.
- A stream that ends with no close line: Boite revokes and closes the card as
  `stream_ended`.
- A core that starts with a card still open revokes it and closes the card as
  `core_restart`, with no report; a pending card waits again until its 30
  minutes are up.
- Archiving the thread closes its request or grant.

Push: a pending card asks for an answer (`questions`), without its reason; a
closed grant that changed a watched file says which.

## CLI

```sh
boite host request "<reason>" [--for 15|30|60]   # a mochi; returns at once
boite host status                                # this conversation's card
boite host close                                 # close it now
boite host list                                  # the owner: every card
boite host close <thread>                        # the owner
```
