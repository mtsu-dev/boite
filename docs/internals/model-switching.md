# Changing models in a conversation

The composer picker can select another provider or account in an existing
thread. The conversation, draft, working directory and worktree stay in place.
The selection applies to the next prompt accepted by the core. An already
running or queued turn keeps its account and model.

Effort and speed also reach the turn that is running, where the agent has a
way to take them: they hold for the model requests that turn has not sent yet,
and the turn's recorded settings follow. A change the agent cannot take stays
on the thread for the next turn. It never interrupts or restarts a turn, and a
selection that also changes the model or the account waits for the next turn
whole. A queued turn keeps what it was accepted with.

| Agent | Effort during a turn | Speed during a turn |
| --- | --- | --- |
| Claude | next turn | off at once; on with the next turn |
| Codex | `turn/settings/update`, from the next request | same request, as the service tier |
| ACP agents | `session/set_config_option`, as the agent applies it | none in the protocol |
| pi | `set_thinking_level`, from the next model call | none |
| dsh | `agent.model.select`, from the next model call | none |
| Grok, Muse, Antigravity | next turn | next turn |

Claude CLI 2.1.357, checked on 2026-12-24 against an endpoint that records
requests: `applyFlagSettings` accepts another effort during a turn, and every
later request of that turn still carries the one it began with. So the turn
keeps saying that one, and the next turn has the new one. With 2.1.291, on
2026-10-07, answers went from `fast` to `standard` after the switch off.

Codex 0.179.0, checked on 2026-12-24 the same way: the second request of the
turn carried the new `reasoning.effort`. Codex needs the `step_model_switching`
feature on the thread and the `experimentalApi` capability, which Boite sets; a
Codex without them, or a model that its own list does not have, refuses once
and keeps the next-turn behaviour. OpenCode 1.18.35 answered the
option change during a tool call and finished its prompt. pi was read in
source (`pi-agent-core` 1.0.4), not run. Grok takes its effort inside
`session/set_model`, untested during a prompt; Muse and Antigravity have no
call for it.

An ACP agent that refuses the model a turn asks for, or lists a model option
without that value, fails the turn before its prompt with a `thread.model:`
error; the prompt never runs on the model the session was already on. The next
turn asks again, so a model the agent takes later runs. The agent's own model
needs no call, and an agent with no model option at all keeps its own. A
refused effort stays one warning in the log. Grok takes the model and the effort
in one `session/set_model`: when it refuses the pair for a model the session
does not run yet, the core asks for the model alone, so only a refused model
fails the turn.

Claude cannot be trusted to switch fast mode on in a running process. The
setter is accepted and `getSettings` reports `fastMode: true`, yet on a Max
account without extra usage the CLI kept answering at standard speed, while a
process launched with the setting answered fast. The `init` frame the CLI
re-emits after the change is the only report: unless it says `on`, the next
turn resumes the session on a new process launched with fast mode.

Permission modes apply as soon as the user selects them, including during a
running turn. Claude and compatible ACP agents receive a native live setter.
Agents with launch-time permissions, including Codex, are interrupted and
automatically resumed with the new mode inside the same Boite turn. No new
user message is added. Changes during a restart use the latest selected mode;
Stop cancels the resume. A command already running may be interrupted by that
restart. Pending tool approvals follow a mode applied live; business questions
still require the user's answer.

A compatible model change on the same account follows the driver's existing
model-switch path. Changing accounts starts a fresh session on the new
account, with context from the journal, and keeps the session left: each
account of a thread holds at most one ([switching back](#switching-back)). When the account signs out or is removed, the next turn waits for
[the user to reconnect or choose an account](accounts.md#a-conversation-stays-on-its-account).

## Agent requests

`agent.model` changes the next selection. A model of the target's current
provider stays on its account. Another provider's model runs on one of that
provider's connected accounts (not `unauthenticated` or `error`) on which the
target's mochi routes and account grants allow it: the only one, or the one
`account` names. Several candidates without `account`, none, or an `account`
outside them are refused with the candidate ids; nothing is picked silently.
Such a change always asks the owner (approve once or keep, never a reusable
grant), names the account, and says when it is billed per token (`auth.kind:
'api-key'`). It applies through the owner's account switch (`threads.update`
with `accountId`): a fresh session with context from the journal, the session
left kept. At settlement the account must still be connected and the target
still on the account it was asked on. A request uses the target account's
model catalog, keeps a compatible speed and defaults to the new model's own
effort. The caller can name itself, a direct delegate
or another thread in its local coordination directory. A mochi's allowed
routes still apply. The general picker method stays closed to agents.

The core and fake client share `AgentModelRequests`. They hold one request
per target in memory until the source and any running target have succeeded.
A card in the source asks the owner to approve once, decline, or allow the
same source to change this target again. Only self and direct delegates can
get that grant. The parent and child can each hold a grant for the child.
Agent changes on the same account preserve both grants. A change to another
account ends both: they were given for the account the child leaves, and the
new one may be billed per token. A manual selection on the child revokes
both, while a manual selection on the parent revokes the parent's grant.
Dropping speed or risking a warm cache always needs a new approval.
A restart drops requests and grants.

At settlement and again at approval, the core checks reach, account,
selection revision, latest turn and last user message on both sides.
A later conversation turn (including compaction) or a correction within the
same turn cancels the request. A direct delegate that stops or fails after
the request keeps it: the change then applies at once after any approval,
before `delegate resume` continues the delegate (`AgentModelRequests.resuming`
holds that continuation until the card is answered; a Stop of the delegate
meanwhile cancels that held continuation). A delegate whose turn is stopping
accepts a request; a source whose own turn is stopping is refused.

`now: true` (`boite thread model --thread <child> --now`) is only for a direct
delegate. It does not wait for the source's turn: approval comes first, then
the delegate's running turn is stopped (`ModelSwitches` in
`packages/core/src/delegation/model-switch.ts`). A queued turn carries someone's
input: it runs, and the change waits for it. That stop is no result for the
parent. Once the turn ends the change applies, and the parent sends the
delegate a continuation note naming the model it now runs on; the note does not
count toward the hourly message limit. A refused or dropped change still sends
the note once the stopped turn has ended, naming the unchanged model; a request
the parent files meanwhile takes that note over and applies first. A stop the
scheduler cannot send yet is tried again when the change next settles. A Stop by
the owner or the parent stays final: the delegate gets no note, and a request
on a turn already stopping waits for that turn to end (the answer carries
`stopping`). An idle delegate switches at once. A switch that could not apply
is refused with the reason.

A cache keepalive leaves the
conversation snapshot intact. An approval during a ping waits for settlement
and goes through the checks again. A failed or stopped ping, including one
interrupted to deliver a result, cancels the pending change before settlement.
An already stopped or failed target can receive a new request without
resuming its last turn.
The synchronous write uses the thread store without automatic quota resume.
The card answer never enters the prompt queue. The next turn records the
ordinary switch divider.

## Starting a conversation

The composer remembers the last selection on the same account. Existing
threads keep their selection. A first send probes the account when needed.
The retired per-provider overrides have no effect on a new draft.

Before the first choice, Claude starts on Opus 5.6 at medium effort, Codex
on GPT 6.3 Astra at medium and Grok on Grok 4.7 at high (`BUILT_IN_MODELS` in
`packages/ui/src/lib/model-defaults.ts`). Each built-in entry carries the
effort scale its agent reported, so the composer offers reasoning levels
before the account's catalog is read; the catalog's entry replaces it once it
arrives. Claude then takes the default level of that entry, which
[follows Claude Code](providers.md#the-models-probe).

A model or a level somebody chose is never moved to a new built-in one: a
client keeps its last selection, and threads, subagent profiles, routines and
mochis keep theirs. A saved selection on a former built-in model
(`FORMER_BUILT_IN_MODELS`) moves to its replacement only once the account's
catalog no longer lists it, and keeps its level when the replacement has it.

## Picker and favorites

The picker hides unnamed `default` and `auto` entries while retaining them in
the provider contract for existing sessions. It lists named models by family
tier and numeric version, with legacy models folded away. This is a display
heuristic, not a benchmark ranking.

Each model has a star. The first provider-rail entry, Favorites, contains only
starred models. One list serves every machine and every client of the owner:
each core keeps a copy in its settings (`modelFavorites`), and each client
caches it in local storage (`boite.model-favorites.v2`) with the time it last
changed. When a client reads a machine's settings, the later list wins: it
takes the machine's copy when that is newer and writes its own to every
machine it controls that holds an older one. Two lists of the same time are
ordered by content, a client never writes the same list twice to one machine,
and the core itself ignores a list older than the one it stores, so two
clients writing at once leave the later list. A star sets the time past the
newest list seen, so a computer whose clock runs late still wins with it.

A favorite names its account by label, since account ids differ between
machines. A machine shows it when its provider is on there, on the account with
the same label, else on the account the picker would use for that provider.
The same model starred on two accounts shows twice with their labels on a
machine that has both, and once on a machine where both land on one account;
unstarring that row removes both stars. Favorites of the earlier per-device
list are joined to each machine's list on the first start after the change,
named by the label of the account they were starred on. One whose account no
connected machine has keeps its model without a label, and the old list is
removed only once every entry has joined. A star or unstar made before a
machine's settings arrive is applied again over its list when it joins, so an
unstarred model does not come back with it. A paired phone or
browser reads the favorites and shows their stars, but cannot change them: the
core keeps `settings.set` for the owner.

Selecting a dynamic favorite checks the account's current model list; a
removed model is refused explicitly.

Account selection reads that account's catalog before applying its model.
While the read is pending, model and account rows are disabled and the refresh
icon spins. Closing the picker or changing its owning machine, connection or
conversation invalidates the pending choice before it can update another view.

The reasoning popover has one notch per level reported by the selected model.
Dragging previews the level and saves on release. Arrow keys, Home, End and
the dots select the same discrete values. The compact panel shows the model and
current level centred above the track. The track reaches the thumb and lights
up as the level rises: more of the accent, a brighter end at the thumb and a
wider halo. Switching a fast mode on sends speed lines across the popover from
right to left while the level's name slides in with a trail; the second tier,
Ultrafast, sends about twice as many, longer and quicker. Reduced motion skips
them. Ultrathink belongs only to Claude and is offered when its SDK reports
adaptive thinking.

Claude Code also acts on two words typed anywhere in a prompt: `ultrathink`
asks for the deepest thinking on that turn, and `ultracode` opts the turn into
the Workflow tool when the account has workflows. When Claude Code runs a Claude
model, the composer and the sent message draw them apart, `ultrathink` in the
spectrum and `ultracode` in the accent. Another harness, or Claude Code routed
to another model, reads them as plain words, and they stay plain there. `ultraplan` and
`ultrareview` run on claude.ai and are not
available through the SDK.

Model catalogs persist in client storage, scoped to the core endpoint and data
directory and checked against the current provider/account records. Opening an
agent shows the cached list immediately while discovery runs in the background.
With no cached list, the column shows loading rows and the reading line until
the first answer lands. Claude ships no model catalog and never offers descriptor
placeholders after a failed read. An empty catalog offers a refresh instead.
Paired phones can discover and refresh the same account models and ACP effort
metadata as desktop clients, without access to provider or account configuration.
Reopening the picker after five minutes asks the core to revalidate that
account's catalog in the background. After a reload, the core can confirm
a list from its own cache while the picker shows the local copy. A manual
refresh waits for discovery. A draft validating a saved choice follows that
refresh if it supersedes the lookup. A late lookup cannot replace a newer
catalog. A saved list alone cannot confirm the effort scale for a resumed turn.
These reads update the displayed models and their legacy flags without changing
per-provider defaults.
Before creating a thread with a named model, the composer awaits the owning
core's catalog even when the client already has cached rows. A restarted remote
core reads the agent's models first; a core with a catalog reuses it. The selected
model, effort and speed are preserved, and a failed read leaves the draft unsent.
The core also discovers missing native metadata before creating a thread or
changing its model, effort or speed, so a client need not open the picker first.
Renaming a stored thread or changing its permission mode preserves its already
validated selection without discovery. Its next turn keeps the stored effort
and speed when the core has not read their scales since restarting.
Concurrent manual refreshes share one probe. If only the client has a saved
list, a refresh during the first lookup can queue a second read. The client
cannot tell whether the pending lookup will return a cached answer.
A failed read keeps the visible list and backs off for five minutes.
The refresh button can retry immediately.
Each provider column has a compact search field matching names and ids. Search
includes legacy models directly in the main results, without opening a submenu.
Long lists retain prefix groups and a bounded first page; search reaches every
model. Desktop focuses the field when opened, while phones wait for a tap.
The menu floats without changing the page layout. It prefers the space below the
composer and flips above when needed. On desktop, provider logos sit in a
narrow left column, with names in tooltips. On phones, they form a horizontal
strip above them. The frame keeps the same size when switching providers or
favorites, limited by the available viewport space. Models scroll independently
below the provider name and account chips. Legacy models open in a
side submenu, with a left-side or in-viewport fallback on narrow screens.
Both menus use the browser's top layer so the composer's glass or Grain blur
cannot offset or clip them. Pointer-click checks cover both materials.
Favorites use a single row; an inline account label only distinguishes the same
model starred on different accounts.

Claude aliases use their resolved id and versioned native name. Default aliases are
filtered before deduplication so they cannot hide the named Opus row or its Fast
capability. Native discovery replaces the descriptor list rather than adding
older descriptor ids. Models without an explicit legacy classification stay in
the main list, including models found on a manual refresh; the legacy submenu
appears only when the list contains explicitly classified legacy entries. A
Claude model a conversation kept after the CLI's list dropped it is one: the
core [reads its own row](providers.md#the-models-probe), so its effort still
changes there, and an agent may change the effort of a conversation on it.
Capabilities absent from native discovery remain absent instead of inheriting
another model's settings.

The lightning button beside the effort chip cycles through the model's advertised speeds and
back to standard. Codex uses its per-model `serviceTiers` list, including Fast or
Ultrafast only when listed, and sends the selected id as `turn/start.serviceTier`.
Claude uses `supportsFastMode` and session-scoped `settings.fastMode`; a warm
CLI applies changes through `applyFlagSettings` before the next prompt. If the
CLI refuses the setting or keeps fast mode off, that turn resumes on a new
process. Older Codex catalogs use
`additionalSpeedTiers` when `serviceTiers` names no tier beyond the standard
one. A catalog that sends both names each tier twice, `priority` and its old
id `fast`: `normalizeSpeeds` keeps `priority` alone, a choice saved as `fast`
is sent and shown as `priority`, and the tier names come from the app's
strings (`effortLevels.priority`, `ultrafast`, `flex`), not the catalog's
English label.
Native tiers cycle Fast before Ultrafast regardless of catalog order. When no
native tier is advertised, a listed model and its `-fast`, `_fast` or `:fast`
variant share the lightning control, as do `ultrafast` variants. Both ids must
come from the same provider and account. Switching variants changes the model
id with no service tier and preserves an effort both models support.
Other model/account changes clear speed and effort. Schema 10 stores `threads.speed`,
and each accepted turn freezes it with the other execution settings.

Device appearance and WebView material rules are documented in
[development](development.md#ui-spacing-and-motion).

## Context transfer

The first prompt carries historical user and assistant text, tool outcomes and
recent images before the current request. It excludes private reasoning and
past approval grants. Each provider keeps its own system instructions and tools.
The assembled context never becomes an extra user message in the timeline.
New answers identify their model. Old turns without execution metadata do not
guess an author.

Transfer uses bounded excerpts, not an additional model-generated summary. It
retains up to 12,000 characters of opening exchanges and 64,000 of recent
exchanges. Individual entries are capped at 12,000 characters with beginning
and end preserved. Gaps are identified to the receiving agent. These are
transport bounds, not token estimates. Some old details may be absent; the
journal remains unchanged.

A gap names what it left out. The line that counts the omitted messages lists
the newest 20 of them by role and id, oldest first, with the command that
reads one, `boite threads read <thread> --entry <id>`, and says that reading
them is optional. A thread reads its own entries whatever its coordination
settings. The line takes at most 1,600 characters, reserved out of the 64,000:
the recent exchanges fill 62,400. On a thread of 80 messages of 3,000
characters, the prompt goes from 73,190 characters with a bare count to 70,591
with 20 messages named (`continuation.test.ts`, 2026-11-13). The exchanges
after a compaction made ahead and after a switch back name theirs the same way.

Tool output has its own, smaller budget so the conversation's text keeps the
room: a call carries the head and tail of its output up to 1,000 characters,
and one message all its calls' output up to 3,000, newest call first. A call
past that keeps its name and status. A cut output names the command that reads
it back, `boite threads read <thread> --entry <message> --tool <call>`, which
pages 16,000 characters at a time and reads only the thread's own tool calls.
On a 100-turn (200-message) bench thread with one 64 KiB tool result per answer, one
answer goes from 11,965 to 1,168 characters and the history keeps 123 messages
instead of 11 (`bench/continuation.ts`, 2026-11-07).

A thread whose last context reading is over 200,000 tokens asks before it moves
to another account: the receiving agent gets these excerpts, not what the old
session held. A native compaction's summary is not part of them; after a
[compaction by summary](context.md#compaction-by-summary) the stored summary
goes first and the excerpts start after its divider. A model change
inside one account keeps its session.

Moving a thread to another project uses the same transfer on every driver but
Codex, whose resume takes the new folder and keeps its session. The seeded
prompt says the thread moved during the conversation and that the latest move
note names the folder it works in now ([moving a thread](development.md#moving-a-thread)).

Keeping the session does not guarantee prompt-cache reuse. Model and effort
changes can alter the request prefix. Inside one account, the UI asks before
such a change when the last context reading exceeds 100,000 tokens and is less
than an hour old. Native Codex speed-only changes and Claude's return to
standard do not ask. Enabling Claude Fast remains conservative because the
client cannot know whether the CLI has already sent its Fast header. Unknown
providers and speed variants that change the model ID retain the warning.
This is a recency rule, not a cache invalidation detector;
[cache lifetimes](prompt-cache.md) can differ. An account change uses the
history-transfer warning above instead.

Historical images use what the current prompt's attachments leave of one
turn's limits: 50 images and 10 MB together (`ATTACHMENTS_PER_TURN`,
`ATTACHMENTS_TOTAL_MAX_BYTES`). The current prompt's attachments take
priority at their normal resolution. Boite selects the most recent historical
images within the space left, then sends them in chronological order at up to
1,280 by 720 pixels. The agent receives the full-resolution file paths and
can read those originals when it needs more detail. An image that cannot be
previewed goes as a file reference. An image-incapable destination refuses
continuation of an image-bearing history explicitly.

## Switching back

A thread that returns to an account it ran on resumes the native session it
left there, when that session can come back: same provider, same folder, the
turn it ended on still in the journal (an edit or rewind before it removes
it), and the exchanges since then within the 62,400 characters of recent
history. The next prompt carries only those exchanges, cut like the transfer
above, then the request; once that turn is done, later prompts carry the
request alone. The session's history counts as ending at its last answered
turn: a prompt stopped before that goes with the missed exchanges, or with the
interrupted messages when a compaction came after it. A resume after a cut
first turn back carries them again. Images among them go as attachments within
one turn's limits; an agent that cannot read images gets their names alone, as at a
fresh start. Otherwise the thread starts fresh with the whole transfer, and
the log says why (`thread.session-not-resumed`).

Before warning about a fresh session on a long thread, the composer asks its
core for `threads.previewAccountSwitch`. The preview reads the same saved-session
and history checks as the switch. If the session stops being resumable before
the switch commits, `threads.update` refuses the switch that relied on it.

The saved sessions live in one journal setting per thread
(`account-sessions:<thread>`, `packages/core/src/threads/account-sessions.ts`),
erased with the thread and not copied by a fork. A resumed session takes a new
session generation, so a late result from the account left in between cannot
attach to it. Its cost and token totals add the generations it ran on before.
A turn accepted on the old account that settles after the switch updates that
account's saved session. Transcript purge keeps every saved session's files.

Every driver that resumes a session by id takes it back: Claude, Codex, pi,
Muse and ACP agents that advertise `loadSession`. An agent that no longer holds
the session (pruned transcript, deleted rollout) answers as a lost session and
the same turn runs again on a fresh one with the whole history. A driver that
cannot reopen sessions starts a new one with the whole transfer.

`bun run bench/switch-back.ts [turnsOnA] [turnsOnB] [answerChars] [toolChars]`
prints the prompt bytes of the turn back on the first account. On 2026-11-07,
with 4,000-character answers and 8,000-character tool outputs: 10 turns on A
then 3 on B went from 62,978 bytes on a fresh session to 37,629 on the resumed
one, 30 then 1 from 62,978 to 12,813, and 10 then 8 stay at 62,978, fresh,
since the 8 turns are past the bound.

## The change in the timeline

A turn that starts on another agent, account, model, effort or speed than the
transcript last stated records it as `Turn.switched` (`TurnSwitch` in
`packages/contracts/src/turns.ts`): the two sides, each with its account's
label as it read then. The timeline draws one line above that turn's prompt,
saying only what differs: `Opus 5.5 high` to `GPT 6.3 Astra medium`, or the
shared model once and `high` to `medium` when the effort alone changed. An
agent's mark stands before each side when the agent changed, once otherwise
(`packages/ui/src/components/SwitchMarker.svelte`, words in
`packages/ui/src/lib/switch-notice.ts`).

The side it compares with is the last turn of the thread that started, a
prompt-cache ping aside, at the effort and speed it started on: an effort that
reached a running turn is kept apart as `execution.startedOn`, so the next
turn's line still says it (`packages/core/src/threads/switch-notice.ts`). A
selection changed and changed back between two turns leaves no line, and the
first turn of a thread has nothing to compare with.

The line is a field of the turn (`turns.switched`, schema 51), not a message.
No agent reads it, a transfer's excerpts never hold it, message counts and
`threads.get` paging do not move, and every client reads it with the turn:
after a reload, a core restart and on a paired device (`turn.started`, then
`turn.switched` when preparation changes the divider). When Pi applies a new
effort before the first prompt, the same event updates the effort and the
divider together. A `null` divider in `turn.switched` removes it.

When the account changed, the line says the context was handed over and
unfolds on what went. `handover.session` is `fresh` for a new session and
`resumed` for one left on that account; `full`, `cut` and `omitted` count the
messages that went whole, shortened and left out of the bounds above, and
`chars` is the size of the history placed before the request. The history
builders return those counts (`carried` in `packages/core/src/continuation.ts`)
and the turn records them while it still runs; a session lost on resume that
starts fresh in the same turn overwrites them. A change inside one account
keeps its session and says the change alone.

Older turns can still show the reason for an automatic account change
(`execution.accountLeft`, `TurnSwitch.reason`).

Until a turn runs on a new selection, the client draws the same comparison
dashed under the thread's last message (`pendingSwitch`): the thread's own
selection against the last started turn it holds. It has no detail, goes when
the user picks the stated selection back, and never shows on a thread that has
run nothing. A list at its end scrolls to keep it in view.

`bun run bench/switch-notice.ts [turns]` runs 20 turns, then one on another
effort, one on another account and one back. On 2026-11-13 the three agents
were sent the same 17, 8,076 and 777 characters with and without the lines,
the thread kept 46 messages, `threads.get` went from 27,071 to 28,015 bytes
and the journal's turn rows from 6,601 to 7,509: 944 and 908 bytes for three
lines.

## Storage and concurrent changes

A new draft remembers the last selection on the same account. Boite ignores
old per-provider presets. A child without an explicit profile or model uses
the parent conversation's selection.

The composer replaces an old `default` or `auto` alias with a named model.
Before sending, it checks that model against the account's catalog and saves
it with the thread's selection revision. A concurrent change refuses the send.
If the initial suggestion is missing from the catalog, the composer shows a
later revision of it, then the catalog's preferred or first current model.
An unavailable model picked by hand outside that fallback is refused.

Schema 9 adds `threads.session_generation`, `threads.selection_version` and
`turns.execution`. Existing native session IDs survive migration. Execution
snapshots record the target at acceptance, and both scheduler and driver use it.

Results from an earlier account generation cannot overwrite the selected
account's native session, commands or context meter. The old warm process is
released once its turn settles. Account removal and login-switch protection
include accounts held by active turns that the picker has since left.

`threads.update` accepts `accountId`, nullable `model` and an optional
`expectedSelectionVersion`; provider identity derives from the account.
`turns.start` accepts the same revision precondition. The UI supplies it to
refuse stale selections explicitly. Older clients may omit it. Existing device
access rules still apply. Paged history also returns its turns for attribution.

This adds no automatic retry after uncertain native dispatch. Existing
interrupted-turn recovery remains authoritative. Prompts held locally in the
composer are not accepted turns; they use the selected model when submitted.

## Verification

`packages/core/test/live-settings.test.ts` covers effort and speed changes during
a turn, and each driver's own test covers its setter. The opt-in live Claude and
Codex tests change the effort while a real command runs.
`packages/core/test/model-switch.test.ts` covers account changes and a return
that resumes the session left with only the missed exchanges, the fallbacks
(gap past the bound, lost session, rewind), queued execution ownership, stale selections, long history, images and schema
migration. The UI test preserves the thread and draft across picker changes.
`tests/e2e/model-switch.test.ts` switches Echo to a fixture ACP process through
real WebSocket and stdio paths, reads the line and its handover counts in the
page and captures desktop and phone layouts.
`packages/core/test/switch-notice.test.ts` covers the line a turn records: an
effort change with no message and an unchanged prompt, the handover counts of
a fresh and a resumed session, the reason of a signed-out account, and an
effort changed during a turn. `packages/ui/src/switch-marker.test.ts` covers
the dashed line and the divider over the fake client, and
`tests/e2e/switch-marker.test.ts` captures both at desktop and phone widths.
These tests do not use real provider accounts.
