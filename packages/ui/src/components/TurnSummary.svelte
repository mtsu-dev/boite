<script module lang="ts">
  import type { MemoryPass } from '../lib/agent-turns';
  /** The steps the turn's fold leaves out: what they did in words once it ended, whether they show above the answer, and the click that flips it. */
  export type SummarySteps = { words: string; open: boolean; toggle: () => void };
  /** The memory pass that followed the turn, and what a click on its mark opens. */
  export type SummaryMemory = { pass: MemoryPass; open?: () => void };
</script>

<script lang="ts">
  import { page } from '../lib/page-hidden.svelte';
  import { ChevronRight, Square, CircleAlert } from '@lucide/svelte';
  import { compactionMark, compactionText, type CompactionPart } from '../lib/tool-groups';
  import type { BackgroundTask, ThreadProgress, Turn } from '@boite/contracts';
  import { clockTime, elapsed, exactTime, formatTokens, relativeTime } from '../lib/format';
  import { totalTokens } from '../lib/usage';
  import { fill, strings } from '../lib/strings';
  import { backgroundLabel } from '../lib/background';
  import { secondClock } from '../lib/clock.svelte';
  import type { Snippet } from 'svelte';
  import InfoTip from './InfoTip.svelte';
  import Spinner from './Spinner.svelte';
  import type { Store } from '../lib/store.svelte';
  let { turn, store, workedBefore = 0, waited = 0, clockOffset = 0, progress, waiting = false, activeTool = false, activeContent = false, background = [], stop, pointed = false, tucked = false, resting = false, steps, memory, compactions = [], actions, heard = null, carded = false, works = false, changes }: {
    turn: Turn;
    store?: Store;
    /** The failure has its own card above (`failureCarded`): the card is its one mark, so the line drops its own. */
    carded?: boolean;
    /**
     * The turn is at work and shows all it does above: the line stands from its first word on, and the step that keeps
     * its place there says that it goes on. A spinner between two steps would push the words aside and back.
     */
    works?: boolean;
    /**
     * What the user's request this turn belongs to worked before it, in ms,
     * when Boite opened it to carry that request on (`requestWork`). The
     * elapsed time adds the turn's own.
     */
    workedBefore?: number;
    /**
     * How long, in ms, the running turn already stood on the user's answer, as
     * its thread's row says (`ThreadSummary.waited`); a closed turn carries its
     * own (`Turn.waited`). Not the agent's work: its time leaves it out and the
     * line says it apart.
     */
    waited?: number;
    /** How far the core's clock runs ahead of this device's: every time here is the core's. */
    clockOffset?: number;
    progress?: ThreadProgress | null;
    waiting?: boolean;
    /** The message already shows the running tool's activity row. */
    activeTool?: boolean;
    /** Streaming text or reasoning already shows that the agent is working. */
    activeContent?: boolean;
    /** What the agent still runs in the background; only the thread's last turn is handed it. */
    background?: BackgroundTask[];
    /** Ends the agent process and its background work. */
    stop?: () => void;
    /** The pointer is on another message of this turn: the settled summary shows as if its own message were pointed at. */
    pointed?: boolean;
    /**
     * A phone's message that is neither the last answer nor tapped (`MessageReveal`): its buttons wait for a tap,
     * so a settled line with nothing else to say at rest is not drawn, and leaves no band under the answer.
     */
    tucked?: boolean;
    /**
     * The turn a finished thread ends on (`lib/resting-turn.ts`): its line is the thread's one footer, so how long
     * it worked reads at rest under a pointer too, and when it ended, what it spent and the buttons come with the pointer.
     */
    resting?: boolean;
    /** The turn's steps, out of sight: how long it worked is the button that opens them above the answer. */
    steps?: SummarySteps;
    /** The memory pass that followed this turn: at rest while it runs or when it failed, else with the line's other facts. */
    memory?: SummaryMemory;
    /** The automatic compactions that went through after this turn, said on its line (`foldCompactions`). */
    compactions?: CompactionPart[];
    /**
     * The turn's change count and its diff, on this line when it stands for the steps that made the changes
     * (`TurnFiles`, inline): one line says that it worked and what it changed, never a card and a line.
     */
    changes?: Snippet<[Snippet?, Snippet?]>;
    /** The turn's own buttons (copy, retry, fork), at the end of the line. */
    actions?: Snippet;
    /**
     * The machine is out of reach, and when it was last heard from on the core's clock: a running turn is its last
     * known state, so the line says how old that is, with no spinner and no running clock (`lib/machine-away.ts`).
     */
    heard?: number | null;
  } = $props();
  const hidden = $derived(page.hidden);
  const running = $derived(turn.status === 'running');
  const stale = $derived(running && heard !== null);
  /** The person clicked Stop: the line says so from then on, for as long as the agent takes to end. */
  const stopping = $derived(running && !stale && store?.stopping === turn.id);
  /** A running turn held on the user (a permission or a question): the card that asks says so, so the line says no time and no "Working". */
  const held = $derived(running && waiting && !stale && !stopping);
  /** The second clock ticks while the turn runs and the page is on screen; a settled turn keeps the time it stopped at. */
  const now = $derived((running ? secondClock.now : Date.now()) + clockOffset);
  const compactOperation = $derived(turn.execution?.operation === 'compact');
  const observed = $derived(running && !waiting && !stale && progress?.turnId === turn.id ? progress : null);
  const compacting = $derived(running && !waiting && !stale && !stopping && (compactOperation || observed?.phase === 'compacting'));
  const starting = $derived(observed?.phase === 'starting');
  const lastUpdate = $derived(!stale ? '' : now - heard! < 60_000 ? strings.chat.lastUpdateNow : fill(strings.chat.lastUpdate, { time: relativeTime(heard!, now) }));
  const label = $derived.by(() => {
    if (stale) return lastUpdate;
    if (stopping) return strings.terminal.run.stopping;
    if (compacting) return strings.chat.compacting;
    if (starting) return strings.chat.progress.starting;
    if (turn.status === 'done') return compactOperation ? strings.chat.compactionUnknown : strings.notify.done;
    if (turn.status === 'error') return compactOperation ? strings.chat.compactionFailed : strings.notify.failed;
    if (turn.status === 'stopped') return compactOperation ? strings.chat.compactionStopped : strings.chat.stopped;
    return waiting ? strings.notify.needsYou : strings.chat.working;
  });
  const wait = $derived(Math.max(turn.waited ?? 0, waited));
  const own = $derived(turn.startedAt === null ? null : Math.max(0, (turn.finishedAt ?? now) - turn.startedAt - wait));
  // A compaction reports its own duration; work counts what the user's request worked before this turn.
  const spent = $derived(own === null ? null : own + (compactOperation ? 0 : Math.max(0, workedBefore)));
  /** This turn's own share, shown on hover when the request spans several turns. */
  const ownLabel = $derived(own !== null && spent! - own >= 1000 ? fill(strings.chat.turnOwnTime, { time: elapsed(own) }) : undefined);
  /** A compaction inside a turn counts from when its phase began, which an older core does not send. */
  const compactionSpent = $derived(compactOperation ? spent : observed?.since == null ? null : Math.max(0, now - observed.since));
  /** The line names which duration it reads: a request carried over several turns says "in total", this reply's share beside it. */
  const elapsedLabel = $derived(compactOperation ? turn.status === 'done' ? strings.chat.compactedFor : strings.chat.compactionElapsed
    : running ? ownLabel ? strings.chat.workingForTotal : strings.chat.workingFor
    : turn.status === 'stopped' ? strings.chat.stoppedAfter : ownLabel ? strings.chat.workedForTotal : strings.chat.workedFor);
  const usage = $derived(turn.usage);
  const total = $derived(usage === null ? 0 : totalTokens(usage));
  const breakdown = $derived(usage === null ? '' : [
    fill(strings.chat.inputTokens, { count: formatTokens(usage.inputTokens) }),
    fill(strings.chat.outputTokens, { count: formatTokens(usage.outputTokens) }),
    fill(strings.chat.cacheTokens, { read: formatTokens(usage.cacheReadTokens), write: formatTokens(usage.cacheWriteTokens) }),
  ].join('\n'));
  const still = $derived(backgroundLabel(background.map((task) => task.kind)));
  /** A turn over with nothing left running: its time and tokens wait for the pointer. A stop stays on screen, as a failure does:
      the answer above it is cut short and must not read as complete. */
  const settled = $derived(turn.status === 'done' && !still && !compacting);
  const quiet = $derived(observed ? Math.max(0, now - observed.at) : 0);
  const activityLabel = $derived(observed ? strings.chat.progress[observed.phase] : null);
  const providerAge = $derived(observed?.providerAt == null ? null : Math.max(0, now - observed.providerAt));
  const fold = $derived(strings.chat.fold);
  /** What the running turn is doing, in the line's "i": the phase, how long nothing new came, the provider's last word. */
  const liveFacts = $derived.by(() => {
    if (!observed) return [];
    const facts: { id: string; text: string }[] = [];
    if (!activeTool && !activeContent || observed.phase === 'retrying' || quiet >= 60_000) facts.push({ id: 'turn-progress', text: observed.detail ? `${activityLabel}: ${observed.detail}` : activityLabel ?? '' });
    if (turn.startedAt !== null) facts.push({ id: 'turn-total', text: fill(strings.thread.workTurn, { time: elapsed(Math.max(0, now - turn.startedAt)) }) });
    if (observed.since != null) facts.push({ id: 'turn-step', text: fill(observed.phase === 'waiting' ? strings.thread.workWait : strings.thread.workStep, { time: elapsed(Math.max(0, now - observed.since)) }) });
    if (quiet < 60_000) facts.push({ id: 'turn-change', text: fill(strings.thread.workChange, { time: elapsed(quiet) }) });
    if (observed.phase === 'waiting' || observed.phase === 'tool') facts.push({ id: 'turn-next', text: observed.phase === 'waiting' ? strings.thread.nextProvider : strings.thread.nextTool });
    if (quiet >= 60_000) facts.push({ id: 'turn-last-activity', text: fill(strings.chat.noActivity, { time: elapsed(quiet) }) });
    if (quiet >= 60_000 && providerAge !== null && observed.providerAt! > observed.at) facts.push({ id: 'turn-provider-signal', text: fill(strings.chat.providerSignal, { time: elapsed(providerAge) }) });
    return facts;
  });
  /** What the click on the time opens, and what waits there: "Show the steps · Ran 5 commands". */
  const stepsTitle = $derived(steps ? [ownLabel ?? '', steps.open ? fold.hideSteps : fold.showSteps, steps.words].filter(Boolean).join(' · ') : ownLabel);
  /** The mark's tooltip: what the pass did, then its summary. */
  const memoryTitle = $derived(memory ? [fold.memory[memory.pass.status], ...(memory.pass.summary && memory.pass.status !== 'running' ? [memory.pass.summary] : [])].join(' · ') : '');
  /** A memory pass that runs or failed is news; one that went through is a fact like the others. */
  const memoryNews = $derived(!!memory && (memory.pass.status === 'running' || memory.pass.status === 'error'));
  /** A line that opens the turn's steps reads at rest: it is the sign that the agent worked, not a measurement. */
  const marked = $derived(!!steps || memoryNews);
  /** "Stopped after 3m" already says it stopped: the time it did follows alone, not "stopped 05:30" again. */
  const saidStopped = $derived(turn.status === 'stopped' && !compactOperation && !stale && !starting && spent !== null && !held);
  const finishedLabel = $derived(turn.finishedAt === null ? '' : saidStopped ? clockTime(turn.finishedAt) : fill(turn.status === 'error' ? strings.chat.failedAt : turn.status === 'stopped' ? strings.chat.stoppedAt : strings.chat.finishedAt, { time: clockTime(turn.finishedAt) }));
  const tokensLabel = $derived(`${formatTokens(total)} ${total === 1 ? strings.units.tokenOne : strings.units.tokens}`);
  /** Where there is no pointer, a settled line says how long it worked at rest; when it ended and what it spent wait behind one "i". */
  const waitedLabel = $derived(wait >= 1000 && !held && !stale && !compactOperation ? fill(strings.chat.waitedForYou, { time: elapsed(wait) }) : '');
  const details = $derived([ownLabel ?? '', waitedLabel, finishedLabel, memory && !memoryNews ? fold.memory[memory.pass.status] : '', ...compactions.map(compactionText), total > 0 ? tokensLabel : ''].filter(Boolean).join(' · '));
</script>

{#snippet daily()}
  {#if store && total > 0}
    {#await import('./DayUsage.svelte') then part}
      <part.default stores={[store]} showMachine />
    {:catch}<span>{strings.usage.noUsage}</span>{/await}
  {/if}
{/snippet}

{#snippet metric(id: string, text: string | null, title?: string)}
  <span class="metric"><span class="dot ui-label" aria-hidden="true">·</span><span class="ui-label" data-testid={id} {title}>{text}</span></span>
{/snippet}
<!-- The one sign that it worked: how long, and the way to what it did. With no time to say, the button names itself: what waits on the user may be about a step out of sight. -->
{#snippet opener(steps: SummarySteps, said: string)}
  <button type="button" class="mark steps" aria-expanded={steps.open} title={stepsTitle} onclick={steps.toggle} data-testid="turn-steps">
    <span class="ui-label" data-testid={said ? 'turn-elapsed' : undefined}>{said || (steps.open ? fold.hideSteps : fold.showSteps)}</span><span class="fold-caret" class:open={steps.open} aria-hidden="true"><ChevronRight size={11} /></span>
  </button>
{/snippet}
{#snippet memoryMark()}
  {#if memory}
    <span class="metric" class:memory-line={memoryNews}>
      <span class="dot ui-label" aria-hidden="true">·</span>
      <button type="button" class="mark memory" data-status={memory.pass.status} title={memoryTitle} aria-label={memoryTitle} disabled={!memory.open} onclick={memory.open} data-testid="memory-pass">
        <span class="ui-label">{fold.memory[memory.pass.status]}</span>
      </button>
    </span>
  {/if}
{/snippet}
{#if turn.status !== 'queued' && !(held && !still && !steps) && !(running && activeTool && !steps && !works && !waiting && !stale && background.length === 0 && !observed && !compacting && !stopping) && !(tucked && settled && !marked)}
  <div class="summary" class:compacting class:stale class:settled class:pointed class:marked class:resting class:paused={hidden || waiting} data-testid="turn-summary" data-status={turn.status} data-tucked={tucked ? '' : undefined} data-reveal={`turn:${turn.id}`} role="group" aria-label={label} title={label}>
    {#if compacting}
      <span class="compaction-icon"><Spinner size={16} paused={hidden || waiting} /></span>
      <div class="compaction-copy">
        <span class="compaction-title ui-label">{strings.chat.compacting}</span>
        {#if compactionSpent !== null}
          <span class="compaction-elapsed ui-label" data-testid="compaction-elapsed">{fill(strings.chat.compactionElapsed, { time: elapsed(compactionSpent) })}</span>
        {/if}
      </div>
      {#if steps}{@render opener(steps, '')}{/if}
    {:else}
    <!-- A finished turn needs no tick: its time and the answer above already say it ended; only a failure or a stop is marked. -->
    {#if turn.status === 'error'}{#if !carded}<CircleAlert size={14} />{/if}{:else if turn.status === 'stopped'}<Square size={12} />{:else if turn.status !== 'done' && !activeContent && !activeTool && !works && !stale && !held}<Spinner size={12} paused={hidden || waiting} />{/if}
    {@const said = stale ? lastUpdate : starting || stopping ? label + (own === null ? '' : ` · ${elapsed(own)}`) : spent === null || held ? '' : fill(elapsedLabel, { time: elapsed(spent) })}
    {#if said && (stale || !steps)}<span class="ui-label" data-testid={stale ? 'turn-last-update' : 'turn-elapsed'} title={stale ? exactTime(heard!) : ownLabel}>{said}</span>{/if}
    {#if steps}{@render opener(steps, stale ? '' : said)}{/if}
    {#if running && waitedLabel}{@render metric('turn-waited', waitedLabel)}{/if}
    {#if compactOperation && (turn.status === 'error' || turn.status === 'stopped')}
      {@render metric('compaction-result', label)}
    {/if}
    {#if liveFacts.length}
      <!-- The line keeps one fact, the time; what the agent is doing waits behind the "i". The facts stay in the line, read by screen readers. -->
      <span class="live-tip">
        {#each liveFacts as fact (fact.id)}<span class="visually-hidden" data-testid={fact.id}>{fact.text}</span>{/each}
        <InfoTip text={liveFacts.map((fact) => fact.text).join(' · ')} topic={strings.chat.turnDetails} testid="turn-activity" />
      </span>
    {/if}
    {#snippet afterChanges()}
      {#if memoryNews && !running}{@render memoryMark()}{/if}
      {#if still}
        <span class="metric">
          <span class="background" data-testid="turn-background" title={background.map((task) => task.description).join('\n')}>
            <span class="pulse" aria-hidden="true"></span><span class="ui-label">{still}</span>
          </span>
          {#if stop && !running}
            <button type="button" class="stop-background" data-testid="turn-background-stop" title={strings.chat.backgroundStop} aria-label={strings.chat.backgroundStop} onclick={stop}>
              <Square size={10} />
            </button>
          {/if}
        </span>
      {/if}
      {#if actions && !running}<span class="tail">{@render actions()}</span>{/if}
      <!-- What only a pointer or a focus asks for, last: nothing at rest stands after room it would leave empty. -->
      <span class="metas" data-testid="turn-metas">
        <!-- This reply's own share, beside the total it is part of; where there is no pointer, the "i" says it too. -->
        {#if ownLabel && own !== null && !stale && !starting && !stopping && !held}{@render metric('turn-own-time', fill(strings.chat.turnOwnShare, { time: elapsed(own) }), ownLabel)}{/if}
        {#if !running && waitedLabel}{@render metric('turn-waited', waitedLabel)}{/if}
        {#if turn.finishedAt !== null}{@render metric('turn-finished-at', finishedLabel, exactTime(turn.finishedAt))}{/if}
        {#if !running}
          {#if !memoryNews}{@render memoryMark()}{/if}
          {#each compactions as part, at (at)}{@render metric('turn-compaction', compactionMark(part), compactionText(part))}{/each}
        {/if}
        {#if total > 0}
          <span class="metric"><span class="dot ui-label" aria-hidden="true">·</span>
            <InfoTip text={breakdown} topic={tokensLabel} testid="turn-tokens" lines textOnly extra={daily}><span class="ui-label">{tokensLabel}</span></InfoTip>
          </span>
        {/if}
      </span>
    {/snippet}
    {#snippet endOfLine()}
      {#if settled && details}<span class="details"><InfoTip text={details} topic={strings.chat.turnDetails} testid="turn-details" extra={daily} /></span>{/if}
    {/snippet}
    {#if changes && (steps || works)}{@render changes(afterChanges, endOfLine)}{:else}{@render afterChanges()}{@render endOfLine()}{/if}
    {/if}
    <!-- The line's clocks run each second: only its phase is announced. -->
    <span class="visually-hidden" role="status" data-find-skip>{stale ? strings.connection.offline : label}</span>
  </div>
{/if}

<style>
  .summary { display: flex; flex-wrap: wrap; align-self: stretch; align-items: center; gap: 4px 6px; margin: var(--chat-block-gap) 0 0 4px; font-size: var(--text-sm); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .metric { display: inline-flex; flex: none; align-items: center; gap: 6px; min-width: 0; }
  .tail { display: inline-flex; }
  /* The machine is away: how old the turn's last known state is, where its clock ran, so a link that drops for a second
     moves nothing under the eye. Past `--dur-away` it goes first in its message (a flex column), and what the turn said
     follows as history (AssistantMessage's `stale`). */
  .summary.stale { color: var(--color-foreground); animation: away-first 0s var(--dur-away) forwards; }
  @keyframes away-first { to { order: -1; margin-top: 0; margin-bottom: var(--chat-block-gap); } }
  /* Read on demand: the message under the pointer or the keyboard shows it, a finger always does. */
  .summary.settled { opacity: 0; transition: opacity var(--dur-2); }
  :global(.message:hover) .summary.settled, .summary.settled.pointed, .summary.settled:has(:focus-visible), .summary.settled:not(:has(.tail)) { opacity: 1; }
  /* Pointed from another message of the turn, its buttons show with it. */
  .summary.settled.pointed :global(.act) { opacity: 1; }
  @media (hover: none) { .summary.settled { opacity: 1; } }
  /* A line that opens the turn's steps, and the thread's last one, keep how long it worked at rest. */
  .summary.settled.marked, .summary.settled.resting { opacity: 1; }
  .summary.settled:is(.marked, .resting):has(:focus-visible) :global(.act) { opacity: 1; }
  /* When it ended, what it spent and the like take the room left at the line's end, never a line of their own. They
     fade in place under a pointer or a focus anywhere in the answer, and nothing on the line moves. */
  .metas { display: inline-flex; flex: 1 1 0; align-items: center; gap: 6px; min-width: 0; overflow: clip; overflow-clip-margin: 4px; white-space: nowrap; }
  .metas:empty { display: none; }
  .metas > .metric:first-child > .dot { display: none; }
  @media (hover: hover) {
    .summary:is(.marked, .resting, [data-status='stopped'], [data-status='error']) .metas { opacity: 0; transition: opacity var(--dur-2); }
    :global(.message:hover) .summary .metas, .summary:is(.pointed, :has(:focus-visible)) .metas { opacity: 1; }
    .summary :global(:is(.turn-files.inline :is(.expand, .tools), .expand.inline, .tools.inline)) { order: 1; }
    .summary :global(.turn-files.inline :is(.tree, .diffs)) { order: 2; }
  }
  /* A line with nothing shown at rest takes no band of its own on a pointer
     device: it waits inside the gap to the next message, one row tall, so the
     buttons come up right under the answer they belong to and cover nothing. */
  @media (hover: hover) {
    .summary.settled:not(.marked, .resting):has(.tail) { flex-wrap: nowrap; height: var(--chat-message-gap); margin-top: 0; margin-bottom: calc(-1 * var(--chat-message-gap)); }
  }
  /* A finger reads how long at rest, the buttons on the same row, and the rest behind the "i", the line's last mark. */
  .details { display: none; }
  @media (hover: none) {
    .summary.settled .metas { display: none; }
    /* No "i" on a turn that failed or was stopped: what it says at rest goes under the buttons rather than be cut. */
    .summary:is([data-status='stopped'], [data-status='error']) .metas { flex: 0 1 auto; }
    .details { display: inline-flex; }
    /* The only way to the steps: a finger's full target, over the gaps above and under the line. */
    .mark.steps::after { inset-block: calc((18px - var(--touch-target)) / 2); }
    /* The row starts where the answer's text does. */
    .summary.settled:not(.compacting) { margin-left: 0; }
  }
  /* On a phone a memory pass that runs or failed, which comes and goes after the turn, stands on a line of its own under
     the buttons, whose places it leaves alone. Under the thread's last answer it stands in the room below, so nothing moves. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .memory-line { order: 1; flex-basis: 100%; height: 18px; margin-top: -6px; }
    .memory-line > .dot { display: none; }
    .summary.settled.resting:has(.memory-line) { margin-bottom: -16px; }
  }
  /* The turn's changes on the line: the count right after the time, its diff button at the line's end, the list
     and the diff under the line. */
  .summary :global(:is(.turn-files.inline .fold, .fold.inline)) { margin-left: 0; }
  .summary :global(.turn-files.inline :is(.tree, .diffs)) { flex-basis: 100%; }
  /* The time that opens the steps and the memory mark: text buttons on the line, no box, the foreground on hover. */
  .mark { position: relative; display: inline-flex; align-items: center; gap: 2px; height: 18px; padding: 0 2px; margin: -2px 0; border: 0; border-radius: var(--radius-sm); background: none; color: inherit; font-size: inherit; font-variant-numeric: inherit; cursor: pointer; transition: color var(--dur-2) var(--ease-out-quint); }
  /* The line stays 18 px; the target reaches 28 px, a pointer's least, over the gap around it. */
  .mark::after, .stop-background::after { content: ''; position: absolute; inset: -5px; }
  .mark::after { inset-inline: 0; }
  /* Its words start where the answer's do. */
  .mark.steps { margin-left: -2px; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .mark.memory::after { bottom: 0; } }
  .mark:hover:not(:disabled), .mark:focus-visible { color: var(--color-foreground); background: none; }
  .mark:disabled { cursor: default; }
  .mark.memory[data-status='running'] { animation: pulse 1.6s var(--loop-ease-in-out-48) infinite var(--loops); }
  .mark.memory[data-status='error'] { color: var(--color-danger); }
  @media (prefers-reduced-motion: reduce) { .mark.memory[data-status='running'] { animation: none; } }
  :global(html[data-motion='reduced']) .mark.memory[data-status='running'] { animation: none; }
  .summary[data-status='error'] > :global(svg) { color: var(--color-danger); }
  .summary.compacting { align-self: flex-start; align-items: flex-start; flex-wrap: nowrap; gap: 10px; max-width: 520px; box-sizing: border-box; padding: 12px 14px; border-radius: var(--radius-lg); background: var(--color-surface-2); }
  .compaction-copy { min-width: 0; }
  .compaction-title { display: block; color: var(--color-foreground); font-size: var(--text-sm); font-weight: 400; }
  .compaction-elapsed { display: block; margin-top: 8px; color: var(--color-muted-foreground); }
  .compaction-icon { display: inline-flex; flex: none; margin-top: 2px; }
  .dot { opacity: .6; }
  .live-tip { display: inline-flex; align-items: center; }
  .background { display: inline-flex; align-items: center; gap: 6px; color: var(--color-muted-foreground); }
  .pulse { width: 6px; height: 6px; border-radius: 50%; background: currentColor; animation: pulse 1.6s var(--loop-ease-out-quint-48) infinite var(--loops); }
  .paused .pulse { animation-play-state: paused; }
  .stop-background { position: relative; display: inline-grid; place-items: center; width: 18px; height: 18px; padding: 0; border: 1px solid var(--color-border); border-radius: var(--radius-sm); background: transparent; color: var(--color-muted-foreground); cursor: pointer; }
  .stop-background:hover { color: var(--color-danger); border-color: currentColor; }
  @media (prefers-reduced-motion: reduce) { .pulse { animation: none; } }
  :global(html[data-motion='reduced']) .summary .pulse { animation: none; }
</style>
