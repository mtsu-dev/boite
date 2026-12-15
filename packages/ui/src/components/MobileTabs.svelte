<script lang="ts">
  import { untrack } from 'svelte';
  import { Bot, Gauge, Inbox, MessageSquare } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { experimentOn } from '../lib/experiments.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import { followAgentDirectories } from '../lib/agent-directory.svelte';
  import { agentsAtWork, subagentsAtWork, threadsAtWork, workCountLabel } from '../lib/work-counts';
  import { quotaReader, shownQuotas } from '../lib/quota-reader.svelte';
  import { limitsNotice } from '../lib/limits-meter';
  import { minuteClock } from '../lib/clock.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';

  /**
   * The phone's places, along the bottom edge where a thumb rests, the
   * desktop rail's in the same order. A new conversation is the list header's
   * "+". A conversation, a draft and an open keyboard hide the bar; the list's
   * header names the machine. Up to four places, spread evenly: Threads, Limits,
   * Activity and Bots. Limits is the accounts' quotas, the rail foot's glance as a
   * place. Contacts is the header's button beside Settings' gear: both are pages
   * with their way back, not places.
   */
  let { store, screen, waiting, navigate, inert = false }: {
    store: Store;
    screen: 'chat' | 'threads' | 'activity' | 'limits';
    /** Conversations waiting on the user on every machine, what contacts ask included: Activity carries their count. */
    waiting: number;
    navigate: (screen: 'threads' | 'activity' | 'limits') => void;
    /** Out of reach, to the keyboard and assistive tech too: under a conversation sliding in over it. */
    inert?: boolean;
  } = $props();
  const bots = $derived(experimentOn('resident-agents'));
  const current = $derived(store.page === 'agents' ? 'agents' : store.page === 'home' ? null : screen);
  const page = (place: string) => current === place ? 'page' as const : undefined;

  /** The bots at work on every machine, as the desktop's switch counts them: the waiting colour once one needs the user. */
  const stores = $derived(workspace.machines.length ? workspace.machines.map(machine => machine.store) : [store]);
  const atWork = $derived(bots ? agentsAtWork(stores) : { count: 0, waiting: false });
  followAgentDirectories(() => stores, () => bots);
  /** The conversations at work, as the desktop rail's Threads button counts them. */
  const working = $derived(threadsAtWork(stores));
  /** Their subagents at work, the lighter number beside it, as on the rail. */
  const helpers = $derived(subagentsAtWork(stores));
  const busyLabel = $derived(workCountLabel(working, helpers));
  const tally = (value: number) => value > 99 ? '99+' : value;

  /** The limits' state, as the rail foot's gauge reads it (LimitsButton.svelte): a dot once an account runs low or out. */
  const quotas = $derived(quotaReader(store.endpointUrl ?? 'here', store.core));
  const meter = $derived(limitsNotice(shownQuotas(quotas.rows ?? [], store.accounts, store.providers), minuteClock.now));
  $effect(() => {
    const client = store.client;
    const current = quotas;
    if (!client || store.connection !== 'ready') return;
    const off = client.on('quotas.updated', value => current.accept(value));
    untrack(() => { if (current.rows === null && !current.loading) void current.read(client, false).catch(() => {}); });
    return off;
  });
  const limitsLabel = $derived(meter ? `${strings.mobile.limits}, ${meter.kind === 'out' ? strings.mobile.limitsOut : strings.mobile.limitsLow}` : undefined);
</script>

<nav class="mobile-tabs" data-testid="mobile-tabs" aria-label={strings.mobile.navigation} {inert}>
  <button type="button" class="tab" data-testid="mobile-conversations" aria-current={page('threads')} aria-label={busyLabel ? `${strings.sidebar.threads}, ${busyLabel}` : undefined} onclick={() => navigate('threads')}>
    <span class="glyph"><MessageSquare size={20} />{#if working || helpers}<span class="badge work" class:pair={working && helpers}
      >{#if working}<span data-testid="mobile-threads-working">{tally(working)}</span>{/if}{#if helpers}<span class="helpers" data-testid="mobile-threads-subagents">{tally(helpers)}</span>{/if}</span
    >{/if}</span><span class="name ui-label">{strings.sidebar.threads}</span>
  </button>
  <button type="button" class="tab" data-testid="mobile-limits" aria-current={page('limits')} aria-label={limitsLabel} onclick={() => navigate('limits')}>
    <span class="glyph"><Gauge size={20} />{#if meter}<span class="dot limit" class:out={meter.kind === 'out'} data-testid="mobile-limits-notice" data-limit={meter.kind}></span>{/if}</span><span class="name ui-label">{strings.mobile.limits}</span>
  </button>
  <button type="button" class="tab" data-testid="mobile-activity" aria-current={page('activity')} aria-label={waiting ? `${strings.mobile.activity}, ${fill(strings.mobile.waitingElsewhere, { count: String(waiting) })}` : undefined} aria-describedby="mobile-activity-news" onclick={() => navigate('activity')}>
    <span class="glyph"><Inbox size={20} />{#if waiting}<span class="badge" data-testid="mobile-activity-waiting">{tally(waiting)}</span>{/if}<!-- Unread news: a dot, never part of the count. -->
      <Deferred part={parts.ActivityNewsDot} quiet>{#snippet children(ActivityNewsDot)}<ActivityNewsDot {store} id="mobile-activity-news" hidden={waiting > 0} place="tab" />{/snippet}</Deferred></span><span class="name ui-label">{strings.mobile.activity}</span>
  </button>
  {#if bots}
    <button type="button" class="tab" data-testid="mobile-agents" data-preload-view="agents" aria-current={page('agents')} aria-label={atWork.count ? `${strings.agents.heading}, ${fill(atWork.waiting ? strings.sidebar.surfaceWaiting : strings.sidebar.surfaceWorking, { count: String(atWork.count) })}` : undefined} onclick={() => store.showAgents()}>
      <span class="glyph"><Bot size={20} />{#if atWork.count}<span class="dot" class:working={!atWork.waiting} data-testid="mobile-agents-at-work" data-waiting={atWork.waiting}></span>{/if}</span><span class="name ui-label">{strings.agents.heading}</span>
    </button>
  {/if}
</nav>

<style>
  .mobile-tabs { display: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .mobile-tabs {
      grid-row: 3; grid-column: 1; z-index: 2;
      display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); align-items: start;
      padding: 6px max(4px, env(safe-area-inset-right)) max(6px, env(safe-area-inset-bottom)) max(4px, env(safe-area-inset-left));
      background: var(--color-background); border-top: 1px solid var(--color-border);
    }
    /* The keyboard is up: the bar would ride on top of it. */
    :global(html[data-keyboard='open']) .mobile-tabs { display: none; }
    .tab {
      display: flex; flex-direction: column; align-items: center; gap: 3px; min-width: 0; height: auto; min-height: 52px; padding: 2px 0 0;
      border: 0; border-radius: var(--radius-md); background: transparent; color: var(--color-muted-foreground);
      font-size: var(--text-meta); font-weight: 500; letter-spacing: -0.2px; -webkit-tap-highlight-color: transparent;
    }
    .glyph {
      position: relative; display: grid; place-items: center; width: 48px; height: 30px; border-radius: var(--radius-full);
      transition: background var(--dur-2) var(--ease-out-quint), color var(--dur-2) var(--ease-out-quint);
    }
    .name { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .tab[aria-current=page] { color: var(--color-foreground); }
    .tab[aria-current=page] .glyph { background: var(--color-surface-3); }
    .tab:active .glyph { background: var(--color-surface-2); }
    /* A bare amber count cut out of the bar, as the list foot's (SidebarFoot.svelte .count): amber is a dot or a count, never a
       filled badge. 11 px, the smallest a count may read at. */
    .badge {
      position: absolute; top: -3px; left: calc(50% + 5px); min-width: 18px; height: 18px; padding: 0 4px; box-sizing: border-box;
      border-radius: var(--radius-full); background: var(--color-background); color: var(--color-live);
      font-size: 11px; font-weight: 700; line-height: 18px; text-align: center;
      /* Two digits and "99+" on one line, at the tab's own spacing: it grows to the right, never wraps. */
      white-space: nowrap; letter-spacing: 0; font-variant-numeric: tabular-nums;
    }
    /* The threads at work: the same count in the accent the working rows' arc wears. */
    .badge.work { color: var(--color-accent); }
    /* Their subagents at work: a second number in the same count, the accent lightened, as on the rail. */
    .badge .helpers { color: color-mix(in oklch, var(--color-accent) 60%, var(--color-foreground)); }
    .badge.pair { display: flex; gap: 4px; }
    /* Bots: a dot, the count is Activity's alone (the number stays in the tab's name). Amber once one asks, grey while they work. */
    .dot {
      position: absolute; top: 1px; left: calc(50% + 8px); width: 8px; height: 8px; border-radius: var(--radius-full);
      background: var(--color-live); box-shadow: 0 0 0 2px var(--color-background);
    }
    .dot.working { background: var(--color-muted-foreground); }
    /* Limits: caution once an account runs low, danger once one is out, as the rail foot's ring. */
    .dot.limit { background: var(--color-caution); }
    .dot.limit.out { background: var(--color-danger); }
  }
</style>
