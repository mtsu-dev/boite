<script lang="ts">
  import { flushSync, type Snippet } from 'svelte';
  import PrivateText from './PrivateText.svelte';
  import { Bot, Inbox, LoaderCircle, Settings, UsersRound } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { count, projectName } from '../lib/format';
  import { machineName, workspace, type Machine } from '../lib/workspace.svelte';
  import { featureOn } from '../lib/features.svelte';
  import { contactsShown } from '../lib/contacts-rail.svelte';
  import { machineFilter } from '../lib/machine-filter.svelte';
  import { projectView } from '../lib/project-view.svelte';
  import { threadsNeedingYou } from '../lib/app-rail';
  import { feedThread, inbox } from '../lib/inbox.svelte';
  import { activityFeed, readableThreads } from '../lib/activity-feed';
  import { workCountLabel, workRows } from '../lib/work-counts';
  import type { MenuItem } from '../lib/menu';
  import Menu from './Menu.svelte';
  import PopoverFrame from './PopoverFrame.svelte';
  import { experimentOn } from '../lib/experiments.svelte';
  import MachineStatus from './MachineStatus.svelte';
  import { whipEntry } from '../lib/whip-entry.svelte';
  import Deferred from './Deferred.svelte';
  import LimitsButton from './LimitsButton.svelte';
  import { parts } from '../lib/deferred-parts';

  /**
   * The sidebar's compact desktop foot: Activity and Contacts on the left, then
   * what runs on every machine (the conversations and mochis, then their subagents; a click lists them), then machines, updates, limits and Settings on the right. The mochis are
   * at the list's head (SidebarMochis.svelte). Every button opens its own tooltip card above
   * it so nothing clips past the window's left edge, and every popover opens
   * beside the sidebar column. One card at a time (`tip`): the last gesture, a pointer over a button or the
   * keyboard landing on one, picks it; Escape puts away a card the keyboard brought.
   */
  let { store }: { store: Store } = $props();

  const machines = $derived(workspace.machinesOr(store));
  const stores = $derived(machines.map(machine => machine.store));
  const contactsOn = $derived(contactsShown(store));
  const unreadLabel = $derived(inbox.contactsUnread ? fill(strings.contacts.chat.unread, { count: count(inbox.contactsUnread) }) : null);

  const waiting = $derived(threadsNeedingYou(stores) + inbox.contacts);
  const waitingLabel = $derived(waiting === 1 ? strings.app.rail.waitingOne : fill(strings.app.rail.waitingMany, { count: String(waiting) }));
  /**
   * The conversations at work, as the projects' Working counts read them, with the mochis at work, then their
   * subagents: one row per conversation (lib/work-counts.ts workRows), so the counts and the list they open agree.
   */
  const mochisOn = $derived(experimentOn('resident-agents'));
  const workList = $derived(workRows(machines.map(machine => ({ machine, store: machine.store })), mochisOn));
  const working = $derived(workList.filter(row => row.working).length);
  const helpers = $derived(workList.reduce((sum, row) => sum + row.helpers, 0));
  const busyLabel = $derived(workCountLabel(working, helpers, mochisOn ? 'mochis' : 'threads'));
  const tally = (value: number) => value > 99 ? '99+' : count(value);

  /** The work count's list: each conversation with its project, its machine when there are several, and its subagents. */
  const workKey = (machine: Machine, threadId: string) => `${machines.indexOf(machine)}:${threadId}`;
  const workItems = $derived<MenuItem[]>(workList.length ? workList.map(({ machine, thread, helpers: under }) => {
    const project = projectName(machine.store.projects.find(each => each.id === thread.projectId));
    const place = machines.length > 1 ? [project, machineName(machine)].filter(Boolean).join(' · ') : project;
    const subagents = under === 0 ? null : under === 1 ? strings.app.rail.subagentsOne : fill(strings.app.rail.subagentsMany, { count: count(under) });
    return { id: workKey(machine, thread.id), label: thread.title, hint: [place, subagents].filter(Boolean).join(' · ') || undefined, clip: true };
  }) : [{ id: 'none', label: strings.app.rail.atWorkNone, disabled: true }]);

  /** The tokens burned today under the list, on the machines that answer; the others are named, never counted as zero. */
  const usageMachines = $derived(machines.filter(machine => machine.store.client !== null && machine.store.connection === 'ready'));
  const usageMissing = $derived(machines.filter(machine => !usageMachines.includes(machine)).map(machineName));
  function openUsage(close: () => void) {
    close();
    store.showSettings('usage');
  }

  function openWork(id: string) {
    const row = workList.find(each => workKey(each.machine, each.thread.id) === id);
    if (!row) return;
    inbox.open = false;
    void workspace.select(row.machine.store, row.thread.id);
  }

  /**
   * How much the foot gives up to stay on one line, as the list narrows or a figure joins it: 1, the limits' countdown
   * (the ring's fill stays); 2, the subagents' number; 3, the figures' padding; 4, Activity's count moves onto the
   * glyph's shoulder; 5, the work at hand goes altogether. Steps 1 to 4 stay in their name cards and labels. Measured,
   * since which buttons show varies by machine.
   */
  let tight = $state(0);
  let foot = $state<HTMLElement>();
  const TIGHTEST = 5;
  const whipOn = $derived(featureOn('whip') && !!whipEntry.feature);
  function fit(nav: HTMLElement) {
    // Settings' edge, not scrollWidth: the hidden name cards hang past the foot too.
    const last = nav.lastElementChild?.lastElementChild;
    const over = () => !!last && last.getBoundingClientRect().right > nav.getBoundingClientRect().right + 0.5;
    flushSync(() => { tight = 0; });
    while (tight < TIGHTEST && over()) flushSync(() => { tight++; });
  }
  $effect(() => {
    const nav = foot;
    // The slots that come and go: each one shown is watched, since a figure that appears or grows resizes its slot.
    void [contactsOn, busyLabel, whipOn];
    if (!nav || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => fit(nav));
    observer.observe(nav);
    for (const slot of nav.querySelectorAll('.slot')) observer.observe(slot);
    return () => observer.disconnect();
  });
  // A figure already given up has no width to change, so a count that moves measures again on its own.
  $effect(() => {
    const nav = foot;
    void [working, helpers, waiting];
    if (!nav || typeof requestAnimationFrame === 'undefined') return;
    const frame = requestAnimationFrame(() => fit(nav));
    return () => cancelAnimationFrame(frame);
  });

  /** The one name card showing: its slot, and whether a pointer (after the tooltip delay) or the keyboard (at once) asked. */
  let tip = $state<{ slot: string; by: 'pointer' | 'key' } | null>(null);
  const tipOf = (slot: string) => tip?.slot === slot ? tip.by : undefined;
  const slotOf = (target: EventTarget | null) => target instanceof Element ? target.closest<HTMLElement>('[data-slot]')?.dataset['slot'] ?? null : null;
  /** A finger has no hover: a tap opens the button's own surface, never its card. */
  function pointerOver(event: PointerEvent) {
    if (event.pointerType === 'touch') return;
    const slot = slotOf(event.target);
    if (slot) { if (tip?.slot !== slot || tip.by !== 'pointer') tip = { slot, by: 'pointer' }; }
    else if (tip?.by === 'pointer') tip = null;
  }
  function pointerLeave() { if (tip?.by === 'pointer') tip = null; }
  function focusIn(event: FocusEvent) {
    const slot = slotOf(event.target);
    let keyed = false;
    try { keyed = event.target instanceof Element && event.target.matches(':focus-visible'); } catch { /* An engine without the selector shows no card. */ }
    if (slot && keyed) tip = { slot, by: 'key' };
  }
  function focusOut(event: FocusEvent) {
    if (tip?.by === 'key' && slotOf(event.relatedTarget) !== tip.slot) tip = null;
  }
  function footKey(event: KeyboardEvent) {
    // An open menu takes its own Escape first (Menu.svelte stops it there): this one only meets a card alone.
    if (event.key !== 'Escape' || !tip) return;
    tip = null;
    event.preventDefault();
    event.stopPropagation();
  }

  const onActivity = $derived(store.page === 'chat' && inbox.open);
  const onContacts = $derived(store.page === 'home');
  const settingsKey = $derived(store.keyLabel('settings'));

  function showThreads() {
    inbox.open = false;
    if (store.page !== 'chat') store.showChat();
    store.sidebarCollapsed = false;
  }

  function toggleActivity() {
    if (onActivity) { showThreads(); return; }
    inbox.open = true;
    if (store.page !== 'chat') store.showChat();
    if (store.openThread) store.startDraft(undefined, { refresh: false });
    store.sidebarCollapsed = false;
  }

  function toggleContacts() {
    if (onContacts) { showThreads(); return; }
    store.showHome();
  }

  /** The middle button: its press would start an autoscroll, and on Linux its release pastes the primary selection into the focused box. */
  function holdMiddle(event: MouseEvent) {
    if (event.button === 1) event.preventDefault();
  }

  function clearFinished(event: MouseEvent) {
    if (event.button !== 1) return;
    const rows = activityFeed(machines.flatMap(machine => machine.store.threads.filter(feedThread).map(thread => ({ machine, thread, project: undefined }))));
    for (const [machine, requests] of readableThreads(rows)) void machine.store.markRead(requests);
  }

  function pickMachine(id: string | null) {
    const entries = machines.flatMap(machine => machine.store.projects.map(project => ({ machine, project })));
    const selected = projectView.selected(entries);
    if (id && selected && selected.machine.id !== id) projectView.pick('all');
    machineFilter.set(id);
  }
</script>

{#snippet railName(label: string, key: string | null = null, note: string | null = null, keyId: string | undefined = undefined)}
  <!-- A note reads under the name, not as the end of its sentence. -->
  <span class="rail-name tooltip-surface" class:stack-name={note !== null} aria-hidden="true"><span class="ui-label">{label}</span>{#if note}<span class="ui-label note">{note}</span>{/if}{#if key}<span class="kbd" id={keyId}>{key}</span>{/if}</span>
{/snippet}
{#snippet statusName(label: string, note: string | null)}{@render railName(label, null, note)}{/snippet}
{#snippet limitsName(label: string, lines: string[])}
  <span class="rail-name tooltip-surface stack-name" aria-hidden="true" data-testid="limits-card"><span class="ui-label"><PrivateText text={label} /></span>{#each lines as line, index (index)}<span class="ui-label note"><PrivateText text={line} /></span>{/each}</span>
{/snippet}
<!-- The machines' card is their menu's own surface, inert (MachineStatus.svelte): one place, one width, one order. -->
{#snippet machinesName(body: Snippet)}
  <span class="rail-name machines-name" aria-hidden="true" data-testid="machine-status-card">{@render body()}</span>
{/snippet}

<!-- The rail listens only to choose which name card shows, one at a time; its buttons keep their own handlers. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<nav class="sidebar-foot" class:t1={tight >= 1} class:t2={tight >= 2} class:t3={tight >= 3} class:t4={tight >= 4} class:t5={tight >= 5} bind:this={foot} aria-label={strings.app.rail.label} data-testid="sidebar-foot"
  onpointerover={pointerOver} onpointerleave={pointerLeave} onfocusin={focusIn} onfocusout={focusOut} onkeydown={footKey}>
  <div class="group">
    <div class="slot" class:selected={onActivity} data-slot="activity" data-tip={tipOf('activity')}>
      <button type="button" class="ghost icon foot-btn" class:on={onActivity} class:counted={waiting > 0} aria-current={onActivity ? 'page' : undefined}
        aria-label={waiting ? `${strings.mobile.activity}, ${waitingLabel}` : strings.mobile.activity} aria-describedby="nav-activity-news"
        data-testid="nav-activity" onclick={toggleActivity} onmousedown={holdMiddle} onmouseup={holdMiddle} onauxclick={clearFinished}>
        <Inbox size={17} strokeWidth={1.75} />
        {#if waiting}<span class="count" data-testid="rail-activity-waiting">{tally(waiting)}</span>{/if}
        <!-- Unread news from the Boite team: a dot, never part of the count, shown while nothing waits. -->
        <Deferred part={parts.ActivityNewsDot} quiet>{#snippet children(ActivityNewsDot)}<ActivityNewsDot {store} id="nav-activity-news" hidden={waiting > 0} place="foot" />{/snippet}</Deferred>
      </button>
      {@render railName(strings.mobile.activity, null, [waiting ? waitingLabel : null, strings.app.rail.middleClickFinished].filter(Boolean).join(' · '))}
    </div>
    {#if contactsOn}
      <div class="slot" class:selected={onContacts} data-slot="contacts" data-tip={tipOf('contacts')}>
        <button type="button" class="ghost icon foot-btn" class:on={onContacts} class:counted={inbox.contactsUnread > 0} aria-current={onContacts ? 'page' : undefined}
          aria-label={unreadLabel ? `${strings.contacts.heading}, ${unreadLabel}` : strings.contacts.heading} data-testid="rail-contacts" data-preload-view="home" onclick={toggleContacts}>
          <UsersRound size={17} strokeWidth={1.75} />
          {#if inbox.contactsUnread}<span class="count quiet" data-testid="rail-contacts-unread">{tally(inbox.contactsUnread)}</span>{/if}
        </button>
        {@render railName(strings.contacts.heading, null, unreadLabel)}
      </div>
    {/if}
    {#if busyLabel}
      <!-- What runs right now: the working rows' ring, then the bot their sub-agent chip wears. A click lists them. -->
      <div class="slot work-slot" data-slot="work" data-tip={tipOf('work')}>
        <Menu items={workItems} onpick={openWork} label={busyLabel} variant="ghost" testid="foot-work" titled={false} heading={strings.app.rail.atWork} panelLabel={strings.app.rail.atWork} anchored>
          {#snippet panel(close, rows)}
            <PopoverFrame testid="foot-work-panel" actionLabel={strings.usage.heading} actionTestid="foot-work-usage-page" onaction={() => openUsage(close)} {close}>
              {#snippet heading()}<LoaderCircle size={16} /><span>{strings.app.rail.atWork}</span>{/snippet}
              <div class="work-rows">{@render rows()}</div>
              <div class="work-usage" data-testid="foot-work-usage">
                {#if usageMachines.length}
                  {#await import('./DayUsage.svelte') then part}
                    <part.default stores={usageMachines.map(machine => machine.store)} />
                  {:catch}<small>{strings.usage.noUsage}</small>{/await}
                {:else}<small>{strings.usage.offline}</small>{/if}
                {#if usageMachines.length && usageMissing.length}<small data-testid="foot-work-usage-missing">{fill(strings.usage.machinesOffline, { machines: usageMissing.join(', ') })}</small>{/if}
              </div>
            </PopoverFrame>
          {/snippet}
          {#if working}<span class="part"><span class="work-ring" aria-hidden="true"></span><span data-testid="foot-work-threads">{tally(working)}</span></span>{/if}{#if helpers}<span class="part helpers"><Bot size={14} strokeWidth={2} aria-hidden="true" /><span data-testid="foot-work-subagents">{tally(helpers)}</span></span>{/if}
        </Menu>
        {@render railName(busyLabel)}
      </div>
    {/if}
  </div>

  <span class="grow"></span>

  <div class="group">
    <div class="slot status" class:selected={machineFilter.shown(machines) !== null} data-slot="machines" data-tip={tipOf('machines')}>
      <MachineStatus {store} filter={machineFilter.shown(machines)} onfilter={pickMachine} card={machinesName} />
    </div>
    <div class="slot extra" data-slot="updates" data-tip={tipOf('updates')}>
      <Deferred part={parts.UpdatesNotice} quiet>{#snippet children(UpdatesNotice)}<UpdatesNotice name={statusName} />{/snippet}</Deferred>
    </div>
    {#if whipOn && whipEntry.feature}
      {@const WhipButton = whipEntry.feature.WhipButton}
      <div class="slot extra" data-slot="whip" data-tip={tipOf('whip')}><WhipButton name={statusName} /></div>
    {/if}
    <div class="slot extra limits-slot" data-slot="limits" data-tip={tipOf('limits')}><LimitsButton {store} name={limitsName} /></div>
    <div class="slot" class:selected={store.page === 'settings'} data-slot="settings" data-tip={tipOf('settings')}>
      <button type="button" class="ghost icon foot-btn" class:on={store.page === 'settings'} aria-current={store.page === 'settings' ? 'page' : undefined}
        aria-label={strings.sidebar.settings} aria-describedby={settingsKey ? 'rail-settings-key' : undefined}
        data-testid="nav-settings" data-preload-view="settings" onclick={() => store.showSettings()}>
        <Settings size={17} strokeWidth={1.75} />
      </button>
      {@render railName(strings.sidebar.settings, settingsKey, null, 'rail-settings-key')}
    </div>
  </div>
</nav>

<style>
  /* The work list, then the day's tokens under a rule, both inside the frame's scrolling body. */
  .work-rows { display: flex; flex-direction: column; gap: 1px; width: min(320px, calc(100vw - 48px)); padding-block: var(--space-1); }
  .work-usage { display: grid; gap: var(--space-1); width: min(320px, calc(100vw - 48px)); padding: var(--space-2) var(--space-1) var(--space-1); border-top: 1px solid var(--color-border); }
  .work-usage small { font-size: var(--text-meta); color: var(--color-muted-foreground); }
  .work-usage :global(.daily) { width: 100%; }
  .sidebar-foot {
    display: flex;
    align-items: center;
    gap: 2px;
    /* The frame already pads the bottom of the window. Centre the controls in the full band. */
    margin-left: var(--frame-gap);
    padding-top: var(--frame-gap);
    user-select: none;
    -webkit-user-select: none;
    --foot-btn: 32px;
    --foot-ring: var(--color-frame);
  }
  /* The groups only name the two ends: every slot is the foot's own flex item, so a narrow foot can space them evenly. */
  .group { display: contents; }
  .grow { flex: 1; min-width: 4px; }
  .slot { position: relative; display: inline-flex; align-items: center; justify-content: center; flex: none; }

  .sidebar-foot :global(button.icon) {
    --button-icon: 17px;
    position: relative;
    width: var(--foot-btn);
    height: var(--foot-btn);
    padding: 0;
    border-radius: var(--radius-md);
    color: var(--color-muted-foreground);
  }
  .sidebar-foot :global(button.icon:hover:not(:disabled)) { background: var(--color-hover); color: var(--color-foreground); --foot-ring: var(--color-hover); }
  .sidebar-foot :global(button.icon.on),
  .sidebar-foot :global(button.icon.on:hover:not(:disabled)) {
    background: var(--color-active);
    color: var(--color-foreground);
    box-shadow: inset 0 0 0 1px var(--color-edge);
    --foot-ring: var(--color-active);
  }

  /* The whip spans y=4..23 in its 24-unit viewBox. Centre the drawing inside its icon. */
  .slot[data-slot="whip"] :global(svg path) { transform: translateY(-1.5px); }
  .sidebar-foot :global(.machines .trigger) { width: var(--foot-btn); height: var(--foot-btn); }
  .sidebar-foot :global(.machines .trigger svg) { width: 17px; height: 17px; }
  .sidebar-foot :global(.limits .trigger svg:not(.ring)) { width: 17px; height: 17px; }
  .sidebar-foot :global(.limits .ring) { width: 19px; height: 19px; }
  .sidebar-foot :global(.machines:not(:has(.trigger))) { display: none; }
  .status:not(:has(:global(.trigger))) { display: none; }
  .extra:not(:has(:global(button))) { display: none; }
  .sidebar-foot :global(.machines.filtered .trigger),
  .sidebar-foot :global(.machines .trigger[aria-expanded='true']) {
    background: var(--color-active);
    color: var(--color-foreground);
    box-shadow: inset 0 0 0 1px var(--color-edge);
  }
  .sidebar-foot :global(.machines .name) { display: none; }

  /* Every number in the foot sits beside its glyph on the glyph's centre line, in one face and size: Activity's
     waiting count, the work at hand and the limits' countdown (LimitsButton.svelte) read as one row. */
  .sidebar-foot { --foot-figure: var(--text-xs); }
  .sidebar-foot .foot-btn.counted { width: auto; gap: 5px; padding: 0 7px 0 6px; }
  .count, .work-slot :global(button.trigger) {
    font-size: var(--foot-figure);
    font-weight: 600;
    line-height: 1;
    font-variant-numeric: tabular-nums;
  }
  .count { color: var(--color-live); }
  /* Unread contact messages wait on no decision: the muted figure, never Activity's amber. */
  .count.quiet { color: var(--color-muted-foreground); }

  /* The work at hand: the accent the working rows wear, the subagents a shade lighter as the row chip reads them. As
     wide as its numbers, a button since a click lists the conversations behind them; it keeps its accent on hover. */
  .work-slot :global(button.trigger),
  .work-slot :global(button.trigger:hover:not(:disabled)) {
    width: auto;
    gap: 8px;
    padding: 0 5px;
    color: var(--color-accent);
  }
  .part { display: inline-flex; align-items: center; gap: 5px; }
  .part.helpers { color: color-mix(in oklch, var(--color-accent) 60%, var(--color-foreground)); }
  .work-ring { box-sizing: border-box; width: 13px; height: 13px; border: 2px solid currentColor; border-top-color: transparent; border-radius: var(--radius-full); transform: rotate(45deg); }

  /* Tooltip cards open above the button, aligned to its left edge so nothing clips off the window's left edge. */
  .rail-name {
    position: absolute;
    left: 0;
    bottom: calc(100% + 6px);
    z-index: 20;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 9px;
    --tooltip-radius: var(--radius-sm);
    font-weight: 500;
    white-space: nowrap;
    pointer-events: none;
    opacity: 0;
    transform: translateY(4px);
    transition: opacity var(--dur-1) var(--ease-out-quint), transform var(--dur-1) var(--ease-out-quint);
  }
  .rail-name .note { color: var(--color-muted-foreground); font-weight: 400; }
  .rail-name.stack-name { flex-direction: column; align-items: flex-start; gap: 6px; padding: 7px 10px; }
  /* The machines' menu surface itself (MachineStatus.svelte), drawn as the menu's overlay card draws it (Menu.svelte). */
  .rail-name.machines-name {
    display: block;
    padding: 0;
    overflow: hidden;
    background: var(--overlay-surface);
    border: 1px solid var(--overlay-edge);
    border-radius: var(--radius-overlay);
    box-shadow: var(--shadow-overlay);
  }

  /* One card for the whole foot, the last gesture's (`tip`): a pointer's after the tooltip delay, the keyboard's at once. */
  .slot[data-tip] .rail-name { opacity: 1; transform: translateY(0); }
  .slot[data-tip='pointer'] .rail-name { transition-delay: var(--tip-delay) !important; }
  .slot:has(:global([aria-expanded='true'])) .rail-name { opacity: 0; transition-delay: 0ms !important; }

  /* Narrow, the gap between the two ends would read as a stray hole: every button gets the same share of the room. */
  @container sidebar (max-width: 279px) {
    .sidebar-foot { justify-content: space-between; gap: 0; }
    .grow { display: none; }
  }
  @container sidebar (max-width: 239px) {
    .sidebar-foot { --foot-btn: 28px; margin-inline: 6px; }
  }
  /* Too little room (`tight`): the narrowest list keeps 32 px buttons (controls.css). */
  .t1 :global(.limits .countdown) { display: none; }
  .t1 :global(.limits.counting .trigger) { width: var(--foot-btn); padding: 0; }
  .t2 .part.helpers:not(:only-child) { display: none; }
  .t3 .foot-btn.counted { gap: 4px; padding: 0 4px 0 3px; }
  .t3 .work-slot :global(button.trigger) { gap: 6px; padding: 0 2px; }
  .t4 .foot-btn.counted { width: var(--foot-btn); padding: 0; }
  .t4 .count {
    position: absolute;
    left: calc(50% + 3px);
    top: 2px;
    min-width: 15px;
    height: 14px;
    box-sizing: border-box;
    padding: 0 3px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-full);
    background: var(--color-live);
    color: var(--color-on-live);
    box-shadow: 0 0 0 2px var(--foot-ring);
    font-size: 10px;
  }
  .t4 .count.quiet { background: var(--color-surface-3); color: var(--color-muted-foreground); }
  .t5 .work-slot { display: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .sidebar-foot { display: none; }
  }
</style>
