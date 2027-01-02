# The context meter

A thread's summary carries `context`, what the agent's last request held and
how much room the model gives it. The message bar draws a ring beside its send
controls, aligned to the right of the setting chips. The ring stays clickable
without a measurement; from 70% used, it also shows the percentage left and the
prompt cache timer. The percentage always appears in the detail panel. When the agent compacts its
conversation mid-turn, the
timeline gets a divider saying how many tokens went. Both come from the agent
itself: the core never estimates a context size. The ring stays unfilled when
there is no usage reading, or when neither a model window nor a compaction
threshold is known. Hovering, focusing or tapping the ring
opens exact counts and a separate manual compaction button. The panel opens
above the message bar, using the available height, and scrolls on short screens.
The meter also carries the
[prompt cache timer](prompt-cache.md).

When automatic compaction has a token threshold, the ring, percentage, bar and
remaining capacity use that threshold, capped at the model's reported window.
The popup shows the exact usage, a bar and tokens remaining before compaction
or the model limit. Its info button reveals the model's full capacity when the
threshold replaces it, the token breakdown when reported and the reading time.
A known threshold also supplies a limit
when the agent reports no window. Disabling automatic compaction or choosing no
size condition restores the model window. The reading itself is unchanged;
compaction still waits for a selected moment, as described below.

## What is measured

`ThreadSummary.context` is `{ tokens, window, at, breakdown?, pending? }` or null:

- `tokens` is what the last API request of the last turn carried: its input
  tokens, plus what it read from the prompt cache and what it wrote there.
  That sum is the size of the conversation as the model saw it, which is what
  the next turn starts from. It is not the turn's total usage: a turn of ten
  tool calls makes ten requests, and only the last one is the reading.
- `window` is the model's context window when the agent names it, else null.
  Claude Code gives a model it does not know a window of 1,000,000, so behind
  the subscription gateway the `context_length` of its catalogue stands when it
  is the smaller one (`Session::window`, set in `gateway/lead.rs`). A model
  that Claude Code reports with its `[1m]` name keeps its own figure.
  The UI treats nonpositive windows as unknown. The ring and detail panel use
  the lower of the window and the configured compaction threshold. Without a
  window, a threshold still supplies the limit; with neither, the ring stays
  unfilled and the panel shows only the count.
- `at` is when the core wrote it.
- `breakdown`, when available, contains disjoint input, cached-input and output
  counts. The UI displays a single segmented bar and exact counts. Providers
  without this detail show used and available capacity only.
- `pending: true` means the agent compacted and has not measured what is left.
  `tokens` is then 0 and measures nothing; read the count through
  `contextTokens`, which returns null. The window stays. The ring draws a broken
  track (four arcs) with nothing filled, shows no percentage, and its name and the popup say
  the new size is not measured yet. Automatic compaction and background copies
  treat a pending thread as unmeasured, never as full.

The core writes the meter at the end of every turn that reports one, through
`thread.updated`, and keeps it in the journal (`threads.context`, schema 7),
so a restart shows the last reading. A driver that hands a number that is not
finite, below zero or above 100 million tokens (`agents::MOST`) writes nothing.
A gateway can send such counts for one request of Claude: the codec then keeps
no usage for that turn either, since the CLI's sums contain them, and logs it.

## After a compaction

The core moves the meter when a compaction divider is drawn
(`threads/turn-context.ts`), at once and before the turn ends, for every agent
that draws one: to the divider's `postTokens`, or to pending when the agent
gave no size. A divider drawn again for the same slot moves nothing. The next
reading the agent reports replaces the pending state, written as soon as it
comes, in the same turn or the next: a turn that starts pending waits for no
turn end. ACP agents draw no divider: a completed `compaction_update` marks the
meter pending once per `compactionId` in the session, so a later patch of the
same compaction (its summary) leaves a newer reading in place. Between turns, a
completed compaction and the reading after it move the meter the same way, a
reading there sets the window a later compaction and a first reading without
a size keep (between turns or in the next turn before its first reading), any
reading without a size keeps the last window the agent named, and a subagent
session's `usage_update` never does. A compaction that ends after a failed
prompt but before its turn settles empties that turn's reading, so the settle
does not write the old count back; one that ends while the next turn is being
prepared lets that turn's first reading in at once. A background
copy swapped in without a size also leaves the meter pending, even in the
middle of a turn, and only a reading taken after the copy's cut can size it.

| Agent | Right after a compaction | Then |
|---|---|---|
| Claude | `post_tokens` of `compact_boundary`, else pending; the result does not bring the old count back | the next request's `usage`, written at once, from the stream's `message_start` or the `assistant` message, whichever comes first |
| Codex | the recount Codex sends inside the `contextCompaction` item (`recompute_token_usage`: every component of `last` is 0, only `totalTokens` holds the estimate, and the thread's cumulative `total` equals the last notification's; a zero-shaped notification whose total grew, sent again with the same total and estimate, is still no recount; after a cut with no recount, token info whose cumulative total is one Codex already sent billed no request and is an old reading sent again, so it moves nothing, while a request billed after the cut is measured whatever its size. The pending meter keeps Codex's total at the cut as `billed`, so a new process that resumes the thread applies the same rule, and the count from before the cut as `before`, across a second uncounted cut and from a background copy's own cut: with no total to compare, a reading not below it is the old one. The first reading after the cut keeps the window the pending meter had when it names none); pending when none came, since a request's usage there is the summary request, the old context | the next `thread/tokenUsage/updated` of a turn begun after the compaction; a late one from an earlier turn, or the summary request's inside the compaction, is billed only |
| Muse Code | `tokensAfter` of the completed item, else pending; the same item sent again as a later revision, or an earlier turn's item, draws nothing and moves nothing | the next `session/contextUsage` |
| pi | `estimatedTokensAfter` of `compaction_end` or the `compact` response; pending for a copy Boite's extension swapped in, which carries no estimate | the first assistant answer's usage after an automatic compaction (input, output and both cache counts), or after any cut that left the meter pending, in that turn or the next; then `get_session_stats` at the turn's end, which also replaces a manual compact's estimate |
| dsh | The SDK token meter measures the reduced surface at `compaction/end`. | The next assistant usage or the final SDK measurement. |
| OpenCode 2 | pending at `session.compaction.ended`, in a run or between runs | the next `session.step.ended` tokens, written at once |
| ACP (Antigravity, Grok, other agents) | pending at a completed `compaction_update` | the next `usage_update`, written at once |
| echo | `[compact]` 300; `[compact-unmeasured]` pending | a later `[tool]` or the next turn |

Codex has no request that reads the size on demand: `ThreadTokenUsage` is only a
notification and a thread record carries no usage. pi's `getContextUsage` stays
null until the next answer, so the driver does not ask it after a compaction.

## Where each agent's reading comes from

| Provider | The reading | The window | The divider |
|---|---|---|---|
| Claude | `usage` on the last SDK `assistant` message. The last `message` in `usage.iterations` supplies the main-model reading when present, including in the final `message_delta`. `conversation_reset` (`/clear`) sets the reading to 0 at once, keeping the window. See [After a compaction](#after-a-compaction) for the next reading. | `modelUsage[<model>].contextWindow` on the result message, the thread's model first, else the one model the turn ran on | the `compact_boundary` system message, with `pre_tokens` and `post_tokens` |
| echo | 100 plus one token per character of the prompt | 2000 | `[compact]` in the prompt draws one, 1800 to 300 tokens, and lowers the reading to 300; `[compact-unmeasured]` draws one with no size after |
| Codex | `tokenUsage.last.totalTokens` in `thread/tokenUsage/updated` | `tokenUsage.modelContextWindow` when reported | completed `contextCompaction` items, with the last reading before the item and Codex's recount inside it |
| Muse Code | `usedTokens` in `session/contextUsage` | `windowTokens` when reported | completed `compaction` items, with `tokensBefore` and `tokensAfter` |
| pi | `contextUsage.tokens` of `get_session_stats`, read once after each turn, and the first answer's usage after a compaction, where pi reports null until that answer | `contextUsage.contextWindow` | `compaction_end` of an automatic compaction (`threshold` or `overflow`), with `tokensBefore` and `estimatedTokensAfter`; the manual `compact` response, with the same two |
| dsh | Assistant input, cache and output for each step, then `tokenMeter.measure` after the session flush | 1,000,000 | `boite.compacted` from the Cordis plugin |
| OpenCode, Antigravity, Grok | `used` in the last ACP `usage_update` of the turn, once at the end, and at once after a compaction; OpenCode 2's `session.step.ended` tokens | `size` when above zero | none |

Codex's count includes the last request's output. When `totalTokens` is absent,
the driver adds the reported input and output counts. Context notifications
arriving after a turn completes are retained while its session stays warm.
Cached input is a subset of input, so the segmented bar subtracts it from the
uncached input segment. Counts remain the last
reported reading, not a prediction of the next request. An ACP turn whose
agent sent no `usage_update` leaves the meter as it was; an unknown reading
never becomes a guessed percentage.

OpenCode 1 supplies its own context count through ACP. Its Anthropic adapter
can sum several model passes before OpenCode computes `used` and checks its
native compaction threshold. ACP exposes the resulting count without the
individual passes, so correcting it requires a change in OpenCode.

## Manual compaction

`threads.compact` creates a scheduled turn with `execution.operation: 'compact'`.
It keeps the native session and visible history, freezes the selected account,
and rejects missing sessions, busy threads and stale selection revisions.
The existing Stop action cancels the maintenance turn. Paired devices may call it.

| Driver | Native operation |
|---|---|
| Claude | `/compact` through the SDK prompt, without prompt-only reasoning suffixes |
| Codex | `thread/compact/start`, completed by normal turn notifications |
| Muse | `session/compact`; a `noop` ends the turn with a `nothing_to_compact` notice carrying the host's reason |
| pi | `compact` RPC, completed by its response, whose `estimatedTokensAfter` is pi's own estimate of what is left; Stop closes the process because prompt abort does not cancel this RPC; its refusals `Nothing to compact (session too small)` and `Already compacted` end the turn with a `nothing_to_compact` notice, not an error |
| dsh | SDK `session/query` runs `/compact`. A successful command without a replaced region leaves a `nothing_to_compact` notice. |
| ACP | `/compact` when the session advertised that command, else a compaction by summary (below) |
| echo | `[compact]`, a deterministic test operation; the divider it draws says `manual`, while `[compact]` inside a prompt draws an `auto` one |

Claude summary instructions are optional in Settings, Advanced, Compaction.
The common value applies to conversations, subagents and mochis; a customized
category can keep its own instructions or leave them empty for the native
summary prompt. Existing customized categories without this field also keep
the native prompt. Token limits and idle moments are unchanged.

The `PreCompact` callback reads the current policy even in a warm session.
Explicit instructions in `/compact <text>` take precedence: the callback adds
nothing in that case. An empty common value installs no summary policy and
imposes no word count. The setting is `compactionSummary`, also available inside
`compactionByType`. Other drivers keep their own summary prompt.
`packages/core/test/claude.compact.test.ts` checks what the callback returns
for each setting; no test checks that the guidance reaches Claude's summary
request.

The control is disabled while a turn runs, before a native session exists, or
when the driver cannot compact. An ACP thread waits until its session listed
its commands, which a core restart forgets. Compaction can make a provider
call and incur usage. No driver invents a post-compaction token count: without
one the meter is pending ([After a compaction](#after-a-compaction)).
### Compaction by summary

An ACP agent that lists its commands without `compact`, such as Antigravity
(agy 1.5 lists `/plan`, `/logout` and `/usage`), has no compaction Boite can
call and no setting for its own threshold, so its session grows past any limit
(a 267K reading under a 200K setting, 2026-12-04). Boite compacts it itself
(`threads/summary-compact.ts`), on the same compact turn, manual or automatic:

1. The agent gets `SUMMARY_PROMPT`, five sections and no tool calls, followed
   by the user's `compactionSummary` instructions.
2. Its answer never shows. Text is kept; thinking and tool cards are dropped;
   an error, notice, hook or permission card still reaches the thread. The
   progress reads compacting, as for a native compaction.
3. Settled done on the same session, the turn gets the divider a native
   compaction draws (`trigger`, `preTokens` from the last reading,
   `postTokens: null`). The summary, the text after the last tool call,
   masked like any message, rides on that divider as its `summary` field,
   which no client draws. In the same transaction the thread drops its
   session: new generation, pending meter, queued turns follow the new
   session. Once that write commits, the warm process is released; a write
   that was rolled back, and the turn then stopped, releases nothing.
4. The next turn starts a fresh session whose prompt holds the newest summary
   in `<conversation-summary>`, at most 32,000 characters, then the messages
   after its divider as bounded excerpts
   ([context transfer](model-switching.md#context-transfer)). The summary
   takes the opening's place: what it holds past 12,000 characters comes out
   of the recent exchanges' room.

An answer with no text ends the turn in error (`NO_SUMMARY`) and keeps the
session. Since the summary lives on its divider, a fork copies it, and a
rewind that removes the newest divider leaves the one before it in force. A
later new conversation drops them all. `acp-summary-compact.test.ts` and
`continuation.test.ts` cover it.

The protocol operations follow the [Codex app-server
documentation](https://learn.chatgpt.com/docs/app-server#trigger-thread-compaction)
and [pi RPC
documentation](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/rpc.md#compact).

`threads.capabilities` reports both implementation support and current
availability for steering, compaction, images, plans, pending approvals and
questions, native or seeded branching, session preparation and task observations.
It reads runtime metadata without starting a provider. The compaction menu
refreshes that answer when opened and when its session changes; older cores
retain the existing local checks. Mutation methods still validate availability
again when invoked.

## Automatic compaction

`Settings.autoCompact` is `{ tokens, moments }` or null, set by the owner under
Settings, Advanced. A phone connected as owner has an Automatic compaction row
in its machine settings and can also open the same card through a settings
link ([phone settings](phone.md#settings-on-a-phone)). Null turns it
off: each agent keeps its own compaction behaviour.

The default is `DEFAULT_AUTO_COMPACT` (`packages/contracts/src/settings-validation.ts`),
`{ tokens: null, moments: ['cache-expiry'] }`. The core reads it while the
stored settings have no `autoCompact` key, and sends it in `settings.get` and
`settings.updated`, so every client shows it as the current value. A saved
null (off) is a key with a value: it stays off. A save of another setting
does not write the default into the store (`UNSAVED_DEFAULTS` in
`packages/core/src/settings.ts`), so a missing key keeps meaning "never
saved" and a later default reaches that install. An older core leaves the
key out and means null by it: clients and the settings copy read a missing
key as off (`SYNCED_DEFAULTS`, `effectiveSetting`).

`Settings.compactionByType` optionally overrides the complete policy for
`agent` (regular conversation), `subagent` (a thread with `parentThreadId`)
or `bot` (a resident thread with `agentSessionId`). A child of a mochi is a
subagent. Each override contains `{ autoCompact, backgroundCompaction }`; an
absent target follows the current common settings, while `autoCompact: null`
disables Boite's automatic triggers and restores the driver's native policy
for that target. Removing a target restores live inheritance, without copying
thresholds. The override map replaces the previous map on `settings.set` and
follows the group's settings home alongside `autoCompact`. The common
`backgroundCompaction` setting stays local to its machine.

All drivers resolve the policy at preparation and before each turn. Idle
compaction and background copies use the same resolver. A policy change
cancels a copy made under the previous policy; OpenCode 2 takes the resolved
background switch in its process environment.

`tokens` is an independent limit, between 1000 and 10 000 000, or null to leave
only the selected idle moments. Native drivers apply it at safe tool boundaries
where their protocol supports it. The core also checks the last reported
reading after a turn: reaching the limit schedules compaction after 2 s,
regardless of the selected moments. The count belongs to the owner; Boite does
not substitute a per-model threshold.

| Driver | Token limit during a turn |
|---|---|
| Claude | Measures the native output and compaction reserves locally, opens with a calibrated window and verifies the exact threshold before sending the prompt. An unsupported or clamped window keeps native policy and the between-turn fallback. |
| Codex | Sends the owner's count as `model_auto_compact_token_limit` on thread start and resume; Codex performs compaction in its own loop. |
| OpenCode 2 | Sends `compaction.buffer`, the model's window less the limit, in `OPENCODE_CONFIG_CONTENT`, so OpenCode compacts in its own loop at the limit. The window comes from the model list a process reads (the smaller of `limit.input` and `limit.context`), so the first process on a model keeps OpenCode's ceiling, the window less the larger of 15% and 16 000 tokens; the driver remembers the window per account, folder and model the agent actually runs, since a project's configuration may set its own limits (a thread on OpenCode's default model looks up what it last resolved to in its current folder, else what that folder last resolved to) and replaces an idle process whose buffer no longer matches before the next turn. A released, archived or deleted thread drops its own resolution, and the account's last live conversation leaving a folder drops that folder's resolution and windows (one resuming there starts on OpenCode's ceiling and gets its buffer at the next idle turn); a reloaded agent or a changed account drops that account's windows and resolutions; a live process notes again what it runs. No limit, or one at or above the window, sends no buffer. |
| Muse, other ACP | Keep their native in-turn policy; Boite checks its limit between turns because these protocols expose no exact token-limit setter. An ACP agent without `compact` is compacted [by summary](#compaction-by-summary). |
| pi | Keeps its native in-turn policy and Boite checks its limit between turns, since RPC exposes no exact token-limit setter. With background compaction on, Boite's extension also holds the limit at each `turn_end` inside the run (below). |
| dsh | The Cordis engine checks pressure before each model step. Boite sets the threshold from the owner’s token count. The native context and completion reserves still apply. |
| echo | Checks between turns only. |

Changing the limit during a running Claude, Codex or OpenCode 2 turn applies
before the next prompt. Claude defers reopening while its native background work still
holds the query. Boite never interrupts and restarts a running turn to compact it.
Claude Code 2.1.310 accepts the live window flag without updating its active
window, so a changed limit reopens the session between turns. Its summary
context-control request is local and makes no provider token-count call.

`cache-expiry` is independent of this limit: it can compact a smaller context
before the cache lapses, from its own floor (below). A mochi's own thread takes that moment even when it is
not selected, from the same floor ([A mochi's cold wake](#a-mochis-cold-wake)). Without a limit, the optional `turn-end` and
`background` moments compact at each selected moment. With one, they apply
once the context nears it: from 80% of the limit and at
least 64 000 tokens (`near` in `crates/core/src/turns/compact.rs`). Below
that size they wait; at the limit itself, the limit compacts as above, whatever
the moments. A limit of 200 000 with `background` selected compacts from
160 000 tokens at the first answer that leaves a command or a monitor running,
so the compaction fills a wait instead of blocking the turn that crosses 200 000.

A background copy keeps priority over these moments: a running copy is waited
for and a ready one is taken instead of compacting. When background work keeps
a ready copy from being taken, the copy is dropped and the selected moment
compacts the usual way.

`moments` lists when the core checks. All three sit between two turns; inside a
running turn only the background copy can land, at a step boundary (see
[Background compaction](#background-compaction)):

| Moment | When it fires | What it costs the user |
|---|---|---|
| `turn-end` | 2 s after an answer that left nothing running | a message sent right after waits for the compaction |
| `background` | 2 s after an answer that left a command or a monitor running | nothing: the agent was waiting anyway, and its wake opens right after |
| `cache-expiry` | 60 s before the thread's [prompt cache](prompt-cache.md) lapses, if the thread is still idle | nothing while the user answers within the cache lifetime |

`cache-expiry` tries to compact before the mapped lifetime ends, using the
current model and account. It can reduce the context a later prompt sends;
the timer does not guarantee a cache hit or a lower provider bill. A planned
compaction takes precedence over a keepalive ping, which would refresh the
cache and postpone compaction again.

`cache-expiry` leaves a context under its floor alone,
`AutoCompact.cacheExpiryMinTokens`: below it the summary saves less than it
costs, and a conversation nobody reopens pays for a summary nobody reads. A
rule that names no floor takes its type's default, `CACHE_EXPIRY_MIN_TOKENS`
(`packages/contracts/src/settings.ts`): 100 000 tokens for every type. Null compacts at any size. A thread whose agent
reported no context size is not taken as a large one. The card shows the floor
under Context size while the moment is on, and always on the mochis' card. The
2026-11-15 trial left 21 545 tokens after a compaction (below), so a
conversation of 100 000 that the user reopens still saves most of its prefix,
and one of 30 000 that nobody reopens no longer pays a summary.

It also leaves a short prompt cache alone,
`AutoCompact.cacheExpiryMinCacheSeconds`: on a cache that lives less, the
moment comes minutes after an answer, often while the user is still reading
it, and the summary drops detail they may come back for. A rule that names
none takes `CACHE_EXPIRY_MIN_CACHE_SECONDS` (`packages/contracts/src/settings.ts`),
an hour, for every type and every agent: Claude's 5 minute cache and OpenAI's
30 minute one (Codex, OpenCode 2 on `openai/`, pi) are left alone, Claude's
hour is compacted. Null compacts before any cache lapses. The lifetime read is
the one the turn left in `promptCache` ([prompt cache](prompt-cache.md)). The
card shows it beside the floor, with chips for any lifetime, 30 minutes and an
hour, and one of its own for a lifetime saved elsewhere.

#### A short prompt cache

Measured on 2026-12-11 over the owner's Claude transcripts and Codex rollouts
from 2026-11-17 (one compaction counts when it opened between two and half a
minute before its cache lapsed; a send is the owner's when Boite marked it as
theirs or it reads as typed). The OpenCode 2, pi, Antigravity and Muse stores
held no compaction in that period. Every Claude compaction was on a one-hour
cache, and no Codex thread compacted at `cache-expiry`, so the shorter caches
are counted on the real pauses instead: each prompt after a pause longer than
the cache, on a context of at least 100 000 tokens with no compaction between,
is a compaction the moment would have made with that lifetime.

Compactions the moment made on one-hour caches above the floor:

| Thread | Compactions | Next send: owner / automatic / none | Cost | Uncached re-read saved |
|---|---|---|---|---|
| Conversation | 291 | 100 / 140 / 51 | $33.57 | $326.67 |
| Delegated child | 152 | 12 / 41 / 99 | $15.02 | $76.14 |
| Mochi | 100 | 8 / 89 / 3 | $8.11 | $90.42 |

The owner came back to a compacted conversation after 5 to 30 minutes 11
times, 30 to 60 minutes 8 times and more than an hour 77 times (4 under 5
minutes). The cost prices the compaction as one cache read of the context plus
its summary as output; the saving is the context removed, written again at
the one-hour rate, when anything was sent next. 153 compactions never followed
by a send lost money, the rest paid for them.

The same pauses with a shorter cache:

| Cache | Thread | Compactions with a later owner send | Owner back within the cache's life | Median wait | Cost | Saved |
|---|---|---|---|---|---|---|
| 5 minutes | Conversation | 258 | 98 (38 %) | 8.4 min | $297.33 | $2 167.73 |
| 5 minutes | Delegated child | 17 | 2 | | $86.22 | $640.68 |
| 5 minutes | Mochi | 20 | 3 | | $39.43 | $247.49 |
| 30 minutes | Conversation | 58 | 31 (53 %) | 26.7 min | $46.13 | $268.00 |
| 30 minutes | Delegated child | 7 | 3 | | | |
| 30 minutes | Mochi | 7 | 6 | 14.1 min | | |

Cost and saving cover every compaction, automatic sends included, with the
2026-11-15 trial's 3 250 token summary and 21 545 tokens left, and a cache
written at 1.25 times the input rate. On the money alone a short cache still
pays, since any resumption saves writing the whole context again. But on a
5 minute cache 38 % of the conversations the owner came back to would have
been summarized within 5 minutes of their return, and 53 % within 30 minutes
on a 30 minute cache: the answer they were reading would have been replaced by
a summary. An hour leaves both alone and keeps Claude's one-hour cache, where
most returns came more than an hour later.

A finished turn arms one timer for its thread, for the token limit or the first
chosen moment that applies. Any turn that opens before it fires disarms it, and the 2 s leave a
client's queued prompt, a wake and a held answer the time to open theirs. When
it fires the core checks again and compacts only when all of this holds:

- the turn ended `done`, and was not itself a compaction;
- the thread is idle, unarchived and on a native session, whether it is a
  regular conversation, delegated child or resident mochi;
- the token limit was reached, or a selected idle moment applies;
- the agent can compact, as for the manual button;
- no goal or loop is active and no wake, held answer or delegation letter
  already waits to open the next conversation turn.

Children and workflows can keep working during an idle parent's compaction.
Their results stay in the inbox until the compaction ends; they never steer
its native command or enter a compaction tool hook as additional context.
A child's internal compaction neither sends a final result to its parent nor
replaces the last task answer. A mochi's compaction does not finish routines,
create memory passes or notify other mochis as a task result.

The compaction is the turn `threads.compact` schedules, with
`execution.automatic: true`. Its opening message is Boite's (`system`,
`Automatic compaction`), its divider says `auto`, and it sends no notification.
A threshold below what the agent keeps after compacting makes every turn end
compact again. The timers live in memory: a core restart drops them, and the
next finished turn arms a new one.

A thread can sit idle above its token limit: it went quiet before the owner
lowered the limit, or a restart dropped its timer. When a client shows it
(`threads.focus`), the core compacts it at once under the same checks, while
the user reads and types, instead of letting the next prompt wait for the
agent's own blocking compaction. With background compaction on, that is a
copy started at once (`startIdle`). As after a turn, a last turn that stopped or
failed is left to the user (a cache keepalive ping does not count as the last
turn), and a compaction never chains into another: when
the last turn is one, even still over the limit, a look starts nothing. An ACP agent names its `compact` command only once its session is
prepared, so that announcement, on a shown thread, is checked the same way. A prompt that crosses the
limit by itself is compacted by the agent before it is sent, as above. The in-memory client implements `turn-end`
and the independent token limit after a turn, not when a thread is shown; it
has no background work or prompt cache.

When a conversation lands in Done while a compaction runs, the compaction turn
is stopped. If the provider announces native compaction after Done, that turn
is stopped too. The history already written is kept. A merged PR no longer puts
a conversation in Done: its agent is asked instead and answers after its turn.

### A mochi's cold wake

A mochi often sleeps longer than its prompt cache lives: a routine every few
hours, an event in the night. The wake that follows writes the whole
conversation into the cache again, at the cache-write rate, before it reads the
event. Compacting at that point would not help: the compaction would read the
same cold conversation first. Compacting while the cache is still warm does,
since the compaction reads the conversation at the cache-read rate and the
wake then writes only the summary.

So a mochi's own thread (`agentSessionId`, no `parentThreadId`) compacts at the
`cache-expiry` moment even when the owner's rule does not select it, under
three conditions:

| Condition | Value | Why |
|---|---|---|
| The `cache-expiry` floor (`cacheExpiryMinTokens`) | 100 000 unless the rule names another | below it the summary saves too little to pay for itself |
| The `cache-expiry` shortest cache (`cacheExpiryMinCacheSeconds`) | 1 hour unless the rule names another | a 5 minute cache would compact after every short pause |

The thread's effective rule must exist: `autoCompact` set to off, for every
thread or for `bot` in `compactionByType`, leaves a mochi alone. Everything else
is the `cache-expiry` moment as above: one timer armed by a finished turn, 60 s
before the cache lapses, disarmed by any turn that opens, checked again when it
fires (idle, no handle, no wake, held answer, letter, goal or loop waiting), and
never after another compaction. A delegated child and an ordinary conversation
keep the owner's moments only. `CacheKeepalive` steps aside for the planned
compaction, as for a selected `cache-expiry`.

One trial on 2026-11-15 (`test/cold-wake.live.test.ts`, Opus 5.5 at high effort
behind Douane, a mochi with a 101 000 token context, the event an hour and two
minutes after its last turn) ran the same wake twice:

| | Compaction | Wake | Total |
|---|---|---|---|
| No compaction | none | 90 305 written, 11 086 read: $0.725 | $0.725 |
| Compacted a minute before the lapse | 101 241 read, 9 written, 3 250 out: $0.094 | 10 457 written, 11 086 read: $0.086 | $0.180 (−75 %) |

The compacted thread went from 101 245 to 21 545 tokens. With those figures, a
3 250 token summary and 21 545 tokens after compaction, the copy of the owner's
journal (155 cold wakes of the mochis, routines and events after more than an
hour idle, 2026-10-04 to 2026-11-15, Opus prices) gives:

| Threshold | Wakes compacted | Real cost | Estimated, compaction included | Of which compaction | Net gain |
|---|---|---|---|---|---|
| 40 000 | 142 | $145.39 | $65.93 | $11.97 | $79.46 (55 %) |
| 60 000 | 126 | $136.30 | $60.11 | $10.75 | $76.18 (56 %) |
| 80 000 | 99 | $113.96 | $47.70 | $8.63 | $66.25 (58 %) |

The estimate prices the compaction as one cache read of the conversation plus
the summary as output, and the wake as the same turn with the removed tokens no
longer written; it stays below the trial because a real wake does more work
than one event. 60 000 kept most of the gain of 40 000 while leaving the
smaller contexts, where a fixed summary weighs most, alone, and was the floor
until 2026-12-08. The default is now 100 000, as for conversations: a mochi
whose own instructions weigh tens of thousands of tokens keeps most of them
after a compaction, so under that size a summary after every wake would remove
little. The owner can set 60 000 on the mochis' rule. A wake within the
hour opens before the timer fires and disarms it; what a compacted mochi loses
is the detail its summary drops.

### Resuming after a long pause

The `cache-expiry` moment does not cover every pause. Its timer lives in the
core's memory, so a restart drops it; a thread has none without a
`promptCache` (a Codex session served by a provider other than `openai`, an
agent with no published lifetime); and a delegation, a coordination letter or
a goal can hold it off. The owner's next message then makes the provider read
the whole conversation uncached.

The composer asks first (`packages/ui/src/lib/cold-resume.ts`, called from
`Composer.svelte` before a direct send). `coldPrefix` answers the context's
tokens when all of these hold:

- the reading is not pending and holds at least `COLD_RESUME_TOKENS`, 60 000,
  the mochis' cold-wake floor until 2026-12-08, for the same reason;
- the thread's `promptCache` reads `cold` and not `switched`
  (`lib/prompt-cache.ts`): a cache kept on a best-effort basis (`maybe`) is not
  cold, and one of another model or account belongs to the switch warnings
  (`lib/switch-warning.ts`);
- with no `promptCache`, the last reading reported cache use
  (`context.breakdown.cache`) and is at least `CACHE_LIFETIME_MS`, one hour,
  old, the bound the switch warnings use. An agent that reports no cache reads
  every request whole, so a pause changes nothing for it.

A command, an edit, a queued send and an offline send are not asked. Neither
is a send that changes the agent, account or model (`keepsModel` in
`lib/composer-choice.ts`): the compaction would run on the old selection. That
includes a thread stored on an alias such as `default` that resolves to
another model than the configured default its chips show, since a send first
moves it there, as `deliverySelection` does. The
switch warnings (`lib/switch-warning.ts`) cover such a change only within an
hour of the last reading, so a switch on a cold thread is asked nothing. A
thread that cannot compact is not asked either: no `sessionId`, or
`threads.capabilities` answering `compaction.available: false` (an ACP agent
without a `compact` command among others) or failing.

The check that something is cold (`coldAsks`) runs before any await, so a
warm send empties the box at once. Once the core answered, after the question
and after the compaction started, a send stops, leaving the text where it is,
when the owner left the thread or the machine (a trip away and back included,
by `navigationGeneration`), changed the box, or the thread's agent, account or
model changed (its `selectionVersion`, from another device too). When the
open thread is no longer at rest and cold by then (another device compacted
it or sent to it), the message goes as is: no question, no second compaction. In the
dialog a held Enter answers nothing, and Enter on the checkbox toggles it as
Space does; in the composer a held Enter sends once, so its repeats never
reach Send now on the queue the answer just filled. The dialog's buttons wrap
to a second row when three long labels do not fit (French on a 320 px phone).

The question is the shared confirm dialog: Compact, then send; Send as is;
Cancel, with a Remember my choice on this device checkbox (`ConfirmRequest.remember`,
read through `confirm.decide`, never kept on Cancel). The kept answer is
`chatPrefs.coldResume` (`ask`, `compact`, `send`) in `localStorage`, beside the
other per-device conversation switches, so a paired phone keeps its own and
needs no settings write. Settings, General, In the conversation (a phone's
Conversations page) sets it back. Compact, then send calls `threads.compact`
with the prompt still in the box, where a reload keeps it as a draft, and once
the core started it, moves the prompt into the composer queue with the chips'
choice and `afterCompaction`, the compaction turn's id, and empties the box.
Until then `coldBusy` holds that thread's other
sends on that machine, so nothing overtakes or repeats it; other threads and
machines send freely. The core refuses to steer into a compaction
(`threads/user-steering.ts`), so the queue sends the prompt as the next turn
when the compaction ends, on the real core and the fake alike. A turn another
device started after the compaction is not steered into either: the prompt
waits for it to end and goes as its own turn. The queue
waits while that turn is queued or running and holds the prompt with
`COMPACTION_FAILED` when it ended in error: the message was meant for the
summary, so the owner chooses, from the held queue, to send it as is: its
retry button, never a new send, which leaves it held (the queue shows the
reason as `coldFailed`). A batch never joins prompts whose `afterCompaction`
differs, and the device's journal keeps the field, so a reload cannot send it
past the check. Send now on it skips the wait and the hold, the owner's
explicit choice for that message: the queue stops a compaction still running
and sends it as is, even when the compaction failed between the click and the
request. A compaction the owner stopped (Stop, or Send now on that message,
both recorded on the turn with `Journal.requestStop`) does not hold it
either; one the core stopped itself at a shutdown holds it as a failure,
including a running compaction a restart handoff closes `stopped` before its
continuation. A compaction still queued that the handoff carries to the next
core keeps the message waiting. A refused compaction leaves the text in
the box.

The hold reads the compaction turn's status, so a failed compaction must end
its turn in error. An ACP agent reports it as `compaction_update` with
`status: failed` and may still end its prompt with `end_turn` or
`cancelled`: during a compaction turn (`operation: 'compact'`) that update
fails the turn (`drivers/acp/updates.ts`), and a `cancelled` stop reason
keeps that compaction's error unless the owner stopped it; the OpenCode 2 bridge fails it from
`session.compaction.failed`. In an ordinary turn the same update only clears
the compacting state. Claude and Codex end a compaction as any other turn,
in error when the agent reports a failed result or turn; neither was tried
on a live failed compaction. A Send now whose click crossed the hold lifts
`COMPACTION_FAILED` and sends the message as is: the put names the message
the click was for (`sendNowFor`), and the core and the fake arm Send now
and lift the hold only when that message is still the head. An edit another
device opens on the box during the question stops the send, leaving the text
in the box: it never becomes a rewind.

The question re-reads the open thread after `threads.capabilities` and after
the answer: a thread no longer at rest (`threadActive`) or cold, a queue no
longer empty, or a machine no longer connected takes the ordinary path, with
nothing compacted in front. A thread resting in error after a failed turn is
at rest and is asked. That path runs the composer's send again from the
start, so a message queued meanwhile goes first, and a question the agent
asked meanwhile leaves the text in the box rather than taking it as its
answer. Text changed while the compaction
starts stays in the box unsent: the compaction runs, the new words wait for
their own Enter.

Measured on 2026-12-04 over one owner's journal, user messages from
2026-11-17 (when `cache-expiry` became the default) to 2026-12-04. A message
counts after a pause longer than its cache's lifetime (Claude 5 minutes or an
hour as reported, Codex and OpenAI models 30 minutes, others 30 minutes), its
uncached prefix being its input plus cache writes:

| Agent | User messages | After such a pause | Prefix ≥ 30k | ≥ 60k | ≥ 100k | Median prefix ≥ 60k |
|---|---|---|---|---|---|---|
| Claude | 268 | 59 | 50 | 20 | 15 | 125 119 |
| Codex | 76 | 20 | 19 | 16 | 15 | 187 440 |
| OpenCode 2 | 36 | 6 | 6 | 5 | 3 | 177 484 |

Antigravity and Muse had no such message. Priced with `pricing/rates.json` on
the messages of 60 000 tokens or more, with the 2026-11-15 trial's 3 250 token
summary and 21 545 tokens left: compacting first reads the same cold prefix
again, so that turn costs more, and every later request until the next pause
or compaction reads the removed tokens no longer.

| Agent | Prefix as is | Compact first, that turn | Later reads saved | Net gain |
|---|---|---|---|---|
| Claude | $25.10 | $30.08 | $39.84 | $34.86 |
| Codex | $13.69 | $15.36 | $46.35 | $44.68 |
| OpenCode 2 | $1.91 | $2.29 | $9.22 | $8.84 |

The later saving is an estimate (the turn's cache reads divided by its prefix
give its request count; later turns count until the next pause), and a
summary drops detail, so the dialog asks rather than compacting by itself.

### Background compaction

`Settings.backgroundCompaction` is off by default. The owner chooses the
machine in Settings, System. The Automatic compaction card holds both the
common switch and the per-type overrides. An agent can ask for the machine switch with
`boite settings request backgroundCompaction true --why "..."`. The setting
works with the `autoCompact` rule above and does nothing without one. Like
`deviceStream`, the common switch stays on its machine.

The copy is OpenCode 2's background compaction, ported
(`threads/background-compact.ts`). Once the context passes 85% of the limit
(and at least 64 000 tokens, `starts` in `crates/core/src/turns/copies.rs`) while still below it, the core forks
the thread's native session at that point and runs `/compact` on the fork,
outside the thread. The thread stays free: the turn, the user and its agents
keep working on the original session meanwhile. The fork point is a step
boundary of a running turn or the end of a turn.

A step boundary is the moment a driver that declares `stepSwap`
(`DriverCapabilities` in `drivers/types.ts`) calls `TurnContext.step` with the
context it reads: after a step's tool results, before its next model request,
with no tool in flight. Below the limit the call returns at once, a copy
starting or running on. At the first boundary where the context reaches the
limit, the core takes the copy inside the same turn, as OpenCode does at the
start of a step:

- a copy still running is waited for until it ends, its deadline drops it
  (5 minutes after it started) or the turn is stopped, which also stops the
  copy; it is checked again when it returns;
- the thread moves to the compacted session: a new session generation, the
  `thread.compacted.background` journal entry, and a divider marked
  `background: true` (`in the background`) among this turn's messages, the
  answer going on in a new message after it. The process stays: the driver
  goes on in the same turn;
- the driver sends what happened since the fork point as the compacted
  session's first message (`stepTail` in `continuation.ts`): user and
  assistant text, each tool call with its input and its result, every tool
  output cut at 1 250 characters, in a `<recent-history>` block that ends
  with `Continue the current task.`. Providers that accept images receive the
  newest images after the fork point within the turn's attachment limits.
  Other images in the included history stay as references. The tail is sent
  once, with the swap. Claude sends it whole instead: once the old CLI's run
  ended, the source transcript's entries after the fork entry are appended to
  the copy's transcript, the first re-parented on its last entry and all
  renamed to it, without the note of the hook that stopped the run
  (`drivers/claude/splice.ts`), and the first message is only
  `SPLICED_STEP_PROMPT`. A tool call without its result, a fork entry off the
  source's chain or a missing file splices nothing, and the text tail goes;
- `null` instead, whenever the copy failed, ran out of time or no longer
  matches: the driver goes on, and its own blocking compaction handles the
  limit.

The core's log says what became of each copy, with the size it started from:
`background-compaction.made` and `.dropped` (how long it took and what it used,
which no turn counts), then `.taken`, or `.unused` with the reason. `.cut` has
what one used that was let go before it was made.
A conversation that is archived, or a subagent that is put away once its parent
read its result, lets its copy go, ready or not.

A thread's first turn names its session only once it ends: a copy started in
that turn names it on the thread at once, so the copy and the turn's result
agree on it. A turn that compacts natively, by itself (a compaction part not
marked `background`), drops the copy, and a copy that finishes after that is
thrown away. Compaction and keepalive turns have no step boundary. While a
turn runs, the context it is judged by, for growth or shrink, is the one its
last step boundary reported, since Claude reports the thread's own only with
the turn's final result.

When Claude reports per-pass usage, its step check adds the final main-model
pass's output and an estimate of the following tool results to the input
count. It estimates the assistant output from its content when the pass has
no output count.

An idle moment that is due (the token limit, `turn-end`, `background`,
`cache-expiry` or a mochi's cold wake) uses a copy when the setting is on and
a copy can start: when no copy runs, `AutoCompaction` starts one cut at the end
of the last done turn, whatever the context's size (`startIdle`), and the copy
is swapped in as soon as it is ready. The thread stays idle and shows only the
divider. A prompt sent meanwhile runs on the original session, and the copy
waits for the next due moment, its tail carried as below. Without a token
limit, the tail it may leave behind is `tailTokens`. The compaction turn runs
only when no copy can start: a driver that cannot fork, background work, two
failures in a row (a failed swap counts), an incognito thread or one waiting
to resume at an entry.

A driver without `stepSwap` takes a finished copy at the thread's first pause
instead, under the same conditions as the timer above and after the same 2 s:
a new session generation, no model call, its process released, and the same
divider. The thread's next prompt then carries what was said after the fork
point in a `<recent-history>` block before the request (`tailInput` in
`continuation.ts`). Images after the fork point share that prompt's attachment
count and byte limits. The `compaction-tail:<thread>` marker clears once a turn
that carried it ends `done`. A driver with `DriverCapabilities.spliceTail`
(Claude) appends the source's transcript entries after the fork to the copy's
at the swap, as above; the marker then points after the last turn, so the next
prompt goes alone and the history the session holds ends there. The `autoCompact` moments govern these idle
pauses only.

A driver with `stepSwap` keeps a finished copy for the step that reaches the
limit, unless a turn like the last would reach it: when the context at a
pause plus what the last done turn added on the same session (its growth,
compaction, keepalive and copy turns aside) reaches the limit, the pause takes
the copy the same way (`BackgroundCompaction.ready`).

| Driver | Inside a long turn | The copy |
|---|---|---|
| echo | Swaps to the copy at the step boundary that reaches the limit (`stepSwap`), after each `[tool]`. | Names the fork after the checkpoint entry. |
| Claude | Swaps to the copy at the tool batch that reaches the limit (`stepSwap`): the `PostToolBatch` hook hands the core the last tool result entry, and on a swap returns `continue: false`, which ends the CLI's run before its next request. The same turn then reopens the CLI on the copy with the tail as its first message. When the CLI's own threshold (the same limit) passes first, its `PreCompact(auto)` hook blocks the native compaction and interrupts the CLI for the same swap, but only for a copy the core hands over; otherwise the native compaction runs. A `PreCompact` well under the limit (below 90% of the threshold the CLI confirmed at launch, or of a trigger other than `manual` or `auto`; when the CLI kept its own lower threshold, only the trigger counts) is Claude Code's own background compaction, its "precomputed compact", which CLI 2.1.346 carries but did not run in SDK mode: it runs, a warning names it in the core log, and the core makes no copy for Claude threads until it restarts (`drivers/claude/precompute.ts`). | Resumes at the checkpoint with `resumeSessionAt` and `forkSession`, then compacts: inside a turn, at the last tool result entry. |
| Codex | With the setting on, a token limit and a known context window, Boite starts Codex's own background compaction (`features.async_compaction`, `drivers/codex/async-compaction.ts`) at 80% of the limit as a share of the window. Codex takes its summary at the next step once ready. The percentage is part of the session key, so the first reported window or a changed percentage reopens a warm app-server before the next turn. | Only a running session opened with a threshold and reporting the built-in OpenAI provider on start or resume owns compaction from 80% of the limit. Idle moments then leave it alone until the limit itself, where the normal fallback still runs. Below 80%, with no known window or limit, on another provider (including one set in Codex's configuration), on a Codex older than 0.163, which refuses the percentage, or through the subscription proxy, Boite can still fork at the turn's checkpoint and compact the fork. The proxy does not declare remote compaction: no background compaction started through it in a live check before the gateway answered 429 on 2026-12-14. |
| OpenCode 1 | Native blocking compaction in the turn. | No fork in ACP: the pause has no copy to take, and the compaction above runs there. |
| OpenCode 2 | OpenCode's own background compaction, inside its loop. | No Boite copy: the setting turns OpenCode's own `experimental.background_compaction` on or off in `OPENCODE_CONFIG_CONTENT` for the thread's type, off written too so a profile cannot outrank it, for the processes started afterwards. |
| pi | With the setting on, Boite's extension (`drivers/pi/compaction.ts`, written as `pi-compaction.mjs` and loaded with `--extension`, so also under `--no-extensions`) compacts inside pi's run. At each `turn_end` from 80% of the limit (at least 64 000 tokens), with no copy running, it starts pi's `compact` on everything before that turn's assistant entry, the anchor, with the credentials of `ctx.modelRegistry.getApiKeyAndHeaders`, and does not wait. At the `turn_end` that reaches the limit it waits for the copy, 5 minutes at most, and appends its compaction entry `{summary, firstKeptEntryId: anchor}`, keeping the entries from the anchor whole. pi's own `threshold` compaction (`session_before_compact`) takes a ready copy instead of summarizing; an `overflow` is left to pi. The divider pi draws for the copy is marked `background: true`; any other compaction drops the copy. A Stop cancels the copy: it follows the running operation's abort signal, and an aborted `turn_end` or `agent_settled` drops it, so the end of an aborted turn is no boundary. | No core fork, pi has no `forkSession`: the extension makes the copy inside pi's session. It reads `BOITE_COMPACTION`, `{tokens, background, ratios}` from the effective policy and `BACKGROUND_COMPACT`; a changed value restarts pi at the thread's next idle turn. It drops a copy when the context grew past the tail limit or lost its anchor, and stops after two failures until the next compaction. |
| dsh | `drivers/dsh/compaction.plugin.js` starts a summary of a balanced prefix at the shared preparation threshold. The next steps run concurrently. At the limit the native engine commits the summary only for identical input, keeping the tool tail. | Lives in the SDK process. Cancellation, changed input, an oversized tail or a failed summary drops the copy. Normal pressure and overflow still use the native engine. |
| Muse, other ACP | Native blocking compaction in the turn. | None: the compaction above runs as before. |

The copy is dropped, and the compaction above runs as usual, at the limit or
at a selected `turn-end` or `background` moment near it, when:

- the thread changed session, generation, agent, account, model or folder,
  was rewound, archived or compacted, or its context shrank because the agent
  compacted by itself;
- the copy's summary plus what the thread added since the copy started would
  not land below 80% of the limit, short of where the next copy would start
  (`has_room` in `crates/core/src/turns/copies.rs`),
  or the thread grew by the whole limit while the copy still ran; a summary of
  unknown size keeps a fixed bound, 30 000 tokens or a quarter of the limit.
  A copy that finishes too large counts as a failure (below), and the thread
  checks its moments again at once, since its limit may have passed while the
  copy ran;
- background work is running at the swap, since the new session would lose
  it or hear its result without its context: a background shell or a native
  subagent of the agent, a Boite child still at work (here or on another
  machine, its turn under way or waiting on its own background work), or a
  workflow run of the conversation at work;
- the copy failed, named no new session or did not compact; after two failures
  in a row the thread stops trying until its next swap or a restart. A copy
  still running 5 minutes after it started counts as a failure: it is dropped
  and stopped then, and a result it gives later is thrown away;
- the thread's turn is stopped while the copy still runs, at the limit or
  below it; a finished copy stays for the next turn;
- the effective policy changed, including turning the setting off.

At a pause, a thread that reaches the limit while a matching copy still runs
waits for it rather than compacting. Regular conversations, delegated children
and resident mochis use the policy for their own type. Incognito threads and a
session waiting to resume at an entry take no copy; their token limit still
applies.

Limits: copies are held in memory, so a restart forgets them
(the tail marker is persisted). A copy runs outside the scheduler's account
slots and its usage is recorded on no turn; the running totals it ends on are
kept for the session that resumes it ([usage](usage.md#the-api-estimate)). An unused Claude copy's transcript
is removed in an account Boite isolated; Codex keeps its unused forks. The
in-memory client stores the setting but makes no copy.

## Turns a provider refused

A turn refused because the model was at capacity tries again by itself, and a
thread stopped by a usage limit resumes once the window resets (on by default).
Both, their prompts and their guards are in
[usage](usage.md#when-a-provider-refuses-a-turn).

## Pending prompts, goals and loops

Enter during a running turn queues the message and its attachments; where the
primary pointer is coarse, Enter writes a new line instead and the send button
takes its place ([phone](phone.md)). Each pending
message shows above the composer as a user bubble with a dashed outline. Arrow Up in
an empty composer takes the newest pending message out of the queue for editing;
clicking a pending message does the same. When the core reports a completed
tool boundary, the queue tries the driver's native steering operation, even
when another conversation is open. A message goes at the first boundary after
it was queued: the app records with it the last boundary it had seen, and the
core keeps the running turn's last boundary even while nothing is queued, so a
message queued before a tool finished still goes at that boundary when the app's
update reaches the core after it. A driver that declines it retains input
for the next turn. Enter again in the emptied composer (not where the primary
pointer is coarse), or Send now under the bubbles, stops the active turn and
submits the queued messages as a new turn, even on drivers without steering.
Permissions and blocking questions hold it until answered.
Send now also works during agent startup: the core retains the request and
interrupts as soon as the native handle is available, without waiting for tool output.
Answers to asynchronous questions and mochi setting cards share the running
turn's steering channel. Answers received while another message or memory
notice is being delivered resume when that delivery finishes, in order. Each
accepted answer leaves the pending queue and appears once in the transcript.
Messages already queued go together in their original order, with their
attachments and preview references. While that batch goes out its bubbles stay
drawn and cannot be removed or taken back for editing; a declined attempt
leaves them in place, editable again until the next boundary. Messages added
during that send wait for
the next delivery. A changed model or account keeps automatic input for its next turn;
Send now interrupts the old execution and uses the queued selection.
Escape stops the current turn. An Escape that closes something first (a popover, a menu, a
confirmation, the command palette, a rename field) only closes it, and the focus
goes back to where it was, or to the composer when that is gone, so a second
Escape is needed to stop. In the composer while it answers an agent's question,
Escape stops nothing: a thread waiting on a question opens with the focus there,
and stopping the turn would throw the question away. Skip and the stop button
still end it. A failed send preserves the input for an explicit retry.
An unconfirmed provider submission is never retried automatically.

A permission waits on its command row in the timeline: the command in mono,
the agent's reason on one muted line, "Waiting for approval" and Deny / Allow
once at the row's end (under it on a phone). While one waits the composer
reads "Or decline, tell {name} what to do": a message sent then joins the
queue, every permission of the thread waiting is denied, and once the turn runs
again Send now stops it and sends the message as the next turn. When the turn
ends on its own first, the queue sends the message as usual. The core has no
single call for this; the client chains deny, the queue and Send now
(`lib/permission-redirect.svelte.ts`). A pill over the composer leads back to
the row when it is scrolled out of view.

Stopping a submitted message keeps its text and attachments in the next user
request's context, even if Stop landed while queued or before the native session
started. An existing native session receives stopped user messages and accepted
follow-ups in order, until a user turn completes. This survives a core restart
without adding messages to the timeline or starting work by itself. Native
commands and automatic turns do not consume this context. Historical images
beyond what the current request leaves of one turn's 50 images and 10 MB
remain available as local files, oldest first. A fresh
native session receives the conversation's journal history instead.

Edits and forks with live follow-ups use the fresh-session transfer rules below.

The core can open a turn by itself as the previous one ends: answers to an
asynchronous question that could not be steered in, or an agent resuming on its
own. A prompt that reaches the core in that moment, sent from the box or from
the queue, is refused with `reason: 'turn-in-flight'` and the thread's row
(`TurnInFlightData`). That is not a failure: the composer applies the row, puts
the prompt back at the head of the queue without pausing it or showing an error,
and sends it once that turn is over.

`/goal <objective>` starts work toward an objective. `/loop 2 <prompt>` runs two
consecutive iterations and stops. Counts range from 1 to 1000. A count written
as "2 iterations" or "2 itérations" in the prompt is also recognized.
`/loop 5m <prompt>` explicitly schedules repetition, with the delay counted
after each finished turn. Intervals use `s`, `m` or `h`, from one second to
24 hours. A loop without a count or interval is refused; there is no default timer.
Both commands belong to Boite and work with every driver. They carry
images and files on their first turn, subject to the provider's usual
attachment limits. Later iterations use the conversation history without
resending the uploads. Pending attachments survive a pause or core restart
before the first turn; replacing or removing the activity discards them.
Goals and loops can coexist with the agent's task list above the composer.
The compact overlay shows
the current task and progress. Only a click expands it; updates and disclosure
do not resize the timeline. An asynchronous question (`boite ask`, Codex's
`delivery: "async"`, or the question tool of a harness) waits on top of that overlay with the same answer controls
as a blocking one. Several stack behind a pager ("2 of 3"), each keeping what
was picked while another shows. The oldest pending question opens first; new
arrivals keep the current question and its folded state. Answering or skipping
the current question brings up the oldest remaining one. The timeline keeps
one line where it was asked, and a click on it brings that question up. While
a question is open there, the timeline's bottom margin grows to the overlay's
height so the last answer stays above it; `tests/e2e/composer-activity.test.ts`
checks that at desktop and phone widths. Completed tasks and goals fade out on the next user
prompt, and newly reported work brings the task list back. Loop details show
the latest 50 iterations with their outcome and up to 4000 characters of result.

A subagent's question stays in its own conversation. The top of the parent's
composer shows "A subagent has a question" with the child's title on desktop
and phone. Clicking it opens the child on the machine that owns it, where
choices and written answers use that child's composer. This includes workflow
steps and children on other machines. The parent's own questions keep their
answer controls at the top of the composer, one at a time with a pager ("1 of
3") when several wait; child questions only provide a link. Child permissions
are answered in the child's conversation, which the parent's grouped subagent
row opens. Child secret requests link to the child's conversation from the top
of the composer.
`tests/e2e/subagent-questions.test.ts` checks blocking and asynchronous written
answers against a temporary core on desktop and a paired phone.

The core owns this work, so switching threads or closing a client does not
cancel it. A goal continues through scheduled turns until the agent emits
`[BOITE_GOAL_COMPLETE]` on its own line. The prompt requests that marker only
after verification. `[BOITE_GOAL_BLOCKED]`, an error or Escape pauses it, and
so do `GOAL_TURNS_WITHOUT_CLAIM` (20) goal turns in a row without either marker
(`packages/core/src/activity.ts`); a resume or a new goal counts again from zero.
A blocked goal is marked `blocked`: the bar asks for an answer, and the user's
next message, other than a native `/command`, resumes the goal once that reply's
turn ends. Escape also pauses a loop between runs. The activity bar has pause, resume,
remove and manual goal completion controls. A restarted core preserves the
activity but requires an explicit resume.

Goal instructions are assembled only when invoking a driver. The journal stores
the visible `/goal` or `/loop` message with its kind and iteration in the text
part. The UI also cleans up goal prompts saved by older cores and hides standalone
completion/blocker markers, including partial markers during streaming.

Tasks come from ACP plans, Codex plan notifications or successful task tools
such as Claude's TodoWrite and TaskCreate/TaskUpdate. An agent that reports no
tasks gets no invented task list. Pi uses the same successful-tool observation.
Task tracking is optional, including for goals. The agent guide and goal
instructions suggest a task list only when laying out steps helps the agent
and the user follow the work.

## Durable drafts

The owning core stores unsent input and pending prompts in SQLite. Owner and
paired-device clients share new-conversation drafts and each thread's reply
through revised `composer` records. Compare-and-swap rejects stale writes;
tombstones keep a cleared record from reappearing after reconnect. Concurrent
text is retained as a separate draft instead of overwritten.

Typing sends only the changed record, coalesced over 400 ms. Attachments upload
once as content-addressed assets; records and broadcasts carry their IDs and
metadata. Other devices fetch bytes when that composer opens. The client drops
cached bodies once the records and in-flight operations release them. The core
validates metadata and byte limits without reading attachment bodies on each
text edit.

IndexedDB remains the device's offline cache and migration source, with strict
transaction durability and a synchronous text backup in `localStorage` on each
keystroke. The client builds the full journal when the write is due, 800 ms
after typing pauses and at least every five seconds while it continues. Attachments,
failed backups, explicit flush, page hiding and navigation flush immediately.
A local core changing port retains the same drafts. When attachment bytes push
the backup past the `localStorage` quota, the backup keeps the text and
attachment IDs; the journal supplies the bytes, and missing ones restore as
placeholders. A prompt that left the box but has no core answer yet stays in
the journal: a thread's prompt as an outbox entry under its `turns.start`
request ID, a new conversation's as its draft. A crash before the answer
brings it back without a duplicate turn: the owning core reads the receipt of
that request ID, drops the entry when it already took it and starts it once
when it never did.

The native window sends such a prompt again in the queue of its box, and names
it in `unheard` of `composer.put`. The core drops one that became a turn, one
that went from a draft to its conversation, and one that another device took
out of the queue since. A prompt that a person takes out to change it and puts
back is not named there, and waits again. Nothing is put while the window
looks for its core: what was sent can still be taken back then.

Incognito records use the same queue RPCs with connection-owned memory storage;
their assets and device sync metadata never enter the durable composer cache.
Older cores without `composerPersistence` refuse queue admission with an update
message while preserving the input.
Changing a draft's privacy retires its composer identity and creates another.
A start already submitted keeps its privacy; input queued only on an offline
device can still change it before submission.

Accepted durable queues run on the core without an open client, including after restart
when delivery is known to be safe. Unconfirmed provider submissions stay held.
Provider, account, model, effort and speed stay captured; permission modes follow
the thread's current selection, including for queued input.
Queued prompts retain the enqueueing app's experiments, so a prompt an
experiment gives another meaning keeps it after a restart or another device
changes its preferences.
A restored ordinary queue whose previous acceptance cannot be proved stays
paused until explicitly resumed.
Input written while the core is unreachable stays on the device until a client
reconnects and synchronizes it.

Undoable deletion retains core input. Permanent deletion erases reply records
and linked delivery receipts, and reconnecting clients discard their stale
reply caches. Delivered draft launches retain a deduplication receipt with no
thread link or content fingerprint, so an old cache cannot launch them again.

The durable record includes attachments and page references. Storage errors
keep input in memory and show the reason. Reads and
writes have a three-second deadline; a failed read cannot overwrite unread
durable drafts. Once readable, the text backup merges with them. Missing
attachment bytes keep removable placeholders and their IDs through text edits;
removed IDs stay removed after recovery. Send waits for unreadable attachments
to become available or be explicitly removed. When the core refuses a record
over the per-message attachment limits, the device keeps it and shows why; the
next edit tries again.

Edit on a sent message, recall and the composer's other replacements are one
undo step, and undo restores the edit marker. On a touch screen, where there is
no Ctrl+Z, a box emptied in one edit or replaced by Edit shows a short Undo
toast. A retry whose resend fails leaves text typed meanwhile in the box and
holds the prompt at the head of the queue.

Asynchronous creation and send retain the original core, thread and draft
identity. Accepted work does not select a thread after newer navigation or
consume the newer draft. An archived conversation keeps its composer draft for
restoration. When the client closes the archived view, it pauses any retained
queue. Deletion clears the input, and `boite thread done` is refused while a
device reports input. See
[merged pull requests](development.md#merged-pull-requests).

## Editing a message and forking

`threads.rewind { threadId, messageId }` removes a user message and everything
after it, then returns the new thread with the removed prompt, attachments and
element references for the composer. It refuses a thread with a turn running or
queued (`reason: 'turn-in-flight'`) and any message that is not a user message
of that thread (`field: 'messageId'`). The composer sends `images: true` when
the prompt that replaces the message carries images: the core then checks the
model the cut leaves the thread on, as the send would, and refuses
(`field: 'images'`) before it writes a file or cuts the conversation. For pi
that model can differ from the current session's: a native cut resumes on the
model at that point, a new session starts on the folder's settings as the
restored files will leave them. The check reads those files from the
checkpoint (`restoredView` in `threads/checkpoint-files.ts`), under the
thread's own spelling of its folder, so a refusal leaves the folder as it was,
its empty directories and hard links included. The view follows no link: a
pi settings, trust or extensions path the launch lets pi read that crosses a
symbolic link or a junction in the folder, on disk or restored, or enters the
folder from outside through one, leaves the model to pi, at an edit as at a
send (`diskView`). Each directory has its own case rule (an ext4 directory
with casefold, an NTFS directory made case-sensitive), and one the restore
makes keeps its parent's. One it empties before its writes is gone, or made
again under its parent's rule, unless `rmdir` fails there (a sticky parent):
when the two rules differ, its names are left to pi. A directory Boite
cannot list (one that opens its files by name only) may hold more, so it
stays, with the files it holds. Where a directory's names
ignore case, any case of a name reads the file the restore writes; where Boite
cannot tell, another case is left to pi. A restored file the core would own without its read bit reads as
unreadable, as pi will find it. Wherever only pi can tell the model, the edit goes
through; if pi then runs a text-only model, the driver fails the turn before
the prompt with the same sentence, and the edited prompt stays in the
conversation to send again without its images.
While editing, the composer leaves that answer to the core instead of the
current session's. The journal keeps a `thread.rewound`
event naming every removed message and turn. The projection drops those
messages, so `threads.get` and `messages.list` no longer return them. The turn
rows stay, so the usage history still counts what they spent. Every subscribed
client gets `message.truncated` and drops the message and what follows it.

Retry receipts follow individual input messages: an edit preserves receipts for
kept prompts and invalidates those for removed prompts. An older receipt whose
input cannot be identified reports uncertain delivery instead of replaying it.

Sending an edit or a retry changes the screen before any round trip: the
replaced message and what follows it are hidden (`Threads.rewinding`), and the
new prompt shows in their place as a prompt on its way, while the core rewinds
the thread and restores files (`lib/composer-edit.ts`). The composer keeps an
edit if a turn starts before it is sent: the rewind refusal brings the hidden
messages back and returns the text to the box, still in edit mode, instead of
queuing a duplicate. Navigating while the rewind is pending still sends the
replacement to the original thread on its owning machine.

The core saves private file checkpoints before and after each conversation
turn, for every driver. Unchanged files reuse their saved hashes after checking
size, mode, inode and nanosecond modification/change timestamps. That metadata
is kept per workspace folder, shared by the threads working in it, for at most
100000 files in total; the least recently used folder goes first. Editing restores the changes made by the removed
turns before truncating their messages. It preserves unrelated files and
refuses a conflict with outside edits before changing either files or history.
Git projects include tracked files and non-ignored untracked files; HEAD and
the index stay unchanged. Other projects use a bounded file walk, excluding
`.git`, `.boite`, `.agents`, `node_modules`, `AGENTS.md` and `.env` files.
Backups include binary content, deletions, creations, permissions and symlinks,
stored under the core data directory. Each content is stored once in
`checkpoints/objects/<first two hex digits>/<sha256>` and hard-linked into the
folder of every thread that saved it, so each thread folder can rewind on its
own. The name is the SHA-256 of the original bytes; the file holds a zstd
frame (level 3) when that saves at least a tenth, the raw bytes otherwise.
Readers hash the stored bytes first, so a raw blob, a `.zst` file kept raw
included, is never expanded; a blob that starts with the zstd magic and does
not match decodes to at most 16 MiB, the largest file a checkpoint backs, and
its result is hashed. Turn manifests (`<turn id>.json`) are zstd
frames too, and plain JSON from older cores still reads. A snapshot links a
shared frame of the expected size after checking its first four bytes; a raw
shared blob is compared byte for byte. A file system without hard links gets
a private copy per thread.

A background pass three minutes after startup moves folders saved before the
shared store or before compression to that form, in ticks of at most 500
blobs and manifests and 16 MiB read, waiting while a snapshot runs, and records its last
folder in the `checkpoints:stored-through` setting, `true` once done. A
private copy whose content is in the store becomes a link to it; one the
store lacks is checked against its name, compressed and moved in; a file
that does not hash to its name is left alone and counted. Checkpoints are
kept for the newest 50 turns of each thread (`KEEP_TURNS`) and for none of a
thread archived or done more than 7 days ago (`IDLE_THREAD_MS`): the pass
applies both every 6 hours, and the end of a turn trims a thread once it holds
60 manifests. A rewind past what is kept answers `unavailable`, "file
checkpoints are kept for the newest 50 turns of a conversation". The same
pass, and the removal of a thread's checkpoints, then deletes the shared
files no thread links to any more.
They survive restarts and leave with a purged thread; a removed project keeps
them for when its folder comes back.

Each snapshot is limited to 20000 files and 128 MiB of saved content. A file
above 16 MiB is not copied: the snapshot keeps only its metadata, so a change
by the removed turns makes the whole restore unavailable and nothing is
restored; an unchanged one does not get in the way. Old turns without backups,
overlapping turns in the same workspace, a cut inside a running turn and
incomplete snapshots cannot restore code. Two folders overlap when one holds
the other and the outer snapshot would list a file of the inner one: git
lists a repository or worktree of its own (`.boite/worktrees/*`) as one
directory entry, unless the outer index tracks its files; a plain walk lists
all but the skipped folders. An edit made while another turn still works in an
overlapping folder, such as a sub-agent winding down after a Stop, rewinds the
messages and leaves every file as it is, with `busy: true`. The rewind
answers `files: { status, count, reason?, busy? }`; `status` is `restored`, `unchanged`
or `unavailable`. The client shows a warning for unavailable backups rather
than claiming that the code was restored.

`threads.fork { threadId, messageId, worktree? }` copies the history up to and
including any finished message into a new thread titled after the source with
` (fork)`. The source is left as it was. `worktree: true` makes the worktree
the way `threads.create` does, from the project's HEAD. The source thread's
branch and uncommitted changes are not copied.

Every new fork retains its original thread and message boundary in `forkOrigin`,
including whether it preserved native context or copied visible history. The
fork shows that distinction and links back to its source on desktop and phone.
Send conclusions back submits an explicit summary of at most 4000 characters
through `threads.mergeBack`. It creates a coordination letter under the existing
permissions, not a file merge. A stable request ID returns the same receipt on
retry within the coordination retention period; a changed body is refused.
Deleted or archived sources cannot receive a return.

The agent must forget the removed part too. Each driver does it in one of two
ways, and the rewind result's `session` field says which one applied:

| Driver | Behaviour |
|---|---|
| Claude | Exact. Each turn records `checkpoint: { sessionId, entry }`, the uuid of the last transcript entry it wrote. The next turn resumes that session with `resumeSessionAt: entry` and `forkSession: true`, so the CLI keeps the transcript up to the cut under a new session id and the original transcript is never shortened. A rewind closes the warm process first. |
| Codex | Exact at a completed native turn boundary on the same account and session generation. A traced appserver, started without plugins or connectors, calls `thread/fork` with the retained native turn ID as an inclusive boundary and every MCP server turned off for that call only. Rewind prepares a new native session before restoring files and committing the journal cut. The source native transcript is unchanged. |
| pi | Exact at a completed native turn boundary on the same account and session generation. Boite copies the saved JSONL entry and its ancestors into a new session in the destination thread's folder. Rewind adopts the copy after file restore and journal validation. |
| dsh | Exact at completed native boundaries. After persistence flush the driver records the last event sequence. The session data service forks at that sequence under a new ID and resumes the copy. |
| ACP, Muse and echo | Seeded. The thread drops its native session. The next turn starts a fresh one carrying the kept history as bounded excerpts, the same [context transfer](model-switching.md#context-transfer) a change of account uses. |

Claude falls back to the seeded path in four cases: the kept turn left no
checkpoint (it ran before checkpoints existed, failed early, or was stopped
before the agent wrote anything), it ran on another account or provider, the
fork is placed in a worktree (the CLI files transcripts by folder), or the CLI
refuses the cut before writing anything, in which case the core retries the
turn once on a fresh seeded session. A fork cut in the middle of a turn is
also seeded, because the transcript has no entry at that point. No driver
resumes the whole old session after a rewind. Codex uses seeded history when no
matching completed checkpoint exists, including cuts inside a turn. Native fork
setup rechecks source ownership after asynchronous work and discards the new
native session on failure; failed setup cannot truncate the source. A successful
rewind keeps the newly forked Codex session, Claude's bounded resume checkpoint,
or no native session for the seeded path.

Codex native setup verifies the fork's last turn with a one-item, summary-only
`thread/turns/list` request. An older appserver that explicitly lacks this API
uses seeded history only after the temporary native fork is archived and its
setup process has exited. An incorrect boundary or uncertain cleanup refuses
the operation instead of adopting unverified context.

## The divider

A compaction is a message part, `{ type: 'compaction', trigger, preTokens,
postTokens }`, written into the assistant message at the point the agent
compacted, so it sits between the text before and the text after. `trigger`
is `auto` or `manual`; `preTokens` is null when no prior count is known,
and `postTokens` is null when the agent did not say what
was left. An imported Claude Code session does not carry its compactions:
the transcript reader keeps prompts, answers and tool calls only.

The chat draws no full-width divider for it. Inside a run of tool calls, the
compaction joins the run: the `Ran N commands` line carries a
`compacted 201.2K → 13.4K` mark whose label gives the full sentence. Outside a
run it stays a one-line divider. A settled automatic compaction turn draws no
row of its own: its mark goes on the summary line of the turn before it, or on
that turn's fold row when the turn folded. Manual, running and failed
compaction turns keep their row.

The context popup counts what the loaded pages cannot: `threads.stats` returns
the thread's compactions and the prompts the user sent. The core counts the
part's opening, `{"type":"compaction","trigger":"`, in the stored JSON
(`journal/thread-stats.ts`): about 130 ms on a 42 MB thread of 2,751 messages,
where parsing each part took 1.1 s. A quote inside a JSON string is escaped, so
tool output cannot match; a tool input object nesting that exact opening would.
The popup reads it again after each turn while open. A paired phone may call
it; an agent may not. A core without the method leaves the two lines out.

## The colours

The filled portion always uses the chosen accent, from zero to full capacity.
The smaller ring opens details; it never starts compaction. The popup uses
accent for uncached input, green for cached input, yellow for output and a
neutral remainder for free capacity. These are provider token categories,
not an estimated split between system instructions, files and tools.

## What the agent sees

On a Claude thread the context popup has a "What the agent sees" button. It
opens the system prompt and the tool definitions of the thread's last API
request, with that request's model, effort, thinking type, output limit,
betas, Claude Code version and time. System blocks keep their order and
expand to their text; tools are sorted largest first. Sizes are characters.
The token figure is the characters of both divided by four, labelled as an
estimate: it is not the provider's count and leaves out the messages.

`threads.agentShape { threadId }` reads it, owner-only, and refuses a thread
whose provider is not on the `claude-sdk` protocol with `field: 'providerId'`.
The source is the session transcript, at
`<config dir>/projects/<cwd, every non-alphanumeric character as ->/<sessionId>.jsonl`,
the config directory being the account's isolation directory, else the
provider's default (`CLAUDE_CONFIG_DIR`, then `~/.claude`), as
[imports](../../packages/core/src/imports.ts) finds it. Claude Code 2.1.300 and
later write an `api-request-shape` record per distinct system and tool set and
an `api-request` record per request naming its shape by hash
(`packages/core/src/imports/claude-shape.ts`). The core reads the file
backwards in 1 MiB chunks, decodes only lines carrying one of the two record
types, skips lines above 8 MiB, and stops at the shape the last request names.
The answer for a file is reused while its size and modification time hold.

`status` explains an empty answer: `no-session` before the first turn,
`no-transcript` when the file is gone, `unrecorded` when the CLI wrote no
request shape (versions before 2.1.300). Each system block's text is cut at
`AGENT_SHAPE_BLOCK_MAX` (32 000 characters) and all blocks together at
`AGENT_SHAPE_TEXT_BUDGET` (200 000); a cut block says so and keeps its full
size. At most `AGENT_SHAPE_ITEMS_MAX` (256) blocks and tools are listed; the
rest are counted in the totals and in `omitted`. The in-memory client answers
with a fixture shape written for it.

## Side questions

In an existing Claude Code or pi conversation, `/btw <question>` asks a temporary
question while the main turn continues, including while it waits for input. The
answer appears beneath `/btw` and the question above the composer, and closes
with Escape or its close button.
Closing it or leaving the chat cancels an unfinished request. It works from
paired phones too. Attachments, preview references and message edits must be
finished or removed first. Offline side questions are refused rather than queued.

A fresh Claude SDK query uses the thread's account, model and supported effort,
with tools, MCP servers, settings loading and session persistence disabled. It
receives a snapshot of the journal's text and observed tool inputs and outputs,
including streamed output; private reasoning and image payloads stay out.
The snapshot also includes a tool's status and its input JSON while that input is
still streaming, so a request sees the latest observed call before it finishes.
The snapshot retains up to 512 messages and the most recent 120,000 characters,
and says when earlier context was omitted. This is a separate request, so native prompt cache reuse
is not guaranteed. Neither the question nor its answer enters the conversation,
changes its native session or updates the main context meter.

pi uses an RPC process limited to its read-only tools on a temporary copy at
the latest matching settled checkpoint. Active conversations and older sessions without a matching
checkpoint use the same text snapshot as Claude. The temporary file, when used,
is deleted after the request.

The echo driver supplies offline test answers. Other protocols currently refuse
side questions by provider name, and their slash menu omits `/btw`. Merely
forwarding `/btw` to a provider would queue it as a normal turn instead of
providing a temporary answer.

`threads.btw` returns admission immediately; `thread.btw` delivers the answer or
error to subscribed clients with its request ID. Inference must not occupy the
serialized WebSocket request queue. One side request runs per thread; dismissal
cancels only its request ID. Archive and core shutdown cancel pending requests.

After a successful answer, the compact "Fork" button creates and opens
an idle fork. It carries the bounded text snapshot captured for the side
request, followed by its question and answer. Later output from the original
thread stays there. The fork uses a fresh native session, the original selection
and folder, and normal tool permissions on its next turn. It does not create a
worktree or automatically run another turn. Copied usage and checkpoints are
cleared. Closing the answer, replacing it or leaving the chat discards its fork
context. Completed answers expire after ten minutes, and the core keeps at most
64 of them in memory; nothing is persisted until the user forks.
