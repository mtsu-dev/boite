<script lang="ts">
  import { ChevronDown, ChevronRight, ShieldAlert, TriangleAlert } from '@lucide/svelte';
  import { HOST_ACCESS_MINUTES, type HostAccessCard, type HostAccessMinutes, type HostCommand } from '@boite/contracts';
  import { bytes, count, dayClock, elapsed, millis } from '../lib/format';
  import { keepFocus, stepChoice } from '../lib/focus';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { showDecision } from '../lib/decision-tail.svelte';
  import { moreBelow } from '../lib/scroll-cue';
  import DecisionActions from './DecisionActions.svelte';

  /**
   * A mochi's request for administrator access to this machine (`boite host
   * request`), then its grant while it is open, then its receipt. The owner
   * allows it for 15, 30 or 60 minutes or refuses it; BoiteOS runs each
   * command and every one is on this card before it runs. The timeline keeps a
   * line that brings the waiting or open card up over the composer, where it
   * is answered and closed (`ThreadDecision`), and the receipt once it closed.
   */
  let { store, threadId, card, docked = false }: {
    /** The store of the machine that owns the thread: the answer goes to its core. */
    store: Store;
    threadId: string;
    /** The message part, or the card `host.list` and `host.updated` keep. */
    card: Omit<HostAccessCard, 'threadId'>;
    docked?: boolean;
  } = $props();

  const s = $derived(strings.hostAccess);
  /** A waiting or open card follows the live state; a part that already closed says so itself. */
  const shown = $derived(card.status === 'pending' || card.status === 'open' ? store.hostCards.find(row => row.requestId === card.requestId) ?? card : card);
  let now = $state(Date.now());
  /** Unset: the agent's suggestion, already 15 when it gave none. */
  let picked = $state<HostAccessMinutes | null>(null);
  const minutes = $derived(picked ?? shown.suggestedMinutes);
  let busy = $state(false);
  /** The commands whose output tail is unfolded, by number. */
  let unfolded = $state<Record<number, boolean>>({});

  const expired = $derived(shown.status === 'pending' && shown.expiresAt <= now);
  const pending = $derived(shown.status === 'pending' && !expired);
  const grant = $derived(shown.grant);
  const open = $derived(shown.status === 'open' && grant !== null);
  const leftMs = $derived(grant ? Math.max(0, grant.untilUnix * 1000 - now) : 0);
  const left = $derived(elapsed(leftMs));
  const facts = $derived(shown.facts);
  /** The alerts BoiteOS held but left out of the list. */
  const alertsMore = $derived(Math.max(0, facts.alertsMore ?? 0));

  // The clock ticks every second while the grant is open; a waiting card turns to expired at its deadline.
  $effect(() => {
    if (shown.status === 'open') {
      // From the moment it opens, not from when the waiting card was drawn.
      now = Date.now();
      const timer = setInterval(() => (now = Date.now()), 1000);
      return () => clearInterval(timer);
    }
    if (shown.status !== 'pending') return;
    const wait = shown.expiresAt - Date.now();
    // Past its deadline the store drops the card before this timer fires: the part left must still turn expired.
    if (wait <= 0) { now = Date.now(); return; }
    const timer = setTimeout(() => (now = Date.now()), Math.min(wait + 50, 2 ** 31 - 1));
    return () => clearTimeout(timer);
  });

  async function answer(decision: 'grant' | 'deny'): Promise<void> {
    if (!pending || busy) return;
    busy = true;
    try { await store.answerHost(threadId, shown.requestId, decision, decision === 'grant' ? minutes : undefined); } finally { busy = false; }
  }

  async function close(): Promise<void> {
    if (!open || busy) return;
    busy = true;
    try { await store.closeHost(threadId, shown.requestId); } finally { busy = false; }
  }

  const argvText = (command: HostCommand): string => command.argv.join(' ');
  /** Its exit, or why none will come, or running. */
  const exitText = (command: HostCommand): string =>
    command.code !== undefined ? fill(s.exitCode, { code: String(command.code) })
      : command.noExit === 'not_started' ? s.notStarted
      : command.noExit === 'unknown' ? s.noExit
      : s.running;
  const plural = (n: number): string => n === 1 ? s.commands.one : fill(s.commands.other, { n: count(n) });

  const outcome = $derived(
    shown.status === 'closed' ? s.reasons[grant?.closed?.reason ?? 'expired']
      : shown.status === 'denied' ? s.denied
      : shown.status === 'withdrawn' ? s.withdrawn
      : s.expired
  );
  /** BoiteOS's counts when it reported them, else the commands this card followed. */
  const counts = $derived.by(() => {
    if (shown.status !== 'closed' || !grant) return null;
    const report = grant.closed?.report ?? null;
    const commands = report?.commands ?? grant.commands.filter(command => command.noExit !== 'not_started').length;
    const failed = report?.failed ?? grant.commands.filter(command => command.code !== undefined && command.code !== 0).length;
    return failed > 0 ? `${plural(commands)}, ${fill(s.failed, { n: count(failed) })}` : plural(commands);
  });
  const changed = $derived(grant?.closed?.report?.changed ?? []);
</script>

{#snippet commandList()}
  {#if grant && grant.commands.length > 0}
    <ol class="commands" data-testid="host-access-commands">
      {#each grant.commands as command (command.n)}
        {@const failed = command.code !== undefined && command.code !== 0}
        <li data-testid="host-access-command" data-n={command.n} data-code={command.code} data-no-exit={command.noExit}>
          <button type="button" class="ghost command" aria-expanded={!!unfolded[command.n]}
            onmousedown={keepFocus} onclick={() => (unfolded[command.n] = !unfolded[command.n])}>
            <code class="argv" title={argvText(command)}>{argvText(command)}</code>
            {#if command.argvCut}<span class="cut ui-label" data-testid="host-access-argv-cut" title={s.argvCutTitle}>{s.argvCut}</span>{/if}
            <span class="exit ui-label" class:failed class:ok={command.code === 0} data-testid="host-access-exit">{exitText(command)}</span>
            {#if command.ms !== undefined}<span class="ms ui-label">{millis(command.ms)}</span>{/if}
            <ChevronDown size={14} aria-hidden="true" />
          </button>
          {#if unfolded[command.n]}
            <pre class="tail" data-testid="host-access-tail">{command.tail ? command.tail : s.noOutput}</pre>
          {/if}
        </li>
      {/each}
    </ol>
  {:else}
    <p class="muted note">{s.noCommand}</p>
  {/if}
{/snippet}

{#if (pending || open) && !docked}
  <button type="button" class="ghost pending-row" data-testid="host-access-docked" data-state={shown.status} title={s.heading} onclick={() => showDecision(shown.requestId)}>
    <ShieldAlert size={15} strokeWidth={1.75} />
    <span class="line ui-label">{open ? fill(s.openRow, { left }) : s.asks}</span>
    <span class="open-glyph" aria-hidden="true"><ChevronRight size={13} /></span>
  </button>
{:else if pending}
  <div class="host" class:docked data-testid="host-access-card" data-state="pending" role="group" aria-label={s.heading} {@attach docked && moreBelow}>
    <p class="reason" data-testid="host-access-reason">{shown.reason}</p>
    {#if shown.withdrawError}
      <!-- BoiteOS did not confirm taking the request back: it still waits for an answer. Near the top, so a phone shows it without scrolling. -->
      <p class="close-error ui-label" role="alert" data-testid="host-access-withdraw-error" title={shown.withdrawError}><TriangleAlert size={14} strokeWidth={1.75} aria-hidden="true" />{s.withdrawUnconfirmed}</p>
    {/if}
    <dl class="facts" data-testid="host-access-facts">
      <div><dt>{s.project}</dt><dd class="mono">{facts.project}</dd></div>
      {#if facts.diskUsedPercent !== null}
        <div><dt>{s.disk}</dt><dd>{fill(s.diskUsed, { used: count(facts.diskUsedPercent), free: bytes(facts.diskFreeBytes) })}</dd></div>
      {/if}
      <div><dt>{s.alerts}</dt><dd>{#if facts.alerts.length === 0 && !alertsMore}{s.noAlerts}{:else}{#each facts.alerts as alert, index (index)}<span class="alert">{alert}</span>{/each}{#if alertsMore}<span class="alerts-more" data-testid="host-access-alerts-more">{fill(s.alertsMore, { n: count(alertsMore) })}</span>{/if}{/if}</dd></div>
    </dl>
    <div class="segmented minutes" role="radiogroup" aria-label={s.durationLabel} data-testid="host-access-minutes">
      {#each HOST_ACCESS_MINUTES as step (step)}
        <button type="button" role="radio" class:on={minutes === step} aria-checked={minutes === step} tabindex={minutes === step ? 0 : -1} data-testid="host-access-minutes-{step}" disabled={busy}
          onmousedown={keepFocus} onkeydown={stepChoice} onclick={() => (picked = step)}><span class="ui-label">{fill(s.minutes, { n: String(step) })}</span></button>
      {/each}
    </div>
    <p class="muted note">{s.pendingNote}</p>
    <!-- Refuse first, Allow last as every decision pair; neither takes the focus when the card comes up. -->
    <DecisionActions>
      <button type="button" class="secondary" data-testid="host-access-refuse" disabled={busy} onmousedown={keepFocus} onclick={() => answer('deny')}><span class="ui-label">{s.refuse}</span></button>
      <button type="button" class="primary" data-testid="host-access-allow" disabled={busy} onmousedown={keepFocus} onclick={() => answer('grant')}><span class="ui-label">{s.allow}</span></button>
    </DecisionActions>
  </div>
{:else if open && grant}
  <div class="host" class:docked data-testid="host-access-card" data-state="open" role="group" aria-label={s.heading} {@attach docked && moreBelow}>
    <p class="clock">
      <span class="left ui-label" data-testid="host-access-left">{fill(s.left, { left })}</span>
      <span class="until ui-label">{fill(s.until, { time: dayClock(grant.untilUnix * 1000) })}</span>
    </p>
    {#if grant.closeError}
      <!-- BoiteOS did not confirm the close: still open, and Close now asks again. Under the clock, so a phone shows it without scrolling. -->
      <p class="close-error ui-label" role="alert" data-testid="host-access-close-error" title={grant.closeError}><TriangleAlert size={14} strokeWidth={1.75} aria-hidden="true" />{s.closeUnconfirmed}</p>
    {/if}
    {@render commandList()}
    <DecisionActions>
      <button type="button" class="secondary danger" data-testid="host-access-close" disabled={busy} onmousedown={keepFocus} onclick={close}><span class="ui-label">{s.closeNow}</span></button>
    </DecisionActions>
  </div>
{:else}
  <div class="host closed" data-testid="host-access-card" data-state={expired ? 'expired' : shown.status} data-reason={grant?.closed?.reason}>
    <p class="receipt">
      <span class="glyph"><ShieldAlert size={15} strokeWidth={1.75} /></span>
      <span class="outcome ui-label" data-testid="host-access-outcome">{outcome}</span>
      {#if counts}<span class="counts ui-label" data-testid="host-access-counts">{counts}</span>{/if}
    </p>
    {#if changed.length > 0}
      <div class="changed" data-testid="host-access-changed">
        <p class="changed-head ui-label"><TriangleAlert size={14} strokeWidth={1.75} aria-hidden="true" />{s.changed}</p>
        <ul>{#each changed as entry (entry)}<li>{entry}</li>{/each}</ul>
      </div>
    {/if}
  </div>
{/if}

<style>
  .host {
    padding: 4px 8px 6px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }

  /* Under the composer's cap the card scrolls whole (ThreadDecision) and its pair sticks to the foot, as DecisionCard's. */
  .host.docked > :global(.decision-actions) { position: sticky; bottom: 0; z-index: 1; padding-block: 4px 2px; background: var(--decision-fill, var(--color-composer-surface)); }

  .reason {
    margin: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .note {
    margin: 0;
    font-size: var(--text-sm);
  }

  .facts {
    display: grid;
    gap: 2px;
    margin: 0;
    font-size: var(--text-sm);
  }
  .facts > div { display: flex; gap: 10px; min-width: 0; }
  .facts dt { flex: none; width: 5.5em; color: var(--color-muted-foreground); }
  .facts dd { margin: 0; min-width: 0; display: flex; flex-direction: column; overflow-wrap: anywhere; }
  .mono, .argv, .tail, .changed ul { font-family: var(--font-mono); }
  .alert { color: var(--color-live); }
  .alerts-more { color: var(--color-muted-foreground); }

  /* A close or a withdrawal BoiteOS did not confirm: the grant is still open, or the request still waiting. Worded as SecretCard's error. */
  .close-error {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    color: var(--color-danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .close-error > :global(svg) { flex: none; margin-top: 2px; }

  /* Three steps share the card's width, so none runs past it on a phone. */
  .minutes { display: flex; align-self: stretch; min-width: 0; }
  .minutes button { flex: 1 1 0; min-width: 0; padding: 0 8px; white-space: nowrap; }

  .clock { display: flex; align-items: baseline; gap: 8px; margin: 0; }
  .left { font-weight: 600; font-variant-numeric: tabular-nums; }
  .until { color: var(--color-muted-foreground); font-size: var(--text-sm); }

  /* The commands in a code well, newest last. */
  .commands {
    margin: 0;
    padding: 2px;
    list-style: none;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-surface-2);
    min-width: 0;
  }
  .commands > li + li { border-top: 1px solid var(--color-border); }
  .command { display: flex; align-items: center; gap: 8px; width: 100%; min-width: 0; height: auto; min-height: var(--control-sm); padding: 2px 8px; justify-content: flex-start; font-weight: 400; color: var(--color-foreground); }
  .command > :global(svg) { flex: none; color: var(--color-muted-foreground); transition: transform var(--motion-duration) var(--motion-curve); }
  .command[aria-expanded='true'] > :global(svg) { transform: rotate(180deg); }
  .argv { flex: 1 1 auto; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; font-size: var(--text-xs); text-align: left; }
  /* The card shows the command shortened; the journal keeps it whole. */
  .cut { flex: none; font-size: var(--text-xs); color: var(--color-live); }
  .exit, .ms { flex: none; font-size: var(--text-xs); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .exit.ok { color: var(--color-success); }
  .exit.failed { color: var(--color-danger); }
  .tail {
    margin: 0 8px 6px;
    padding: 6px 8px;
    max-height: 12lh;
    overflow: auto;
    border-radius: var(--radius-sm);
    background: var(--color-surface-3);
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  /* Closed, it is a line of the timeline, like a tool row, with what changed under it. */
  .host.closed { gap: 4px; padding: var(--activity-padding); color: var(--color-muted-foreground); }
  .receipt { display: flex; align-items: center; flex-wrap: wrap; gap: 2px var(--activity-gap); min-height: calc(var(--control) - 8px); margin: 0; }
  .glyph { display: inline-flex; flex: none; width: var(--activity-glyph); justify-content: center; color: var(--color-subtle); }
  .outcome, .counts { min-width: 0; font-size: var(--text-sm); overflow-wrap: anywhere; }
  .counts { color: var(--color-subtle); }
  /* What changed in the watched files: the warm colour that means the owner should look. */
  .changed {
    margin-inline-start: calc(var(--activity-glyph) + var(--activity-gap));
    padding: 6px 10px;
    border-radius: var(--radius-md);
    background: var(--color-live-soft);
    color: var(--color-live);
    min-width: 0;
  }
  .changed-head { display: flex; align-items: center; gap: 6px; margin: 0 0 2px; font-size: var(--text-sm); font-weight: 600; }
  .changed ul { margin: 0; padding: 0; list-style: none; font-size: var(--text-xs); }
  .changed li { overflow-wrap: anywhere; }

  .pending-row { display: flex; align-items: center; gap: var(--activity-gap); width: 100%; min-width: 0; min-height: var(--control); padding: var(--activity-padding); color: var(--color-muted-foreground); font-size: var(--text-sm); text-align: left; }
  .pending-row > :global(svg) { flex: none; color: var(--color-live); }
  .line { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .open-glyph { display: flex; margin-inline-start: auto; flex: none; }

  /* A finger's target on a phone. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .host :global(.decision-actions > button), .command { min-height: var(--touch-target); }
  }
</style>
