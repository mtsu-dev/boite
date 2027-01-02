<script lang="ts">
  import { machineName, listedName, isThisPC, machineHealth, workspace, type Machine } from '../lib/workspace.svelte';
  import { Check, Monitor, Settings2 } from '@lucide/svelte';
  import { fill, strings } from '../lib/strings';
  import type { Snippet } from 'svelte';
  import type { Store } from '../lib/store.svelte';
  import Menu from './Menu.svelte';
  import MachineReconnect from './MachineReconnect.svelte';
  import PrivateText from './PrivateText.svelte';

  /**
   * The rail's machines button and its menu; the limits are the gauge beside it
   * (LimitsButton.svelte). One
   * machine that is connected says nothing, so nothing is drawn; a second
   * machine, a filter or a connection in trouble brings back one icon, the
   * chosen machine's name beside it only while it filters the list.
   * One glyph per state, whatever the view: the monitor with a green dot while
   * every machine answers, with the offline ring (MachineOffline's) while one
   * is out of reach, switched off or lost alike, and the crossed monitor once
   * none answers.
   *
   * Hover and click show one surface, anchored on the button (`sheet`): the rail's name card draws it inert, the
   * click or Enter opens the same rows, in the same place, order and words, as the menu that filters the list. Each
   * line says its machine's own state: a machine switched off reads Offline and is left alone; one lost while the
   * user depends on it reads "Connection lost" with Reconnect beside it, so two machines of one name still say
   * which one needs a hand.
   */
  let { store, filter = null, onfilter, testid = 'machine-status', card }: {
    store: Store; filter?: string | null; onfilter?: (id: string | null) => void; testid?: string;
    /** The rail's name card, drawn in place of the native tooltip: it shows `body`, the menu's own rows, inert. */
    card?: Snippet<[Snippet]>;
  } = $props();

  const machines = $derived([...workspace.machinesOr(store)]
    .sort((a, b) => Number(isThisPC(b)) - Number(isThisPC(a))));
  const health = $derived(new Map(machines.map(m => [m, machineHealth(m, store)])));
  const issues = $derived(machines.filter(m => health.get(m) === 'lost').length);
  /** The line's dot: green answers, amber connects or was lost while needed, the offline ring is off by choice. */
  const tones = { ready: 'success', connecting: 'warning', offline: 'offline', lost: 'warning' } as const;
  const chosen = $derived(filter === null ? null : machines.find(m => m.id === filter) ?? null);
  const shown = $derived(machines.length > 1 || issues > 0 || chosen !== null);
  const several = $derived(machines.length > 1);
  const name = $derived(strings.machines.heading);
  /** Out of reach for any reason: what the glyph counts. */
  const down = $derived(machines.filter(m => health.get(m) === 'offline' || health.get(m) === 'lost').length);
  /** Each machine's own word: switched off reads Offline, lost while needed says so, a refused key asks to pair again. */
  const stateOf = (m: Machine): string => {
    const h = health.get(m);
    if (h === 'offline') return strings.connection.offline;
    if (h === 'lost') return m.store.pairingRequired ? strings.mobile.pairingRequired : strings.connection.lost;
    return strings.connection[m.store.connectionShown];
  };
  /** A thread filter must never hide the name of a machine that needs attention. */
  const states = $derived((chosen ? machines.filter(m => m === chosen || health.get(m) === 'lost') : machines).map(m => fill(strings.machines.state, { name: machineName(m), state: stateOf(m) })).join(', '));
  const note = $derived(issues > 0 ? `${issues} ${issues === 1 ? strings.connection.issue : strings.connection.issues}. ${states}` : states);
  const label = $derived(`${name} · ${note}`);

  function pick(id: string | null, close: (restoreFocus?: boolean) => void) {
    close();
    onfilter?.(id);
  }
</script>

<!-- The one surface: `live` in the menu, inert in the name card. The same head, rows and foot either way. -->
{#snippet sheet(live: boolean, close: (restoreFocus?: boolean) => void)}
  <div class="sheet" class:live inert={!live} data-testid={live ? `${testid}-sheet` : undefined}>
    <div class="head"><Monitor size={15} aria-hidden="true" /><span class="ui-label">{name}</span>{#if several}<span class="ui-label hint">{strings.machines.filterHint}</span>{/if}</div>
    <div class="rows" role={live && several ? 'menu' : undefined} aria-label={live && several ? strings.machines.filterHint : undefined}>
      {#if several}
        <div class="line">
          <button type="button" class="pick" role="menuitemradio" aria-checked={filter === null} data-row={live || undefined} tabindex={live ? undefined : -1}
            data-testid="machine-filter-all" data-value="all" onclick={() => pick(null, close)}>
            <span class="mark" aria-hidden="true">{#if filter === null}<Check size={14} />{/if}</span><span class="state-dot none" aria-hidden="true"></span>
            <span class="ui-label who">{strings.machines.all}</span><span class="ui-label state">{filter === null ? strings.machines.selected : ''}</span>
          </button>
        </div>
      {/if}
      {#each machines as m (m.id)}
        {@const h = health.get(m)}
        <div class="line" data-tone={tones[h!]} data-health={h} data-testid="machine-line">
          {#if several}
            <button type="button" class="pick" role="menuitemradio" aria-checked={m.id === filter} data-row={live || undefined} tabindex={live ? undefined : -1}
              data-machine-id={m.id} data-value={m.id} onclick={() => pick(m.id, close)}>
              <span class="mark" aria-hidden="true">{#if m.id === filter}<Check size={14} />{/if}</span><span class="state-dot" aria-hidden="true"></span>
              <span class="ui-label who"><PrivateText text={listedName(m)} /></span><span class="ui-label state" data-testid="machine-line-state">{stateOf(m)}</span>
            </button>
          {:else}
            <span class="pick"><span class="mark" aria-hidden="true"></span><span class="state-dot" aria-hidden="true"></span>
              <span class="ui-label who"><PrivateText text={listedName(m)} /></span><span class="ui-label state" data-testid="machine-line-state">{stateOf(m)}</span></span>
          {/if}
          <!-- A lost link is the one line with something to do: try now. A refused key is repaired on Machines. -->
          {#if h === 'lost' && !m.store.pairingRequired}<span class="act"><MachineReconnect store={m.store} testid="machine-line-reconnect" inline row={live} /></span>{/if}
        </div>
      {/each}
    </div>
    <div class="rule" role="separator"></div>
    <footer>
      <button type="button" class="ghost manage" data-row={live || undefined} tabindex={live ? undefined : -1} data-testid="machine-status-manage"
        onclick={() => { close(false); store.showSettings('machines'); }}><Settings2 size={15} aria-hidden="true" /><span class="ui-label">{strings.connection.manage}</span></button>
    </footer>
  </div>
{/snippet}

{#snippet inert()}{@render sheet(false, () => {})}{/snippet}

<!-- The wrapper stays, empty, so the connection state is always readable on it. -->
<div class="machines" class:filtered={chosen !== null} data-testid={testid === 'machine-status' ? 'status-connection' : `${testid}-status`} data-state={store.connection} aria-live="polite">
  {#if shown}
    <Menu onpick={() => {}} {label} variant="ghost" {testid} titled={!card} panelLabel={name} anchored>
      {#snippet panel(close)}{@render sheet(true, close)}{/snippet}
      <!-- The rail's optical size and stroke (the chat icon's): the crossed monitor when none answers, else the monitor and one mark, the offline ring while one is away, green while all answer. -->
      <Monitor size={19} />{#if down > 0 && down === machines.length}<span class="strike" data-testid="machine-all-offline" aria-hidden="true"></span>{:else if down > 0}<span class="dot off" data-testid="machine-offline" aria-hidden="true"></span>{:else if store.connection === 'ready'}<span class="dot on" data-testid="machine-online" aria-hidden="true"></span>{/if}
      {#if chosen}<span class="name ui-label">{machineName(chosen)}</span>{/if}
    </Menu>
    {@render card?.(inert)}
  {/if}
</div>

<style>
  .machines { min-width: 0; color: var(--color-muted-foreground); }
  .machines :global(.trigger) { font-size: var(--text-xs); }
  /* A filter hides threads, so while one is on the button says which machine. */
  .filtered :global(.trigger) { width: auto; max-width: 160px; padding: 0 8px; gap: 6px; background: var(--color-active); color: var(--color-foreground); }
  /* min-width: a flex item never shrinks below its text otherwise, and a long
     name ran out of the button instead of ending in an ellipsis. */
  .name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .machines :global(.trigger) { position: relative; }
  /* On the screen's lower right corner (the glyph is 19 px in the middle of the button), cut out of the chrome:
     the phone header's dot (MobileNavigation.svelte), so a connection reads the same on both. */
  .dot { position: absolute; left: calc(50% + 5px); top: calc(50% - 1px); width: 7px; height: 7px; border-radius: var(--radius-full); box-shadow: 0 0 0 2px var(--color-frame); }
  .dot.on { background: var(--color-success); }
  /* The offline ring (MachineOffline's mark), filled with the chrome so the glyph does not show through. */
  .dot.off { background: var(--color-frame); box-shadow: inset 0 0 0 1.5px var(--color-muted-foreground), 0 0 0 2px var(--color-frame); }
  .machines :global(.trigger:hover .dot) { box-shadow: 0 0 0 2px var(--color-hover); }
  /* None answers: the monitor crossed out, a stroke of its own weight drawn here (an icon would weigh on the first load), edged in the chrome. */
  .strike { position: absolute; left: calc(50% - 12px); top: calc(50% - 1px); width: 24px; height: 2px; border-radius: var(--radius-full); background: currentColor; box-shadow: 0 0 0 1.5px var(--color-frame); transform: rotate(45deg); }
  .machines :global(.trigger:hover .strike) { box-shadow: 0 0 0 1.5px var(--color-hover); }
  .machines :global(.trigger:hover .dot.off) { background: var(--color-hover); box-shadow: inset 0 0 0 1.5px var(--color-muted-foreground), 0 0 0 2px var(--color-hover); }

  /* The surface itself: one width whether the card or the menu draws it, its rows in one grid. */
  .sheet { box-sizing: border-box; width: max-content; min-width: 240px; max-width: min(400px, calc(100vw - 24px)); display: flex; flex-direction: column; color: var(--color-foreground); font-size: var(--text-sm); font-weight: 400; line-height: 20px; white-space: nowrap; text-align: left; }
  .head { display: flex; align-items: center; gap: 6px; height: 36px; padding: 0 var(--space-3); border-bottom: 1px solid var(--color-border); font-weight: 600; }
  .head :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .head .hint { margin-left: auto; padding-left: var(--space-4); color: var(--color-muted-foreground); font-weight: 400; font-size: var(--text-xs); }
  .rows { display: grid; grid-template-columns: 14px 7px auto auto auto; gap: 1px 0; padding: var(--overlay-pad); }
  .line { display: grid; grid-column: 1 / -1; grid-template-columns: subgrid; align-items: center; }
  .pick { display: grid; grid-column: 1 / 5; grid-template-columns: subgrid; align-items: center; column-gap: 0; height: 30px; padding: 0 var(--space-2); border: 0; border-radius: var(--radius-overlay-row); background: none; color: inherit; font: inherit; text-align: left; }
  .line:not(:has(.act)) .pick { grid-column: 1 / -1; }
  button.pick { cursor: pointer; }
  .live button.pick:hover, .live button.pick:focus-visible { background: var(--color-hover); }
  .pick[aria-checked='true'] { background: var(--color-active); }
  .mark { display: flex; color: var(--color-accent); }
  .who { min-width: 0; padding-inline: 10px var(--space-4); overflow: hidden; text-overflow: ellipsis; }
  .state { justify-self: end; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .act { display: flex; padding-left: var(--space-2); }
  .state-dot { width: 7px; height: 7px; border-radius: var(--radius-full); background: var(--color-live); }
  .state-dot.none { background: none; }
  .line[data-tone='success'] .state-dot { background: var(--color-success); }
  .line[data-tone='offline'] .state-dot { background: transparent; box-shadow: inset 0 0 0 1.5px var(--color-muted-foreground); }
  /* A link lost while needed: its word in the turn's amber, so it reads apart from a machine at rest. */
  .line[data-health='lost'] .state { color: var(--color-live-text); font-weight: 500; }
  .rule { height: 1px; background: var(--color-border); }
  footer { padding: 2px var(--overlay-pad); }
  footer .manage { gap: 8px; width: 100%; justify-content: flex-start; padding: 0 var(--space-2); font-size: var(--text-sm); }
  footer .manage :global(svg) { color: var(--color-muted-foreground); }
</style>
