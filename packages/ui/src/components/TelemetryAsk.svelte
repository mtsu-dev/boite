<script lang="ts">
  import { ChartColumnBig } from '@lucide/svelte';
  import { threadActive, type TelemetryState, type ThreadId } from '@boite/contracts';
  import Notice from './Notice.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { errorText } from '../lib/errors';
  import { notifyCorner } from '../lib/notify-corner';
  import { lockedBy } from '../lib/policy';
  import { strings } from '../lib/strings';
  import { askDismissed, calm, CALM_MS, dismissAsk } from '../lib/telemetry-ask';
  import type { Store } from '../lib/store.svelte';

  /**
   * The analytics question, in the corner the arriving cards share: asked
   * once, plainly, at a quiet moment after a first answer (`telemetry-ask.ts`),
   * never in the tour. Each button is the answer; the close puts it off for
   * good on this device, and nothing is sent until a choice either way.
   */
  let { store, covered = false, touring = false, calmMs = CALM_MS }: {
    store: Store;
    /** A dialog or the palette is over the page. */
    covered?: boolean;
    /** The first-launch tour is on screen. */
    touring?: boolean;
    /** Tests wait less. */
    calmMs?: number;
  } = $props();

  const t = $derived(strings.telemetry.ask);
  const card = new Closing();
  let dismissed = $state(askDismissed());
  /** The conversations seen running at the last look: one that stops while still listed has answered. */
  let running = new Set<ThreadId>();
  /** An answer came back since the app opened. */
  let answered = $state(false);
  /** Read the core once per quiet stretch: a card closed by a page change may come back at the next one. */
  let asked = false;
  let busy = $state(false);
  let error = $state('');

  $effect(() => {
    const now = new Set(store.glances.awake.filter(({ row }) => threadActive(row.status)).map(({ id }) => id));
    if ([...running].some(id => !now.has(id) && store.glances.of(id))) answered = true;
    running = now;
  });
  /** The conversation in front is at work: agents running elsewhere in the background do not hold the question. */
  const working = $derived(store.busy);
  const front = $derived(store.page === 'chat' && !covered && !touring);
  const quiet = $derived(!dismissed && calm({
    owner: store.owner && store.connection === 'ready' && store.client !== null,
    touring, chatInFront: front, answered, working,
    managed: lockedBy(store.policy, 'analytics') !== null
  }));

  $effect(() => {
    if (!quiet || asked || card.open) return;
    const owner = store, client = store.client;
    const timer = setTimeout(() => {
      asked = true;
      // A read that fails or meets another core asks nothing: the next quiet stretch reads again.
      owner.telemetryState(false).then((state: TelemetryState) => {
        if (owner.client !== client) { asked = false; return; }
        // Only a core that knows its owner has not picked asks; a build without a relay sends nothing anyway.
        if (state.undecided === true && state.configured) card.show();
      }, () => { asked = false; });
    }, calmMs);
    return () => clearTimeout(timer);
  });

  // Another page, a dialog or the tour in front: the card goes, and the next quiet moment reads the core again.
  $effect(() => {
    if (card.open && !front) { card.hide(); asked = false; }
  });

  async function choose(mode: TelemetryState['mode']) {
    const owner = store, client = store.client;
    if (!client || busy) return;
    busy = true; error = '';
    try {
      await owner.configureTelemetry(mode);
      if (owner.client === client) card.hide();
    } catch (reason) {
      if (owner.client === client) error = errorText(reason);
    } finally { busy = false; }
  }

  function later() {
    dismissAsk();
    dismissed = true;
    card.hide();
  }
</script>

{#if card.shown}
  <div class="telemetry-ask notify-corner" class:closing={card.closing} use:notifyCorner use:card.attach onanimationend={card.end} role="region" aria-label={t.label} data-testid="telemetry-ask">
    <Notice icon={ChartColumnBig} floating title={t.title} detail={t.body} info={`${strings.telemetry.basicHint} ${strings.telemetry.enhancedHint}`} testid="telemetry-ask-notice" ondismiss={later} dismissId="telemetry-ask-later">
      {#snippet actions()}
        <button type="button" class="small" disabled={busy} data-testid="telemetry-ask-basic" onclick={() => void choose('basic')}><span class="ui-label">{t.basic}</span></button>
        <button type="button" class="small" disabled={busy || lockedBy(store.policy, 'analytics') !== null} data-testid="telemetry-ask-enhanced" onclick={() => void choose('enhanced')}><span class="ui-label">{t.enhanced}</span></button>
        <button type="button" class="small" disabled={busy} data-testid="telemetry-ask-off" onclick={() => void choose('off')}><span class="ui-label">{t.off}</span></button>
      {/snippet}
      <span class="fine" data-testid="telemetry-ask-fine">{strings.telemetry.choiceNotice}</span>
      {#if error}<span class="error" role="alert">{error}</span>{/if}
    </Notice>
  </div>
{/if}

<style>
  /* Under the dialogs (60), like the other arriving cards (PluginUpdateNotice.svelte). */
  .telemetry-ask { z-index: 54; animation: rise var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  .telemetry-ask.closing { animation: fade-out var(--dur-2) var(--ease-out-quint) var(--motion-lead); pointer-events: none; }
  .fine, .error { display: block; margin-top: 4px; font-size: var(--text-xs); line-height: 1.5; }
  .error { color: var(--color-danger); overflow-wrap: anywhere; }
  @media (prefers-reduced-motion: reduce) {
    .telemetry-ask { animation: none; }
    .telemetry-ask.closing { animation-duration: 1ms; }
  }
</style>
