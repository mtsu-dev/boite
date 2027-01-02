# Usage

Settings > Usage shows what the agents spent through Boite: tokens, the API
equivalent cost and turns, per day, provider, model and thread. Settings >
Limits is its own tab beside it, holding the subscription windows each provider
last reported. Everything on the usage page comes from turns the core already
recorded in its journal. Boite never estimates a token count; it prices the
reported tokens at each model's public API rates ([The API
estimate](#the-api-estimate)).

## The page

- The range is 7, 30 or 90 days, ending today. The measure is tokens, API cost
  or turns, and every card follows it. The provider and project filters apply
  to the chart, breakdown and thread ranking, using each turn's execution
  provider and its thread's project (`usage.history` `projectId`; `null` is
  the threads in no project). Removed projects are offered, tagged Removed.
- The page opens on All machines: it asks each connected core for
  `usage.history` over the same days and draws each answer as it lands. A
  machine not connected or whose read failed is named above the page and left
  out of the totals. The machine menu narrows to one; a project picked on
  another machine reads that machine only.
- Answers are remembered per window, 24 filter sets per machine: going back
  to a range or filter shows the last answer at once, dimmed while it is read
  again. A `turn.finished` rereads only the machine it came from, at most once
  every 1.5 s, and only the newest request of a machine writes the page.
- The overview gives the total for the range, a bar of each provider's share,
  one row per provider that ran in the range, and the chart. Each provider has
  its own colour (`--provider-<id>` in `tokens.css`, one lightness and chroma
  per theme); a provider Boite does not know gets a hue drawn from its id.
  Each row and the total show how many turns reported tokens and costs.
  Missing reports stay unknown; partial totals include only known data.
- The chart is a column chart stacked by provider, one column per local
  calendar day. Hovering or tapping a column opens every provider's value for
  that day. The chart also takes the keyboard focus: the arrow keys, Home and
  End move between days and a screen reader reads the same values.
- Biggest threads are the ten threads that spent the most by the chosen
  measure, the first drawn larger. A click opens the thread's page
  (`UsageThreadPage.svelte`, `usage.thread`): its totals, a chart by model
  (golden-angle hues), its models with their rates, its subagents, and its
  turns newest first, 50 at a time. Totals and reporting coverage count the
  entire filtered range. The chart, model breakdown and turn list keep up to
  the latest 2,000 matching turns and the chart names that limit. Open the
  conversation shows only for a thread still in that machine's list.
- Projects ranks what each project spent (`UsageHistory.projects`, which
  ignores the project filter); a click narrows the page to it.
- Breakdown lists each model with its turns, tokens, input, output, cache and
  cost. A model recorded with its provider's prefix, as a delegated thread
  records `claude/claude-opus-5-5`, shares the row of the same model without
  it. The "i" beside a model gives the public rates its tokens were priced at,
  or says the cost is the one its agent reported. By day is the same table
  with one row per day that had a turn, which doubles as the chart's table
  view. The line under it names the price table: live from models.dev with its
  date, or the one bundled with the core (`UsageHistory.pricing`).

## The limits tab

- The windows come from `quotas.list`, the same source as the tray popup, and
  an account whose provider reports no limit, or whose monitoring is off, is
  named once under "Not monitored".
- The tab reads the quotas itself and follows `quotas.updated`, so opening it
  costs one call and no history. It reads once the connection is ready and
  again after a reconnect. Its own refresh button asks the providers again. A
  failed `quotas.list` shows its reason with a retry button.
- A switch in "Tracked accounts" changes that account alone: `quotas.configure`
  answers and broadcasts every other account's reading unchanged, and the tab
  reads again whether the switch went on or off.
- Providers refresh independently, with up to two accounts per provider in
  flight. Each `quotas.progress` event carries the request ID and one account's
  result, and goes only to the connection that sent that request; the final
  response retains the account order. Both events and calls remain owner-only.
- In the tray and the limits tab, existing bars lose saturation while their
  account is pending. Each answer updates its bars and restores their colour
  with a transition. A slow provider does not hold up the others. Cache and
  failure backoff still apply to refreshes.
- The core keeps each account's last successful reading apart from that cache.
  A read that fails, even after an account or provider change cleared the
  cache, returns those windows with the error: the tab dims them and labels
  them "Last successful reading" with its time. The reading is dropped only
  when it stops belonging to the account: removed, switched off, signed in
  under another identity, or its saved login switched by a plugin.
- An account with nothing read yet says it is being read while a read runs.

### Alerts

A bell in the header of each card, a Douane entry's included, folds out the
account's alerts: for 5 hours and for weekly, the shares left that notify,
as the bars count them. 50 %, 25 % and 10 % toggle on and off, several at
once; Custom adds any whole percentage from 0 to 99 as a chip of its own,
which a click removes. Six at most per period. A period shows only when the
account reports a window of it. The bell lights up in the accent colour once
an alert is set, and its tooltip lists them.

- `quotas.alert { accountId, period, thresholds }` saves one period. `period`
  is `fiveHour` or `weekly`, `thresholds` the shares left (`quotaAlertThresholds`
  keeps them distinct, highest first); an empty list turns the period off.
  Anything else is refused with the field and the expected values. It takes a
  Boite account or a `proxy:` entry the list holds now, or one that still has
  alerts, to turn them off; it answers every row like `quotas.configure` and
  broadcasts `quotas.updated`. Each row carries its `alerts`. A paired phone may
  call it: it decides when a reading the phone already sees notifies.
- `quotaAlertPeriod` in the contracts reads the period from a window's id and
  label: Claude's `five_hour` and `seven_day`, Codex's `5 hours` and `Weekly`,
  OpenCode's `rolling`, Antigravity's `Gemini · 5 hours`, Douane's
  `five-hour`, `seven-day` and `window-18000s`. A window scoped to a model or a
  group (`Weekly · Opus`) counts for its period and names its scope in the
  notification. Daily, monthly and credit windows have none.
- `QuotaAlertStore` (`packages/core/src/quota-alerts.ts`) looks at every fresh
  reading: a successful read, a Codex or Muse observation (even one with no
  full read to merge into), each answer of the gateway. A failed read's stale
  windows, a window whose reset time passed, a read that began before the
  window alerted and a read that lands after monitoring went off never alert.
  Another login on the same account starts its windows over. Each threshold
  of a window alerts once when what the window has left falls to it, and
  again only after its reset time passed or it climbed 10 points back above.
  A reading past several thresholds at once sends one alert, for the lowest.
  The thresholds that alerted are kept in the journal, so a restart does not
  repeat them. Choosing a threshold a window has already fallen to marks it as
  alerted: the user is looking at it.
- While any alert is set, the core reads the watched accounts every five
  minutes, with no client open: one HTTP request per account, a short
  app-server for Codex, one gateway request for Douane entries. The cache and
  the failure backoff still apply. An account with no alert is never read for
  it.
- An alert is the `quotas.alerted` event and a Web Push of kind `limits`
  ([phone](phone.md#choosing-which-notifications)): the account in the title,
  `5-hour limit: 8% left` in the body, labelled `limitFiveHour` or
  `limitWeekly` with `values.percent`, which the phone's words fill in its
  language. A desktop shows a toast whatever is on screen; a click opens
  Settings, Limits, on the machine that sent it. A tapped push, or a page's
  notice through the service worker, opens Limits the same way
  (`?limits=1&member=<core id>` with no window open).

### Gateway quotas

With the Douane [subscription proxy](providers.md#subscription-proxy) enabled,
the core reads `GET <api>/v1/quotas` itself. The request sends the proxy key as
a Bearer token, refuses redirects and gives up after 15 seconds. A body over
1 MiB is refused, whatever its `Content-Length` claimed. The body is checked
field by field: strings are bounded and stripped of control characters, and a
row that breaks the contract is dropped. An error names the HTTP status or the
failure. It never quotes the body, which can echo a credential.
`crates/core/src/gateway/quotas/said.rs` holds the reader.

- Each entry becomes a `quotas.list` row with the id `proxy:<provider>:<entry>`
  and a `gateway` field: the plan, the entry's status (ready, cooldown, error
  or disabled), the credits, the display mode and its account count. The tray
  popup, the sidebar glance and the quota order therefore show them like any
  account. While Douane is enabled, the list holds only its entries: the
  machine's own logins, whatever their provider, are neither listed nor read.
  `quotas.configure` refuses a `proxy:` id, because the gateway decides what it
  reports.
- The gateway alone decides which groups there are, what each is called and what
  it looks like. `name` is shown as it comes, and `logo` holds one or two images,
  `dark` and an optional `light`: `data:` URLs of an SVG, PNG or WebP, at most
  48 KiB and 2048 pixels a side each. Anything else is dropped. A new service
  therefore needs no change here, and nothing in the interfaces names one. A
  group without a logo, as from a Douane that sends none, keeps the mark of the
  agent its id names, else the initial of its name.
- The lists carry no image, because `quotas.updated` goes to every client at
  each reading. The core keeps the images apart (`gateway.logos`) and puts a
  `logo` on the group and on each row: a version made from the image.
  `subscriptionProxy.logo` answers that version, to a paired device too. The web
  interface asks once per version (`lib/quota-logos.svelte.ts`), the window once
  per version, size and theme (`crates/app/src/logo.rs`). An image that changes
  has another version.
- A window's `outside_percent`, when Douane sends it, becomes `outsidePercent`:
  the points of that account-wide window no call through Douane explains. A
  value outside 0 to 100 is dropped rather than clamped, and a missing one stays
  missing. The sidebar glance prints it in the danger colour from 5 points on
  (`QuotaOverview.svelte`); `outsideNotice` in `lib/outside-usage.ts` names the
  account with the largest share from 10 points on.
- The cadence is the native one. A list within a minute of the last read
  reuses it, and the refresh button reads again. `subscriptionProxy.quotas`
  returns the gateway's state (`ready`, `unavailable`, `unsupported` or `off`)
  and `subscriptionProxy.quotasUpdated` follows it. A paired device reads both,
  without `refresh: true`. A phone gets the rows from its core and never
  reaches the gateway, so it draws the same native bars as the desktop instead
  of embedding the dashboard.
- Limits shows one heading per provider the gateway reports, then one card per
  entry. Each card has its window bars, reset times, plan, status and credits.
  A credit with a known share draws a bar too (`creditWindow` in
  `lib/quota-display.ts`): a `%` unit read as is, or `used` or `remaining`
  against a positive `limit`, with the credit's `reset_at` as `resetsAt` and
  the amount ("3.2 of 20 USD left") in place of the percentage. A balance with no
  ceiling stays text, and so does a credit whose id a window already carries.
  The bar is drawn by the page only: it is not a window, so the pool, the
  glance and the usage-limit resume ignore it until the gateway reports that
  allowance as a window.
  An `average` entry is named by its provider and account count, such as
  "Antigravity · 10 accounts". Open dashboard opens the gateway's page in the
  system browser.
- A failed read keeps the last good entries, dimmed, under one card naming the
  error. A 404 means an older Douane: the state turns `unsupported` and Limits
  falls back to the embedded dashboard, as it does for CLIProxyAPI. Changing
  the proxy configuration drops the previous gateway's entries.

## Quota sources and freshness

Settings > Limits and the tray show monitored, signed-in accounts. Providers
contains setup and account controls without usage. With no signed-in account,
Limits and the tray offer connection. Monitoring switches are under Tracked
accounts in Limits; the tray has no switch. [Accounts](accounts.md) owns login
and isolation.

Reset times show a weekday for the next seven local calendar dates. More distant
resets and dates before today show a day and month, adding the year when it
differs from the current one. Every limits view keeps the device's preferred clock format.

Each monitored, signed-in account has its own row or card, with its label and
provider logo, including accounts labelled `Default`. Rename under Tracked
accounts changes the label, including default CLI accounts. Save commits it;
Cancel or Escape keeps the previous name. Open
quota views update the label immediately while retaining their cached windows.

| Source | Read behavior and limits |
| --- | --- |
| Claude | OAuth usage endpoint for file logins; Keychain, Credential Manager or expired-token logins fall back to asking the CLI for usage with `skipBehaviors: true`, no prompt queue, tools or hooks. Fallback can omit resets and paid usage. |
| Codex | `account/rateLimits/read`, without opening a conversation; a running session's `account/rateLimits/updated` refreshes it (below) |
| Muse Code | Last `usage/changed` observation from an existing host supporting that event; no host or prompt starts to refresh limits |
| Grok | Credit percentage or legacy credit amounts from the selected CLI login's billing endpoint |
| OpenCode Go | Rolling, weekly and monthly limits from its Go usage API, using its own saved API login or the default account's `OPENCODE_API_KEY`. OpenCode 2 accounts read the key from their own database |
| Antigravity | The managed server's sign-in under `GEMINI_HOME` (`antigravity-acp/acp_token.json`): its refresh token is traded for an access token, held in memory until a minute before it expires, then the Cloud Code `retrieveUserQuotaSummary` buckets (5 hours, weekly, per model group). A summary without Gemini is completed with the Gemini quotas of `fetchAvailableModels`, and an empty one is replaced by all of them; there a missing `remainingFraction` beside a `resetTime` means nothing is left, while in the summary it means unknown. The requests carry the `User-Agent` of the managed agent at its shipped version, because Google leaves Gemini out for `antigravity/hub/1.0.0`. Both endpoints are asked and their buckets merged, a bucket both report keeping the higher use. When one fails and Gemini is missing, the windows read count and are shown over the last known ones, with the error. Nothing is spawned |

Quota readers live in `packages/core/src/quotas.ts`, `quota-readers.ts` and
`antigravity-quota.ts`, with Claude's fallback under `drivers/claude/quota.ts`. Successful snapshots cache for
one minute; manual refreshes are at least ten seconds apart and failures back
off for five minutes. A change to one account (a rename, a login check, a
removal) clears that account's cache alone; reads of other accounts in flight
still land in theirs. A provider change clears every account. A failed read
returns the last successful windows as stale with its error and timestamp. Unknown percentages remain unavailable. Failed
reads never advertise old resets or credits as available. Unsupported providers
report unsupported limits rather than using local token totals as quota.

Muse observations stay in memory per account with their original observation
time, including over-quota readings. Before the first observation, after
monitoring is disabled or with an older host, the source is unavailable. Its
schema supplies no paid credit balance or banked resets.

A running Codex session merges each sparse `account/rateLimits/updated`
notification into a full `account/rateLimits/read` of that same process, read
again once it is a minute old, and forwards the result to `QuotaStore.observe`
(`drivers/codex/rate-limits.ts`). The store merges it into the last full read
of that account: the windows it carries replace theirs, the others
and the banked resets stay. The merged row stands as a successful read timed at
its observation, so the next list returns it without starting an app-server
until it is a minute old. Updates stand in for a read only within five minutes
of the last full read and are dropped when no full read is held; the next list
then reads again. A reading older than the one held is ignored, and
`quotas.updated` goes out only when the values changed.

### Resets and paid allowances

Claude reads banked reset grants through `cedar_ember=1` with the installed CLI
version in its user agent. Unknown versions or an ineligible response supply no
usable resets. Counts include eligible, usable, unpaused, unexpired grants and
show the earliest expiration. Codex retains a reported reset-credit count even
without optional grant details. Only counts and expiration times reach the client.

On Limits, an owner can use a banked Claude or Codex reset after confirmation
names the account and the irreversible consumption of the available reset
closest to expiration. Cancel is focused; Cancel, Escape and outside clicks
send nothing. The action is disabled while pending. Paired devices and agents
cannot call `quotas.reset`.

The core uses the selected account's isolated login and chooses the earliest
usable grant or credit. Codex refuses consumption when credit details are
missing or partial. Concurrent requests for one login share an attempt;
uncertain requests retain their idempotency key and selected credit across
restart. Limits refresh after a provider outcome. An applied reset followed by
a failed refresh is reported and leaves a stale reading. Paid-usage settings
are unaffected.

Once a subscription window is exhausted, Claude's confirmed enabled, positive
monthly spending budget appears as a percentage of its cap. Codex's positive
reported balance stays visible even before exhaustion; it does not establish
that automatic paid usage is enabled. Missing, disabled and zero allowances
remain hidden.

Grok renews an expired login when its file contains the required refresh fields,
saving the result in the same file and preserving other logins. Concurrent
renewals share a request. A billing 401 permits one renewal and retry; 403
retains the access error. Rejected refresh requires `grok login --device-auth`.
A dated credit period with an omitted proto3 percentage means zero usage;
a missing report or malformed percentage stays unavailable. Account failures
remain visible beneath their provider.

The shipped quota adapters and their fixtures define accepted response shapes.
External format references are
[CodexBar's source notes](https://github.com/steipete/CodexBar/tree/main/docs) and
[Grok's billing
schema](https://github.com/xai-org/grok-build/blob/main/crates/codegen/xai-grok-shell/src/extensions/billing.rs).

### Tray window

The tray and sidebar share a compact popup. Each account row shows its windows
side by side, with a reset icon, full weekday and local time. Expanding shows
each window's allowance and reset time. Exhausted accounts put credits or their
monthly budget first; "Using credits" requires confirmed paid-usage activation.
The browser retains the last reading while refreshing, including after restart.

Drag a row's handle to reorder subscriptions, including on touch screens.
Arrow keys, Home and End work from the focused handle; long lists scroll near
an edge. The core saves and broadcasts the order per machine to the app and
tray. New subscriptions follow ordered ones. The Limits monitoring list keeps
its account order.

The popup opens after 100 ms of continuous hover; leaving cancels and clicking
does not bypass the delay. On Windows it fits the monitor's work area and
reserves an auto-hidden taskbar's full height. Pointer sampling every 150 ms
closes it after two readings outside the icon, popup and connecting gap;
tray moves can restart hover without a leave event. Windows 11 draws rounded
corners and a border; Windows 10 keeps the opaque popup square.

Usage provider colours come from `--series-1` to `--series-8` in `app.css`, with a
light and a dark set. The order is fixed (Claude, Codex, OpenCode, Grok,
Antigravity, pi, Muse Code), so shipped providers keep their
colour whatever the range shows. Custom providers have individual rows and
series, reusing the last two palette colours as needed.

## `usage.history`

The UI sends the day boundaries and the core sums the finished turns between
them in SQLite:

```ts
'usage.history': { params: { edges: Timestamp[]; providerId?: ProviderId; projectId?: ProjectId | null }; result: UsageHistory };
```

For file-backed journals a worker runs the queries on a read-only connection
in one transaction. History requests run one at a time. Disconnecting cancels
the request, including while it waits. Project filtering happens before the
ranking query decodes usage. The project selector still has totals for all
projects.

- `edges` are 2 to 367 strictly ascending timestamps in milliseconds. The UI
  sends the client's local midnights, so a day is the user's day whatever time
  zone the core runs in, and a daylight saving change gives a 23 or 25 hour day
  rather than a shifted one. Anything else is refused with `InvalidParams` on
  the `edges` field.
- Bucket `i` holds every turn with `edges[i] <= finishedAt < edges[i + 1]`. A
  turn finishing exactly on an edge belongs to the later day. Running and
  queued turns have no `finishedAt` and are not counted; errored, stopped and
  compaction turns are.
- `rows` has one entry per bucket, provider and model that had a turn. The
  provider and model are the ones the turn ran on (`turns.execution`), so a
  thread that switched models mid-conversation splits correctly. A turn recorded
  before schema 9 has no execution and falls back to its thread's provider and
  model.
- `turns` counts every turn and `reported` the turns that carried a usage
  report. `priced` is every reported turn when the row's model has public
  rates, else the turns whose agent reported a cost. A turn without usage adds
  a turn and no tokens. `usage.costUsdEquivalent` is null when no turn of the
  row was priced, so "no price" and "$0.00" stay different. `price` names the
  model and the rates the row was priced at, null when none matched.
- `threads` is the union of the top ten threads by tokens, by cost and by
  turns, unordered. The UI ranks them by the chosen measure.
- `incognito` sums the turns in range of incognito conversations and every
  thread below them (subagents at any depth, workflow steps, and children of
  a parent on another machine that said it was incognito or, as an older
  caller, could not say), archived ones included, under the same `providerId`
  and `projectId` filters. With no `projectId`, it adds the removed turns
  marked `unsure`. The rows
  count those turns until the conversation is erased; the Discord presence
  takes them back out ([presence](presence.md#the-words)).
- An optional non-empty `providerId` filters execution providers before the
  thread ranking, including turns in conversations that later switched
  providers. Recorded turns remain available even after their provider is
  removed or no longer configured. History is empty only when no recorded turns
  match the requested provider and range.
  Legacy turns with no provider identity remain in the all-provider totals as
  "Unknown provider"; they have no individual filter option.
  If an older core returns rows or conversations from other providers for a
  filtered request, the page reports the unsupported filter and asks for an
  update instead of showing those totals as filtered usage.
- A removed project keeps its conversations and turns. Usage can still filter
  by that project and show its ranked conversations to the owner. Paired
  devices see the same unfiltered totals. Their project filters, rankings,
  per-thread totals and turn details use the same visibility as the project
  and conversation views. A removed project has no named entry on a paired
  device, and deleted or hidden conversations have no entry even as subagents
  of a visible conversation. Adding the folder again
  restores the project and reopens the conversations archived by the removal.
  When a deleted conversation is purged,
  its turns leave the journal. The same transaction first copies each finished
  turn into `removed_turn_usage`: the time it finished, the provider and model
  resolved as above, and its stored `Usage`. Nothing there names the turn, its
  conversation or its project. Buckets, the `providerId` filter and the count of
  turns without usage read those rows like live turns, so the chart and totals
  stay as they were. `threads` ranks only the turns still in the journal, so an
  erased conversation leaves the ranking. A conversation in the deleted list
  keeps its turns until the purge. An incognito conversation, and the threads
  below it, keep nothing ([drafts](drafts.md#incognito)). A subagent whose
  remote parent could not say whether it was private keeps its turns marked
  `unsure`: the page counts them, and `incognito` takes them back out. Turns erased before
  schema 48 are not recovered.

The query reads the `turns_by_finished` index on `turns (finished_at)`, created
on open when the journal lacks it, and `removed_turn_usage_by_finished` on the
kept rows. `EXPLAIN QUERY PLAN` shows
`SEARCH t USING INDEX turns_by_finished (finished_at>? AND finished_at<?)` and
`SEARCH t USING INDEX removed_turn_usage_by_finished (finished_at>? AND finished_at<?)`.

### What each field means across providers

A turn stores its tokens as four disjoint buckets (`Usage` in
`packages/contracts/src/usage.ts`): `inputTokens` holds neither cache count,
so input, output, cache reads and cache writes add up to what the model
processed. The driver normalises them before the turn is saved. Codex's
app-server counts both cache counts inside its input, and
`drivers/codex/mapping.ts` takes them out once; Claude, the ACP agents and pi
already report them apart, and Muse's counts are stored as it sends them. `cacheWriteHourTokens` says how many of the
writes went to a one-hour cache: the Claude driver reads it from the result's
`cache_creation` split and counts every write as an hour write when the split
is missing, since Claude Code writes for an hour. Pi passes Anthropic's
`cacheWrite1h` through and records it the same way. The core stamps
`buckets: 1` on each turn's usage as it takes it from the driver.

Every reader, `usage.get`, `usage.history`, a session's fallback total,
delegation and workflow totals and a mochi's budget, sums the turns through the
SQL groupings of `journal/usage-sums.ts` and one reading of each group
(`groupUsage` in `usage.ts`). Marked buckets are summed as they are and never ask the
provider's descriptor, so editing or removing a provider leaves those turns
unchanged.

A turn an older core recorded has no `buckets` and is never rewritten, since
nothing in it says which protocol counted it. Every reader takes it as its
provider's current descriptor says, with the shipped `codex` and `claude` ids
as the fallback: Codex input loses its cache counts and Claude Code writes
become hour writes. A `usage.history` row's `estimated` counts such turns,
because editing or removing the provider changes how they read.

### The API estimate

The cost of a row is its tokens at the public API rates of the model its turns
ran on. `packages/core/src/pricing/rates.json` lists those rates in USD per
million tokens for the text models Anthropic, OpenAI, Google, xAI, DeepSeek,
Moonshot, Z.ai, MiniMax, Mistral, Alibaba and Meta released since 2025, with
the date it was generated. Each model is four numbers (input, output, cache
read, cache write) because the table ships in the core bundle, whose size CI
checks ([bundle growth](ci.md#bundle-growth)). `bun scripts/model-rates.ts` regenerates it from
[models.dev](https://models.dev), the catalogue OpenCode prices with; a path
argument reads a saved copy instead. The filter that picks the models is
`packages/core/src/pricing/reduce.ts`, shared by the script and the fetch
below. `packages/core/src/pricing/index.ts` matches a model and computes the
cost.

#### Fetched rates

A model released after a build is priced without a new release: the core
fetches `https://models.dev/api.json` itself (`packages/core/src/pricing/live.ts`).

- Nothing happens at startup. `initPricing` in `core.ts` only records the data
  directory. The first price lookup reads the cache, and starts a fetch in the
  background when the cache is missing or more than 24 hours old. The lookup
  stays synchronous on the table in memory; the next one sees the new rates.
  One fetch runs at a time.
- A lookup that finds no model forces a fetch, at most once an hour and once
  per unknown id. The placeholder model `default` and an empty model never
  fetch. After a failure, nothing is fetched for an hour.
- The request is a plain GET with the user agent `boite`, no user data, a
  10 second timeout and redirects refused. It sends the stored `ETag` as
  `If-None-Match`; a 304 keeps the table and moves its fetch time, so a day
  with no change costs one round trip.
- The catalogue (about 7 MB) is reduced by the same filter as the script, and
  only the result is written, atomically (a temporary file, then a rename), to
  `<BOITE_DATA_DIR>/pricing/rates.json`:
  `{ source, fetchedAt, etag, models }`, about 150 entries, under 10 KB.
- A catalogue without an `anthropic` or `openai` section, or that keeps fewer
  than half the bundled ids, is rejected: the previous table stays and one
  warning is logged. So is an HTTP error, a timeout or a bad JSON body.
- The table a lookup reads is the bundled one overlaid by the cached one, so a
  cache from an older catalogue never removes a model the build knows. Offline,
  a cache of any age is used, else the bundled table. A model neither knows
  keeps the cost the agent reported, as before.
- `pricingStatus()` (`usage.history`'s `pricing`) says `live` with the cache's
  source and fetch time when a fetched table is in use, else `bundled` with the
  date in `rates.json`.
- The admin policy key `modelPrices: false` stops the fetch
  ([admin policy](enterprise.md)); the cached and bundled tables still price.
  `BOITE_MODEL_PRICES_URL` names another catalogue, and an empty value fetches
  nothing: the test preload and the E2E cores set it empty, and a process that
  never called `initPricing` (a test, a script) never fetches.

- A model id matches without its route or variant: a provider prefix
  (`claude/`, `codex/`, `anthropic/`), Bedrock's `anthropic.`, Vertex's
  `@date`, a `[1m]` context tag, an effort suffix (`-high`, `-xhigh`, `-max`)
  and a release date. A Codex build (`gpt-5.1-codex`, `gpt-5.1-codex-max`) is
  priced as its model; a smaller one (`gpt-5.1-codex-mini`) is not.
- Claude Code writes its prompt cache for an hour, and its transcripts show
  nearly every write at that lifetime. Anthropic bills it at twice the input
  rate, where the list gives the five-minute rate, so a turn's
  `cacheWriteHourTokens` cost twice the input rate and its other writes the
  listed rate. A row's `price` shows the write rate most of its writes paid.
  Pi records the hour writes Anthropic reports to it; OpenCode records none
  and keeps the listed rate.
- A rate the list leaves out is the input rate, which is what a provider
  without a cache discount bills.
- Rates are the base tier. A request past a long-context threshold (Claude
  Haiku 5.5 past 100K tokens, GPT-6 past 272K, Grok past 200K) costs more, and
  the journal keeps one sum per turn, not each request's size, so such usage
  is underestimated.
- Tokens are what the agent reported for the turn. Claude's `usage` leaves out
  the CLI's own side requests, which its `total_cost_usd` includes. A
  `/compact` result reports a zeroed `usage` (Claude Code 2.1.316, measured
  2026-10-31) while its `modelUsage` grows by the summary request, so the
  driver records what the running totals grew by, every model summed, with the
  one-hour writes `cacheCreationEphemeral1hInputTokens` counted. When the
  totals before the turn are unknown, a resumed session whose last turn saved
  none, the turn keeps zero tokens and the usage page adds the cost it
  reported. A cold process counts as restored only when every bucket holds at
  least what the session's last turn saved. A compaction has no own usage to
  tell its summary request from restored totals, so a cold one reads as
  restored only after a turn with tokens showed the same Claude Code version
  restoring (`agentTotals.restores`); before that, or when it holds less than
  the session did, it records no tokens and no cost, since an older save plus
  the summary looks like a fresh start. Claude Code 2.1.316 restored a resumed session's totals from its
  transcript on every cold resume probed on 2026-10-31, a compaction and a
  resume after another session in the same folder included. A turn an older core recorded without `buckets` and without tokens
  adds nothing: before 2026-10-13 such turns were charged a resumed session's
  whole total.
- A model the list does not know, including a provider's default model
  recorded as null, keeps the cost its agent reported: the Claude SDK's
  `total_cost_usd`, an ACP `usage_update` priced in USD, or pi's reported cost.
  A row with neither has no price, and the cost measure names its provider
  under the chart instead of counting it as free. Grok reports no tokens, so
  it stays unpriced even with rates.

Rates come before a reported cost because the reported figures were wrong
where they mattered. Codex and Grok report none. Claude's `total_cost_usd` is
a running total the driver takes apart: when a resumed CLI restored less than
the journal held, the turn used to be charged the whole restored total, and
the journal's larger sum made the next resume do the same, so a long thread
grew to several times what its tokens cost.

Claude's `total_cost_usd` is a running total: it grows across the turns of a
warm process, and a process that resumes a session restores the total its
transcript saved when the session's last process ended. That save holds only
what that process counted, so after a process that started from zero it is less
than the sum of the session's turns. Each turn records the CLI's totals as its
result left them (`Turn.agentTotals`: the cost and the tokens of `modelUsage`,
summed and as `held` buckets),
and a cold turn, or a later attempt of the same turn, measures from the last of
them: when the result's `modelUsage` holds those tokens on top of its own, the
turn is charged the difference; when it holds less than half of them, the CLI
started from zero and the turn is charged the whole total. Anything between, or
a total below the saved one, means an older save came back: the turn's share is
unknown, so it records no cost and the usage page prices its tokens. A
compaction reports no tokens of its own to set apart, so it is charged the
difference only on a whole restore its CLI version already showed, and is
never read as a fresh start: any other case records no cost. A result
with zeroed totals, as a startup error reports, records none. Turns recorded
before `agentTotals` fall back to the sum of the session's turns.
A session compacted in the background ([context](context.md#background-compaction))
is a copy whose CLI counted the whole session again, and the CLI that resumes
it restores the copy's totals. The swap keeps them: a turn that goes on on
the copy measures from them (`StepDecision.swap.totals`), and the totals it ends
on are filed under the generation it moved to (`AgentTotals.sessionGeneration`).
After a swap between turns, the first turn of the new generation reads them
from the `session-totals:<thread>` setting, written at the swap. Before
2026-11-15 each of these turns was charged the copy's whole restored total: in
a real journal, 226 mochi turns carried $28,467 for $240 of tokens at rates.
The ACP `usage_update` cost is the session's running total in the same way,
and each turn is charged what it added. The driver measures from the last
total the same process reported, in an earlier turn, between turns or while a
`session/load` replayed the history; a session the process created starts at
zero. A process that loaded the session and has reported nothing yet starts
from the session's earlier turns in the journal, because the protocol defines
the cost as the session's and OpenCode sums it from the session's stored
messages. When such a first total comes in below that sum, the turn is charged
the total, and the driver takes that agent to count every process from zero:
its later cold turns are charged their whole total until the core restarts or
the provider is reloaded. A `usage_update` with no token counts still records
its cost.
A cost that still comes in far above the turn's tokens at rates (more than
three times plus $0.25, `COST_GUARD` in `packages/core/src/usage.ts`) reads as a
running total charged again: the turn records no cost and a
`turn.cost.implausible` warning gives both figures. The usage page then prices
its tokens, and a reader of one turn, such as the `turn.finished` log, takes
them at rates too and marks them `costAtRates`. The 95th percentile of the
ratio in a real journal is 2.6. ACP is left out, because its next cold turn
measures from the sum of the reported costs; a model without rates is not
judged.
On a subscription the figure is what the same tokens would cost on the API, not
money spent.

A mochi's daily budget and its status's `today.costUsd` use the same rule
(`priceGroup` in `packages/core/src/usage.ts`) over the mochi's thread and the
threads below it, subagents included ([mochis](mochis.md#budget-and-limits)), so
the budget and this page agree on what a turn cost.

## When a provider refuses a turn

Two refusals mean the provider is unavailable, not that the request is wrong.
The driver reports them as `TurnResult.refusal`, only when the agent names
them without doubt; any other failure ends the turn as before.

| Driver | Model at capacity | Usage limit, with its reset |
| --- | --- | --- |
| Codex | `codexErrorInfo` `serverOverloaded`, or "Selected model is at capacity" | `usageLimitExceeded`, or a spend cap (0.179): `apiKeySpendLimitExceeded`, `projectSpendLimitExceeded` and `organizationSpendLimitExceeded`, shown with Codex's own fixed sentence, or `gatewaySpendLimitExceeded`, shown with the gateway's own instructions; the reset is the latest spent window of `account/rateLimits/updated`, else the one the sentence names (never for a spend cap, whose text gives no reset: a time in a gateway's instructions is its administrator's own) |
| Claude | assistant error `overloaded` (HTTP 529, after the CLI's own retries) | assistant error `rate_limit`; the reset is the `rate_limit_event` marked `rejected` |
| OpenCode 2 | None | A `session.retry.scheduled` or `session.execution.failed` error that is OpenCode Go's "usage limit reached" or a subscription gateway's spent pool (`isGatewayUsageLimitText`); the reset is parsed from the sentence, else its `retryAfterMs` |
| Antigravity | Temporary account outage, HTTP 5xx, lost connection or stream timeout | ACP refusal, exhausted quota or HTTP 429, with the reset time or delay when available |
| echo | `[capacity:n]` | `[usage-limit:<ms>]` |

Antigravity can send an error as an ordinary text update followed by `end_turn`.
The driver holds the last chunk and checks the final new step in the session's
SQLite log under `GEMINI_HOME/antigravity-acp/conversations`. It reads only
the start of an error payload. A planner response can quote an error.
Without a readable log, only known terminal notices and ACP stop reasons
identify failures. A lost harness connection also retires the process so
the next attempt loads the session again. Browser and model replacement
notices go to progress and the provider log.

### Model at capacity

The same turn tries again up to three times, after 30 s, 2 min and 5 min
(`CAPACITY_RETRY` in `threads/turn-attempts.ts`). The thread stays running and
its row carries `retry` (`kind: 'capacity'`, the try's number and time), which
the conversation shows above the composer with a countdown and Stop retrying.
An attempt that wrote nothing but the error sends the same input again. Once
any attempt of the turn wrote text, reasoning or a tool call, the next try
resumes the same native session with a short continue prompt and no
attachments, so paid work is not redone. Stop ends the wait as a stopped turn;
`turns.cancelRetry` ends it as the failure it was. After the third try the
turn fails with the provider's sentence, as it did before. A core restart
during a wait fails the turn the usual way.

### Usage limit

The thread shows `recovery` with the interrupted turn and the reset time the
provider reported, even with automatic resume off. `turns.resume` accepts that
turn's ID and an optional model from the current account's catalogue. The model
only applies to the continuation. The admission commits the prompt, its receipt
and the cancellation of any automatic plan together. The continuation keeps its
saved selection if the core stops before sending it.

Settings > Limits has "Resume threads after a usage limit"
(`autoResumeLimitedThreads`, on by default). With it on, a turn that failed
on a usage limit plans its first resume 60 s (`MARGIN`) after the window resets
(`crates/core/src/turns/limited.rs`, `attempt: 1`, `attempts: 4`). The reset
comes from the agent's structured rate-limit event (`resets::counted` in
`crates/core/src/turns/resets.rs`), else parsed from the agent's error text
(`resets::after`), else the latest future window at 100 % in a fresh `quotas`
read of the turn's account (`crates/core/src/limits/room.rs`, or the Douane
gateway pool when routed through Douane); with none on a first failure, nothing
is planned. The plan sits in SQLite (`Timer::Retry` in
`crates/core/src/turns/resume.rs`, `Thread.retry` in
`crates/api/src/threads/row.rs`), so a restart arms it again. The row shows
it as `retry` (`kind: 'usage-limit'`, `at`, `resetsAt`, `attempt`, `attempts`)
with Do not resume.

If the resumed turn is still refused for the same window (a reset within
`SAME_RESET` = 120 s of the last resumed window, whether repeated as a
structured timestamp, a bare clock time anchored before the prior reset via
`resets::repeated`, or omitted, with no later future spent window in a cached
or fresh quota read), `limited::decide` schedules up to three bounded retries
after 2, 5 and 15 minutes (`AFTER_RESET`, attempts 2 to 4 of 4), then gives up
and leaves manual recovery (clearing any past `recovery.resetsAt`). A reset
within `SAME_RESET` from now counts as the same window too: a provider that
answers "retry in 30 s" to every refusal names another moment each time, and
would otherwise never run out of retries. When the provider or a quota read
reports a later reset than those, Boite waits for it (`reset + MARGIN`)
instead and resets the retry count to `attempt: 1`. Both the last resumed
window and the retry count (`Trouble.reset`, `Trouble.limit_tries` in
`crates/core/src/turns/resume.rs`) are persisted in SQLite so the bound
survives core restarts; they reset on a successful turn (including one ending on
a compaction via `limited::cleared`), a new user message (`resume::begun`), an
account or model switch (`limited::moved`, or a manual `turns.resume` on
another model), or a manual quota reset (`limited::freed`).

A plan can be back before that time: a reset spent on the provider's own
site, a window the provider empties. Every whole reading Boite keeps, whoever
asked for it, goes to `limited::reviewed`: a provider's answer
(`limits::keep`), what an agent says while it works (`limits::heard`) and a
gateway's answer (`gateway/quotas.rs`). A conversation on its first wait
(`attempt: 1`, reset still to come) resumes early when:

- a reading showed its plan used up since it waits, and this one still names
  each of those windows. Without the first, a reading with room only says that
  it does not know what the provider refuses. A failed, empty or partial
  reading, or one that leaves the spent window out, moves nothing;
- no window that applies to its model is used up, in `room::known`;
- nothing would drop it now: the owner paused its team, or its mochi may begin
  no turn. The pause can be over when the reset comes;
- it has resumed early fewer than three times (`EARLY`). The count lasts until
  the latest reset it did not wait for, and is dropped with the retry count
  above.

It then takes the road of a banked reset: due now, spaced from the others, and
`room::known` is read again when it fires. If the room is gone or unknown by
then, the parent of a far subagent does not want it now, or the provider
refuses without naming a reset, the announced time is planned again. A refusal
after that time has come gets the bounded retries above. The spent windows, the
count and that time are `Trouble.ahead`, in SQLite. Each refusal forgets the
spent windows: a new wait needs a new reading that shows them.

Claude says nothing of its plan while it works, and nobody may have Limits
open, so `Timer::Plans` reads the plans that somebody waits for: when a wait
begins, then every 15 minutes (`LOOK`). Each account has its own timer, however
many conversations wait on it, and a gateway has one. It stops when nobody waits
for a reset still to come, and a core that starts sets those that are missing
(`limited::recover`). It goes through `limits::read`, so an account whose
monitoring is off and the `quotaReads` rule are left alone, a reading under a
minute old is not asked again, and a failure waits five minutes (one for a
gateway). None of these reads is a model request, so none spends quota:

| Source | What the read is |
| --- | --- |
| Claude | `GET` of the OAuth usage page, else `get_usage` asked of the CLI, without a prompt |
| Codex | `account/rateLimits/read` of an app-server with no conversation |
| Grok | `GET` of the billing page, and a token renewal when the login is over |
| OpenCode Go | `GET` of its usage page |
| Antigravity | The quota summary, and the list of models when it lacks Gemini |
| Douane | `GET /v1/quotas`, without asking it to refresh |
| Muse Code | Nothing is asked: only its agent says it, while it works |

When several conversations wait on a usage limit, `limited::spread` spaces
their planned resume times at least 5 seconds apart (`STAGGER`), and
`limited::defer` / `Pace` enforce the same 5 second spacing at fire time (after
sleep, core restart, `limited::freed`, or an agent update hold) so overdue
conversations do not all resume in the same pass. While `attempt === 1` with a
known reset time, the web UI (`packages/ui/src/components/RetryCountdown.svelte`)
and native app (`crates/app/src/limit.rs`) show the reset wait and quota reset
time (a switch plan with no reset time shows the quota check on the new
selection instead); for post-reset retries (`attempt > 1`), both show the retry
countdown and attempt count ("Trying again in ..., try N of 4.") without
repeating a past reset time.

No initial reset timer is planned when the window had already reset before any
prior resume for that window, or for a compaction or a letter. A window that
resets while the core settles the failed turn still plans its resume. A mochi's
`routine` or `event` turn does plan one: a daily routine would otherwise be lost
until the next day, and the facts of an event turn are spent once it started.
When the plan fires, it is dropped or deferred instead if the setting went off,
the thread was archived, answered, stopped or is busy, its provider, account,
model or session generation changed, a card waits for the user, or the user
paused its team. A cache ping in the way stops and lets it go; it neither
cancels the plan nor counts as the turn that answered. When the owner switches a
thread's account, model or provider, the same transaction replaces its old timer
with a plan due immediately (`First::Room`). It checks the new selection's
subscription quota and applies the same guards before admitting the
continuation. A check with no confirmed quota drops the plan. A conversation
keeps manual recovery and can resume on a later switch. A delegated assignment
checks with its parent before resuming (`far::here::is_wanted`). The reading
must cover the selected route, such as the Codex Spark bucket or OpenCode Go
models. When Codex is set to its own model, Boite reads the configured model for
the quota check and passes it to the resumed turn. The thread keeps its default
selection. The switch can also continue an interrupted conversation whose reset
time is unknown.

Any other failure resumes by itself as an automatic resume
([restart handoff](restart-handoff.md#turns-that-stop-before-their-answer)),
shown as `retry` with `kind: 'auto-continue'`. When the failed turn's answer
draws an error card, that card counts the resume down with Resume now and Do
not resume, and no docked notice repeats it (`cardResume` in
`lib/one-status.ts`).

`turns.cancelRetry` and `turns.stop` cancel every kind; a paired phone may
call both, since cancelling spends nothing. `?fake=1&retry=capacity`,
`?fake=1&retry=usage-limit`, `?fake=1&retry=usage-retry`,
`?fake=1&retry=usage-switch`, `?fake=1&retry=usage-unknown` and
`?fake=1&retry=auto-continue` put each banner on a fake thread, the last one
on the failed turn's error card.

## Paired devices

A phone may call `usage.history`: it returns sums over the same finished turns
a device can already open, and the thread titles it names are the ones
`threads.list` shows it. The reason sits beside the entry in
`packages/core/src/access.ts`. A device also reads `quotas.list` and
`subscriptionProxy.quotas` with the bars the core holds: no refresh button, no
monitoring switch, no reset. A core older than that refuses the read, and the
Limits tab asks to update Boite on that machine. On a phone both pages are rows
of Settings, under Agents, and the two tabs of one screen.

## The fake client

`?fake=1` draws a believable ledger from `packages/ui/src/lib/fake-usage.ts`:
seven providers with their own models, rhythm and prices. Claude, GPT-6.1 Sol
and pi's Sonnet carry public rates, OpenCode's default model a reported cost,
and Codex's default model, Grok, Antigravity and Muse Code no
price. One Claude model is recorded with its provider prefix, a few turns have
no usage, and the threads match the fake sidebar. Each day's numbers come from a generator seeded with the calendar date,
so a reload shows the same history. Turns finished in the fake session are
added on top, and the uninstalled mode (`?fake=1&uninstalled=1`) starts empty.

## Tests

- `crates/core/src/turns/limited.rs` and `crates/cli/tests/it/turns/resume.rs`:
  bounded 2, 5 and 15 minute retries after a reset across restarts, later reset
  windows resetting the count, reset after a successful turn or new user
  message, staggering across multiple limited threads, and `CancelRetry` /
  `Stop` / `autoResumeLimitedThreads` / model-switch precedence.
- `crates/cli/tests/it/limits/early.rs`: the resume before the announced time,
  the readings that prove nothing, the bound across restarts, the announced
  time after a refusal, and the reads while somebody waits.
- `crates/app/src/limit.rs` and `packages/ui/src/components/ThreadRetry.test.ts`
  and `LimitsPage.test.ts`: the native and web retry banners (initial reset wait
  and post-reset retry count), countdown and cancel, and the switch.
- `packages/core/test/turn-availability.test.ts`: legacy TypeScript core tests.
- `packages/core/test/codex.test.ts` and `claude.availability.test.ts`: each
  driver's capacity and usage limit signals end to end.

- `packages/core/test/usage-history.test.ts`: edge boundaries, the provider and
  model split, turns without usage, stored buckets read as they are, pricing at
  public rates over an inflated reported cost, the hour cache write of a
  removed provider and of a mixed turn, the
  reported fallback, legacy turns, the top threads union, provider filtering,
  refused parameters and one real echo turn. Removing a project and purging a
  deleted conversation leave every bucket as it was, with and without a provider
  filter, at edges a millisecond apart; the kept rows hold no title, prompt,
  answer, path or id, and an incognito conversation keeps none. Turns an older core recorded are
  read through the provider's current protocol and counted as estimated, and
  `usage.get`, a session, a workflow and a delegation team sum an older and a
  newer Codex turn to the same buckets as the history.
- `packages/core/test/pricing.test.ts`: model id matching, the cache write
  rates, missing rates and the price list's coverage.
- `packages/core/test/claude.session.test.ts`: the warm running total, a
  resumed CLI with and without its totals, one that restored only its last
  process's save, a zeroed startup result, an older save, and one that restored
  less than the journal holds.
- `packages/ui/src/lib/usage.test.ts`: day edges, axis steps, the fixed colour
  order, unused and custom providers, reporting coverage, provider-scoped model
  names, prefixed models sharing a row, the price notes, the summaries and the
  fake ledger.
- `packages/ui/src/components/UsagePage.test.ts`: read failures and retry,
  stale responses after range or machine changes, legacy provider identities,
  and older cores that ignore the provider filter.
- `tests/e2e/usage.test.ts`: the page at 1280x800 and 390x844 in both themes,
  the tooltip staying inside the chart, keyboard reading, the three ranges, the
  phone entry, the limits tab on both widths and the device's Limits note.
  Captures land in `tests/e2e/.artifacts/usage-*.png` and `limits-*.png`.
