<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { Store } from '../lib/store.svelte';
  import type { MenuItem } from '../lib/menu';
  import { fill, strings } from '../lib/strings';
  import { count, projectName } from '../lib/format';
  import { inbox } from '../lib/inbox.svelte';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';
  import { workRows } from '../lib/work-counts';
  import { Bot } from '@lucide/svelte';
  import Menu from './Menu.svelte';
  import StatusMark from './StatusMark.svelte';

  /**
   * The list foot's At work button: how many threads are at work on every machine, and their subagents in a lighter
   * second number behind the robot their rows' chip wears, as the phone's Threads tab counts them (MobileTabs.svelte). Nothing is drawn while nothing works.
   * A click lists those conversations, each with its project and its subagents at work, and opens the one picked on
   * the machine that holds it.
   */
  let { store, card }: {
    store: Store;
    /** The foot's name card, drawn in place of the native tooltip: "At work", then "3 threads, 5 subagents". */
    card?: Snippet<[string, string | null]>;
  } = $props();

  const machines = $derived(workspace.machinesOr(store));
  const rows = $derived(workRows(machines.map(machine => ({ machine, store: machine.store }))));
  const working = $derived(rows.filter(row => row.working).length);
  const helpers = $derived(rows.reduce((sum, row) => sum + row.helpers, 0));
  const t = strings.app.rail;
  const threadsWord = (value: number) => value === 1 ? t.threadsOne : fill(t.threadsMany, { count: count(value) });
  const helpersWord = (value: number) => value === 1 ? t.subagentsOne : fill(t.subagentsMany, { count: count(value) });
  const note = $derived([working ? threadsWord(working) : null, helpers ? helpersWord(helpers) : null].filter(Boolean).join(', ') || null);
  const label = $derived(note ? `${t.atWork} · ${note}` : t.atWork);
  const tally = (value: number) => value > 99 ? '99+' : count(value);

  const several = $derived(machines.length > 1);
  const keyOf = (machine: Machine, threadId: string) => `${machines.indexOf(machine)}:${threadId}`;
  const items = $derived<MenuItem[]>(rows.length ? rows.map(({ machine, thread, helpers: under }) => {
    const project = projectName(machine.store.projects.find(p => p.id === thread.projectId));
    const place = several ? [project, machineName(machine)].filter(Boolean).join(' · ') : project;
    const subagents = under === 0 ? null : helpersWord(under);
    return { id: keyOf(machine, thread.id), label: thread.title, hint: [place, subagents].filter(Boolean).join(' · ') || undefined, clip: true };
  }) : [{ id: 'none', label: t.atWorkNone, disabled: true }]);

  function pick(id: string) {
    const row = rows.find(each => keyOf(each.machine, each.thread.id) === id);
    if (!row) return;
    inbox.open = false;
    void workspace.select(row.machine.store, row.thread.id);
  }
</script>

{#if working || helpers}
  <div class="work" data-testid="work-status">
    <Menu {items} onpick={pick} {label} variant="ghost" testid="work-status-button" titled={!card} heading={t.atWork} cap={420}>
      <StatusMark tone="running" label={t.atWork} />
      {#if working}<span class="threads" data-testid="work-threads">{tally(working)}</span>{/if}
      {#if helpers}<span class="helpers" data-testid="work-subagents"><Bot size={11} strokeWidth={2} aria-hidden="true" />{tally(helpers)}</span>{/if}
    </Menu>
    {@render card?.(t.atWork, note)}
  </div>
{/if}

<style>
  .work { display: contents; }
  /* As wide as its numbers: the arc every working row wears, then the threads in the accent and their subagents in the
     accent lightened, as the phone's tab draws the pair. */
  .work :global(button.trigger.icon) {
    width: auto;
    min-width: var(--foot-btn, 32px);
    height: var(--foot-btn, 32px);
    padding: 0 5px;
    gap: 3px;
    font-size: 12px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    --mark-size: 9px;
  }
  .threads { color: var(--color-accent); }
  /* The robot a thread row's subagent chip wears (ThreadState.svelte), so the second number reads as theirs. */
  .helpers { display: inline-flex; align-items: center; gap: 1px; margin-left: 2px; color: color-mix(in oklch, var(--color-accent) 60%, var(--color-foreground)); }
</style>
