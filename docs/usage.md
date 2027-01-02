# Usage, cost and limits

Open Settings, Usage to compare work by provider, project or time period.
Open Settings, Limits to see how much of a subscription remains. API estimate
uses public rates and can differ from your bill.

On a desktop, click the count of conversations at work in the sidebar's foot to
see today's tokens across your connected machines, a curve by local hour and
the share of each provider.

Point at a turn's token count or open its details on a phone to compare
today with yesterday on the machine that ran it. The chart uses local hours.
It counts finished turns with usage reports and lists missing reports separately.
The info button beside the token total on the Usage page follows its filters.

## The Usage page

![Usage by provider with a partial token count and daily totals](images/settings-usage.png)

1. Pick the range, 7, 30 or 90 days, and the measure: Tokens, API estimate or
   Turns. Every card follows them. A turn is one message sent to an agent and
   its whole reply.
2. Pick one project or one provider from the menus to narrow the page; the
   providers that ran turns in the range come first. With more than one
   machine connected, a machine menu appears and the page opens on All
   machines. A chosen project or provider shows at the top of the overview;
   its cross clears it. The page keeps your choices until Boite restarts.
3. Read the overview for the total, each provider's share and the chart by
   day, Biggest conversations for the ten conversations that spent the most, Projects for
   what each project spent, and Breakdown for each model or each day.
4. Press a conversation to open its own page. Its totals and subagents follow the
   provider and date filters. The chart and turn list show up to the latest
   2,000 turns in that selection. Open the conversation takes you to it.
   Press a project to narrow the page to it.

- Tokens include cache reads and writes. A turn that reported no usage counts
  as a turn only. Partial beside a total shows how many turns supplied a
  measurement out of all the turns in the selection. Missing reports do
  not count as zero. The API estimate uses public rates and can differ
  from what you pay.
- The page counts only what Boite ran. The owner can still select a project
  tagged Removed and see its conversations in Usage. A paired device includes
  the same usage in the overall totals and lists the project and its
  conversations again when the owner adds the folder back. Purging deleted
  conversations keeps their totals. An incognito conversation keeps nothing.
- Each provider keeps its own colour on every chart. On a conversation's
  page its biggest model takes that colour and its other models their own.
- A machine that is not connected is named above the page and left out of
  the totals. When a read fails, Try again reads it again; the page also reads
  again by itself once the connection comes back.
- On a phone, Usage and Limits are separate entries under Agents in Settings.
  Limits on the bottom bar shows the same accounts; Limits page there opens
  the full page.

## The Whip

Every crack of the Whip is counted and kept. To see them, press Whip at the
end of the filters on the Usage page; press it again to go back to the
usage. The button shows while the Whip is on in Settings, Appearance.

- The range and the machine menu still apply. The top card gives the cracks
  in the range, Today, Best day, Streak (days in a row with a crack, today
  included once it has one) and All time, with a chart of the cracks per day.
- Most whipped conversations lists the ten conversations that took the most
  cracks, with the model they ran and when the last crack landed. The first
  is the favourite target. Press one to open it; a conversation deleted since
  stays in the list but no longer opens.
- Most whipped models adds up the cracks of every conversation per model.
- A crack counts for the conversation open when it lands, on the machine
  that holds it. A crack with no conversation open, or over an incognito
  conversation, counts in the totals only, under the list.
- To show today's count in your Discord status, see
  [Discord rich presence](discord.md).

## The API estimate

The cost is the tokens at each model's public API rates, from models.dev. On a
subscription it is what the same tokens would cost on the API, not an
invoice.

Boite reads the current rates from models.dev about once a day, so a new
model gets its price without an update. Offline, it uses the last table it
fetched, with the shipped table filling in models missing from it. The line
under Breakdown says whether Boite has fetched rates.

- The "i" beside a model gives the rates it was priced at.
- A model with no listed rate uses the cost its agent reported. A model with
  neither shows No price, and is not counted as free.
- Grok reports no tokens, so it has no price.
- Requests past a long-context threshold cost more on the API than the base
  rate Boite uses, so that usage is underestimated.

## Subscription limits

![Account quotas and reset times in Limits](images/settings-limits.png)

[See Limits on a phone](images/phone/limits.png).

Settings, Limits shows the windows each provider last reported for your
signed-in accounts, such as 5 hours and Weekly, with their reset times.

- Boite reads them again when the page or the popup opens. In the native window
  it also does so while either stays open, when the window comes back in front,
  after a turn and at the time a window resets. A bar is grey while its account
  is asked, and takes its colour back once that account answered.
- A bar is green, yellow from 30% left and red from 10% left. It turns sooner
  when the account would run out before its reset: yellow, or red when that
  comes within the hour.
- The thin upright line on a bar shows what an even use would leave by now. A
  bar that ends past the line has room; one that stops short of it goes too
  fast. The words beside the reset time say by how much and when it would run
  out: "12% ahead of pace, runs out around 16:40". It is an estimate from the
  use since the window began. A window whose length or reset is unknown has no
  line, and neither has a credit.
- Tracked accounts sets which accounts Boite asks. An account whose provider
  reports no limit is not offered there.
- Refresh quotas asks the providers again. A failed read keeps the last
  reading, dimmed and labelled Last successful reading.
- Behind Douane, an allowance with a ceiling, such as a monthly budget on an
  API key, shows a bar like a window: what is left, in percent or as an
  amount (3.2 of 20 USD left), and its reset when the gateway gives one. A balance
  with no ceiling stays a line of text.
- Pin model quotas puts a card over the app with the limits of the model in
  use. The button shows once Boite has read a limit.
- With a banked Claude or Codex reset, Use reset consumes the one closest to
  expiring, after a confirmation. It cannot be undone.
- The tray icon and the gauge beside Settings at the foot of the sidebar open the same
  limits in a small popup. A subscription connected through Douane has the name
  and the logo Douane gives it, which you change in Douane's dashboard. Drag a
  row's handle to reorder accounts. The account the open conversation runs on is highlighted and tagged
  This conversation when Boite can identify a single account.
- The sidebar gauge shows the percentage left for that account, using the
  same period as the main figure in the popup. Hover to see the account and
  period. If the reading is unavailable or several subscriptions could serve
  the conversation, the gauge appears without a percentage.
- A dot on the gauge means an account was used outside Douane. Hover to
  see which one.
- A paired device reads the same bars, without the refresh button, the
  switches or the reset.

Limits come from Claude, Codex, Muse Code, Grok, OpenCode Go and Antigravity.
Muse Code shows limits only once a running session has reported them.

## Quota alerts

1. In Settings, Limits, press the bell on an account's card.
2. For 5 hours or Weekly, pick the share left that should notify you: 50%,
   25% or 10%, or Custom for any whole number from 0 to 99. Six at most per
   period.

Each threshold notifies once per window, as a toast on the desktop and a
notification on a paired phone. While an alert is set, Boite reads that
account every five minutes, even with no window open.

## Resume after a usage limit

When a usage limit stops a request, the conversation shows the reset time
when the provider supplies it. Choose Resume to continue the request, or
Resume with another model to pick one available on the same account for that
turn. The model selected for later messages stays as it was.

Resume conversations after a usage limit, in Settings, Limits, is on by default.
A conversation stopped by a subscription limit resumes a minute after the limit
resets, or sooner when Boite sees that your usage is back. While a conversation
waits, Boite reads that account's limits every 15 minutes, which uses none of
your quota. It does not for an account you turned off under Tracked accounts.
If the provider still refuses the same window, Boite tries up to three
more times after 2, 5 and 15 minutes, then waits for you. If the provider
reports a later reset time, Boite waits for that reset instead. When several
conversations wait on the same reset, they resume a few seconds apart. Changing
its account, model or provider cancels the old timer. If Boite confirms quota is
available on the new selection, it continues the interrupted request right away.
With an Auto of Douane it continues without that check, as only Douane knows the
quota behind it. When Douane has nobody left for an Auto, the request is tried
again three times, over about 8 minutes, then waits for you. Stop, a new
message or Do not resume in the banner cancels the automatic resume.
Subagents also wait for the reset and send their result to the conversation
that started them. Stopping a subagent or pausing its team cancels its resume.

An agent whose model is at capacity tries again by itself. Antigravity also
retries temporary account and server failures, lost connections and stream
timeouts. The waits are 30 seconds, 2 minutes and 5 minutes. Stop retrying ends the wait.
If the agent already wrote part of the answer or used a tool, Boite asks it
to continue in the same conversation. Antigravity quota errors use the
usage limit controls above.

## The prompt cache timer

A clock beside the context meter counts down how long the provider keeps the
conversation cached, while the conversation is idle. A message sent while the
cache is warm can cost less input, depending on the provider and model.
Once the cache lapses the clock reads cache cold: the next message pays its
full input again. Point at the meter, or tap it on a phone, to read this in
its title and details, where Cache lifetime gives how long the provider keeps
it. Read last turn is what the last turn took from the cache. When it is 0
after the first message of a conversation, a line says that the turn paid its
full input: if this repeats, the provider or the gateway does not reuse the
cache.

| Agent | Timer |
| --- | --- |
| Claude Code | Five minutes or one hour, as the agent reports |
| Codex on OpenAI | 30 minutes for GPT-5.6 and later. Older GPT models start at 30 minutes, then read maybe until 24 hours after the last cache use |
| pi | As Claude on Anthropic, as Codex on OpenAI |
| OpenCode | Five minutes on Anthropic models, as Codex on OpenAI |
| Grok, Antigravity, Muse Code | No timer |

The timer is an estimate from what the agent reports or the provider
documents. It does not check the cache, and changing the model or account
resets it.

Keep the prompt cache warm is in Settings, System, and is off by default.
Only the owner sees it.
While a conversation waits on its agents or workflows, Boite sends a one-word
turn shortly before the cache lapses, for at most 12 hours by default (1 to
24). Each ping counts as usage, and a ping that misses the cache ends the
pings. One wait sends at most 12 pings on a five-minute Claude cache, 20 on a
one-hour Claude cache and 10 on a 30-minute OpenAI cache.

## Going further

- [Accounts](accounts.md): sign in and add accounts.
- [Context](context.md): the context meter and compaction.
- [Models](models.md): changes that affect the cache.
- [Phone](phone.md): notifications on a paired phone.
- See the technical reference on [usage](internals/usage.md),
  [prompt cache](internals/prompt-cache.md).
