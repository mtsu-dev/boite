<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { X } from '@lucide/svelte';
  import type { AgentMergeCandidate, AgentMergePreview, AgentMergeResult } from '@boite/contracts';
  import { mergeRequestId, undoReason } from '../../lib/agent-merge.svelte';
  import { memorySize, planLines, problemText, rulesLine, workLine } from '../../lib/agent-merge-plan';
  import { AgentsView, statusOf } from '../../lib/agents.svelte';
  import { avatarLit } from '../../lib/avatar-lit';
  import { Closing } from '../../lib/closing.svelte';
  import { errorText } from '../../lib/errors';
  import { focusedElement, restoreFocus } from '../../lib/focus';
  import { count } from '../../lib/format';
  import { coverChat } from '../../lib/keep-screen-on.svelte';
  import { mobileOverlay } from '../../lib/mobile-history';
  import type { Store } from '../../lib/store.svelte';
  import { fill, strings } from '../../lib/strings';
  import InfoTip from '../InfoTip.svelte';
  import AgentAvatar from './AgentAvatar.svelte';

  /**
   * Several mochis of one machine merged into a new one (`agents.merge`,
   * `docs/internals/mochis.md`). Opened from a mochi's menu: that mochi is
   * checked first and lends the merged one its face and route. The left list
   * holds every mochi of the machine, greyed with the reason where one cannot
   * join now; the right side says what the checked ones become, as the core
   * would write it. Once merged, it says so and offers the undo.
   */
  let { store, agentId, onclose }: {
    /** The machine whose mochis merge. */
    store: Store;
    /** The mochi whose menu opened the screen. */
    agentId: string;
    onclose: () => void;
  } = $props();

  const words = $derived(strings.agents.merge);
  const uid = $props.id();
  const overlay = new Closing();
  // The mochi whose menu opened the screen, once: the props do not change under an open screen.
  const into = (() => agentId)();
  const view = $derived(AgentsView.of(store));
  let preview = $state<AgentMergePreview | null>(null);
  let checked = $state<string[]>([into]);
  let name = $state('');
  let named = false;
  let busy = $state(false);
  let failure = $state<string | null>(null);
  let done = $state<{ result: AgentMergeResult; agentIds: string[]; before: number; candidates: AgentMergeCandidate[] } | null>(null);
  let dialog = $state<HTMLDivElement>();
  let previous: HTMLElement | null = null;

  const candidates = $derived(preview?.candidates ?? []);
  /** The plan for what is checked now; a stale one, while the next is on its way, is not offered. */
  const plan = $derived.by(() => {
    const next = preview?.plan ?? null;
    return next && next.agentIds.length === checked.length && checked.every(id => next.agentIds.includes(id)) ? next : null;
  });
  const face = $derived(candidates.find(candidate => candidate.agentId === (plan?.into ?? into)) ?? null);
  /** The merged mochi's face as the core wrote it: the menu mochi's, even when that one is the robot its own id draws. */
  const mergedFace = $derived.by(() => {
    const merged = done?.result.agentId;
    return done?.candidates.find(candidate => candidate.agentId === merged)?.avatar ?? '';
  });
  const lines = $derived(plan ? planLines(plan, name.trim() || face?.name || '') : null);
  /** Their rules past what a turn reads: where each one's go, said as part of the plan, not as a problem. */
  const rules = $derived(plan ? rulesLine(plan) : null);
  /** Their work folders, which stay where they are, and the routines whose command to check. */
  const work = $derived(plan ? workLine(plan, name.trim() || face?.name || '') : null);
  const ready = $derived(!!plan && plan.problems.length === 0 && name.trim().length > 0 && !busy);
  /** Why the merge just made cannot be undone yet, as the merged mochi's status says: its first turn runs at once, and greys the undo until it ends. */
  const undoBlocked = $derived.by(() => {
    const merged = done ? statusOf(view.snapshot, done.result.agentId)?.merged : null;
    return merged ? undoReason(merged) : null;
  });
  /** A mochi starting or ending work, or one added or archived elsewhere, changes what may be checked: the screen asks again. */
  const moment = $derived((view.snapshot?.status ?? []).map(status => `${status.agentId}:${status.state}`).join() + '|' + (view.snapshot?.profiles ?? []).map(profile => `${profile.id}:${profile.revision}`).join());

  let asked = 0;
  $effect(() => {
    const ids = [...checked];
    void moment;
    if (done) return;
    const client = store.client;
    if (!client) { failure = strings.connection.unavailable; return; }
    const ask = ++asked;
    client.call('agents.merge.preview', { agentIds: ids, into }).then(next => {
      if (ask !== asked) return;
      preview = next;
      if (!named) {
        const own = next.candidates.find(candidate => candidate.agentId === into);
        if (own) { name = own.name; named = true; }
      }
      // One that cannot join any more is unchecked, so the plan is the one drawn.
      const allowed = ids.filter(id => next.candidates.some(candidate => candidate.agentId === id && candidate.blocked === null));
      if (allowed.length !== ids.length) checked = allowed;
    }, error => { if (ask === asked) failure = errorText(error); });
  });

  function portal(node: HTMLElement) {
    document.body.append(node);
    return { destroy: () => node.remove() };
  }

  // Over the chat: the screen hold lets go under it (`lib/keep-screen-on.svelte.ts`).
  onMount(coverChat);
  // The mochis' snapshot stays current while the screen is up, wherever it was opened from: who may join, and when the undo may run.
  onMount(() => { const live = view; live.start(); return () => live.pause(); });
  onMount(() => {
    previous = focusedElement();
    overlay.show();
    void tick().then(() => dialog?.focus({ preventScroll: true }));
  });
  $effect(() => { if (overlay.open) return mobileOverlay(close); });

  function close() { if (!overlay.open) return; overlay.hide(); restoreFocus(previous); }
  let opened = false;
  $effect(() => { if (overlay.shown) opened = true; else if (opened) onclose(); });

  function toggle(id: string, on: boolean) {
    failure = null;
    checked = on ? [...checked.filter(other => other !== id), id] : checked.filter(other => other !== id);
  }

  async function submit() {
    if (!ready || !plan || !preview) return;
    const client = store.client;
    if (!client) { failure = strings.connection.unavailable; return; }
    busy = true;
    failure = null;
    try {
      const before = preview.candidates.length;
      const result = await client.call('agents.merge', { agentIds: plan.agentIds, into: plan.into, name: name.trim(), requestId: mergeRequestId() });
      const after = await client.call('agents.merge.preview', { agentIds: [] });
      done = { result, agentIds: plan.agentIds, before, candidates: after.candidates };
      void view.refresh();
    } catch (error) {
      failure = errorText(error);
    } finally { busy = false; }
  }

  async function undo() {
    if (!done || busy) return;
    const client = store.client;
    if (!client) { failure = strings.connection.unavailable; return; }
    busy = true;
    failure = null;
    try {
      await client.call('agents.merge.undo', { agentId: done.result.agentId, requestId: mergeRequestId() });
      // Back to the screen as it was before the click, the same mochis checked.
      checked = done.agentIds;
      done = null;
      void view.refresh();
    } catch (error) {
      failure = errorText(error);
    } finally { busy = false; }
  }

  const sub = (candidate: AgentMergeCandidate) => {
    const domain = candidate.domain.trim().split('\n')[0] ?? '';
    const size = memorySize(candidate.memory);
    return domain ? fill(words.row, { domain, size }) : fill(words.rowBare, { size });
  };

  const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])';
  function onkeydown(event: KeyboardEvent) {
    if (!overlay.open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      close();
      return;
    }
    if (event.key === 'Tab') trap(event);
    if (event.key === 'Enter' && !event.isComposing && event.target instanceof HTMLInputElement && event.target.type === 'text' && dialog?.contains(event.target)) {
      event.preventDefault();
      event.stopPropagation();
      void submit();
    }
  }
  /** While the screen is up the keyboard cannot leave it. */
  function trap(event: KeyboardEvent) {
    const stops = Array.from(dialog?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? []);
    const first = stops[0], last = stops.at(-1);
    if (!first || !last) return;
    const active = document.activeElement;
    const inside = active instanceof Node && !!dialog?.contains(active);
    if (inside && active !== (event.shiftKey ? first : last)) return;
    event.preventDefault();
    (event.shiftKey ? last : first).focus({ preventScroll: true });
  }
</script>

<svelte:window onkeydowncapture={onkeydown} />

{#if overlay.shown}
  <div class="scrim" class:closing={overlay.closing} role="presentation" use:portal use:overlay.attach onanimationend={overlay.end}
    onclick={(event) => { if (event.target === event.currentTarget) close(); }}>
    <div class="dialog" class:closing={overlay.closing} role="dialog" aria-modal="true" aria-labelledby="{uid}-title" tabindex="-1" data-testid="merge-dialog" bind:this={dialog}>
      <div class="head">
        <div class="titles">
          <h2 id="{uid}-title">{words.title}</h2>
          <p class="muted">{words.intro}</p>
        </div>
        <button type="button" class="ghost icon" aria-label={strings.common.close} title={strings.common.close} onclick={close} data-testid="merge-dialog-close"><X size={16} /></button>
      </div>

      <div class="body">
        <section class="box" aria-labelledby="{uid}-list">
          {#if done}
            <span class="section-label" id="{uid}-list">{words.after}</span>
            <ul class="rows" data-testid="merge-after">
              {#each done.candidates as candidate (candidate.agentId)}
                <li class="mrow fixed" class:in={candidate.agentId === done.result.agentId} data-testid="merge-after-row" data-agent-id={candidate.agentId}>
                  <AgentAvatar kind="profile" id={candidate.agentId} name={candidate.name} avatar={candidate.avatar} size={26} lit={avatarLit({ open: candidate.agentId === done.result.agentId })} />
                  <span class="who"><span class="nm">{candidate.name}</span><span class="sub">{sub(candidate)}</span></span>
                </li>
              {/each}
            </ul>
          {:else}
            <span class="section-label" id="{uid}-list">{words.yours}</span>
            <ul class="rows" data-testid="merge-list">
              {#each candidates as candidate (candidate.agentId)}
                {@const on = checked.includes(candidate.agentId)}
                {@const reason = candidate.blocked ? words.blocked[candidate.blocked] : null}
                <li class="row-line">
                  <label class="mrow" class:in={on} class:off={!!reason} title={reason ?? undefined} data-testid="merge-row" data-agent-id={candidate.agentId} data-blocked={candidate.blocked ?? undefined}>
                    <input type="checkbox" checked={on} disabled={!!reason || busy} onchange={(event) => toggle(candidate.agentId, event.currentTarget.checked)} data-testid="merge-check" />
                    <AgentAvatar kind="profile" id={candidate.agentId} name={candidate.name} avatar={candidate.avatar} size={26} lit={avatarLit({ open: on })} />
                    <span class="who"><span class="nm">{candidate.name}</span><span class="sub">{sub(candidate)}</span></span>
                  </label>
                  {#if reason}<InfoTip topic={fill(words.why, { name: candidate.name })} text={reason} testid="merge-why" />{/if}
                </li>
              {/each}
            </ul>
          {/if}
        </section>

        <section class="box" aria-live="polite">
          {#if done}
            <span class="section-label">{words.done}</span>
            <div class="target">
              <AgentAvatar kind="profile" id={done.result.agentId} name={done.result.name} avatar={mergedFace} size={40} lit />
              <span class="who"><span class="nm" data-testid="merge-done-name">{done.result.name}</span><span class="sub">{fill(words.follows, { count: count(done.result.from.length), names: done.result.from.join(', ') })}</span></span>
            </div>
            <dl class="lines">
              <div class="line"><dt>{words.keptLabel}</dt><dd>{words.kept}</dd></div>
            </dl>
            <div class="foot">
              <button type="button" class="small" disabled={busy || !!undoBlocked} title={undoBlocked ?? undefined} onclick={() => void undo()} data-testid="merge-undo">{busy ? words.undoing : words.undo}</button>
              <span class="tally" data-testid="merge-tally"><b>{fill(words.afterCount, { count: count(done.candidates.length) })}</b> {fill(words.insteadOf, { count: count(done.before) })}</span>
            </div>
            {#if undoBlocked}<p class="hint why" data-testid="merge-undo-why">{undoBlocked}</p>{/if}
          {:else}
            <span class="section-label">{words.become}</span>
            <div class="target">
              <AgentAvatar kind="profile" id={face?.agentId ?? into} name={name || face?.name || ''} avatar={face?.avatar ?? ''} size={40} lit />
              <input type="text" bind:value={name} maxlength="80" aria-label={words.name} autocomplete="off" disabled={busy} data-testid="merge-name" />
            </div>
            {#if plan && lines}
              <dl class="lines" data-testid="merge-plan">
                <div class="line"><dt>{words.memoryLabel}</dt><dd>
                  <span>{words.memory}</span>
                  <span class="books">{#each plan.agentIds as id (id)}{@const old = candidates.find(candidate => candidate.agentId === id)}{#if old}<span class="chip">{old.name} · {memorySize(old.memory)}</span>{/if}{/each}</span>
                  <span class="hint">{words.memoryHint}</span>
                </dd></div>
                <div class="line"><dt>{words.projectsLabel}</dt><dd>{lines.projects}</dd></div>
                <div class="line"><dt>{words.routinesLabel}</dt><dd>{lines.routines}</dd></div>
                <div class="line"><dt>{words.triggersLabel}</dt><dd>{lines.triggers}</dd></div>
                <div class="line"><dt>{words.threadsLabel}</dt><dd>{lines.threads}</dd></div>
                <div class="line"><dt>{words.connectorsLabel}</dt><dd data-testid="merge-connectors">{lines.connectors}</dd></div>
                <div class="line"><dt>{words.budgetLabel}</dt><dd>{lines.budget}</dd></div>
                {#if rules}
                  <div class="line" data-testid="merge-rules"><dt>{words.rulesLabel}</dt><dd>
                    <span>{rules.split}</span>
                    {#if rules.shared}<span class="hint">{rules.shared}</span>{/if}
                  </dd></div>
                {/if}
                {#if work}
                  <div class="line" data-testid="merge-work"><dt>{words.workLabel}</dt><dd>
                    <span>{work.work}</span>
                    {#if work.checks}<span class="hint">{work.checks}</span>{/if}
                  </dd></div>
                {/if}
                <div class="line"><dt>{words.oldLabel}</dt><dd>{words.old}</dd></div>
              </dl>
              {#if plan.problems.length}
                <ul class="problems" role="alert" data-testid="merge-problems">{#each plan.problems as problem, index (index)}<li>{problemText(problem)}</li>{/each}</ul>
              {/if}
            {/if}
            <div class="foot">
              <button type="button" class="primary small" disabled={!ready} onclick={() => void submit()} data-testid="merge-submit">{busy ? words.merging : words.submit}</button>
              <span class="tally" data-testid="merge-tally">
                {#if plan}<b>{fill(words.tally, { before: count(candidates.length), after: count(candidates.length - plan.agentIds.length + 1) })}</b>{:else}{words.pickTwo}{/if}
              </span>
            </div>
          {/if}
          {#if failure}<p class="problem" role="alert" data-testid="merge-failure">{failure}</p>{/if}
        </section>
      </div>
    </div>
  </div>
{/if}

<style>
  .scrim { position: fixed; inset: 0; z-index: 70; display: flex; align-items: flex-start; justify-content: center; padding-top: min(8vh, 72px);
    background: var(--color-scrim); animation: fade var(--dur-2) var(--ease-out-quint); }
  .scrim.closing { animation-name: fade-out; pointer-events: none; }
  .dialog { width: min(760px, calc(100vw - 32px)); max-height: min(86vh, 760px); display: flex; flex-direction: column;
    background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay);
    overflow: hidden; animation: pop var(--dur-2) var(--ease-out-quint); color: var(--color-foreground); }
  .dialog.closing { animation-name: pop-out; }
  .dialog:focus { outline: none; }
  .head { display: flex; align-items: flex-start; gap: 12px; padding: 16px 14px 12px 18px; }
  .titles { flex: 1; min-width: 0; }
  h2 { font-size: var(--text-md); margin: 0 0 4px; }
  .muted { margin: 0; font-size: var(--text-sm); line-height: 1.5; color: var(--color-muted-foreground); }
  .body { flex: 1; min-height: 0; overflow: auto; overscroll-behavior: contain; padding: 4px 18px 18px;
    display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr); gap: 12px; align-items: start; }
  .box { min-width: 0; border: 1px solid var(--color-border); border-radius: var(--radius-lg); background: var(--color-surface); padding: 12px; display: flex; flex-direction: column; gap: 8px; }
  .rows { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .row-line { display: flex; align-items: center; gap: 2px; min-width: 0; }
  .mrow { flex: 1; min-width: 0; display: flex; align-items: center; gap: 10px; min-height: var(--row); padding: 6px 8px; border-radius: var(--radius-md); cursor: pointer;
    transition: background var(--dur-2) var(--ease-out-quint); }
  .mrow:hover { background: var(--color-hover); }
  .mrow.in { background: var(--color-accent-soft); }
  .mrow.off { cursor: default; opacity: 0.5; }
  .mrow.off:hover { background: transparent; }
  .mrow.fixed { cursor: default; }
  .mrow.fixed:hover:not(.in) { background: transparent; }
  .mrow input { flex: none; margin: 0; accent-color: var(--color-accent); }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .nm, .sub { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .nm { font-weight: 600; font-size: var(--text-sm); }
  .sub { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .target { display: flex; align-items: center; gap: 10px; min-width: 0; margin: 2px 0 4px; }
  .target input { flex: 1; min-width: 0; box-sizing: border-box; }
  .lines { margin: 0; display: flex; flex-direction: column; gap: 6px; }
  .line { display: grid; grid-template-columns: 96px minmax(0, 1fr); gap: 8px; font-size: var(--text-sm); align-items: baseline; }
  .line dt { color: var(--color-muted-foreground); }
  .line dd { margin: 0; min-width: 0; display: grid; gap: 4px; overflow-wrap: anywhere; }
  .books { display: flex; flex-wrap: wrap; gap: 4px; }
  .chip { font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-md); background: var(--color-active); white-space: nowrap; }
  .hint { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .why { margin: 0; }
  .problems { margin: 0; padding-left: 18px; font-size: var(--text-xs); color: var(--color-danger); display: flex; flex-direction: column; gap: 2px; }
  .foot { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin-top: 4px; }
  .tally { font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .tally b { color: var(--color-foreground); font-weight: 600; }
  .problem { margin: 0; font-size: var(--text-xs); color: var(--color-danger); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .scrim { padding-top: 0; align-items: flex-end; }
    .dialog { width: 100%; max-height: calc(100dvh - 24px); border-radius: var(--radius-overlay) var(--radius-overlay) 0 0; border-bottom: none; }
    .head { padding: 14px 8px 10px 14px; }
    .head .icon { width: var(--touch-target); height: var(--touch-target); }
    .body { grid-template-columns: minmax(0, 1fr); padding: 4px 14px calc(14px + env(safe-area-inset-bottom)); }
    .mrow { min-height: var(--touch-target); }
    .foot button { min-height: var(--touch-target); }
  }
</style>
