<script module lang="ts">
  import type { Turn } from '@boite/contracts';
  /** The turns that open on a wake divider rather than a prompt. */
  export type WakeKind = 'routine' | 'event' | 'pull-request' | 'delegation' | 'coordination' | 'background' | 'resume';
  const KINDS: readonly string[] = ['routine', 'event', 'pull-request', 'delegation', 'coordination', 'background', 'resume'];
  /** The wake a turn opened on, or undefined when the user or a compaction opened it. */
  export function wakeKind(turn: Pick<Turn, 'execution'> | undefined): WakeKind | undefined {
    const operation = turn?.execution?.operation;
    return operation !== undefined && KINDS.includes(operation) ? operation as WakeKind : undefined;
  }

  /** The words the core opens each wake's label with (`threads/operations.ts`), before what happened. */
  /** The label the core gives a BoiteOS job's wake (`threads/job-wakes.ts`). */
  const JOB_ENDED = 'Job ended';
  const CORE_LABELS: Record<WakeKind, string> = { routine: 'Routine', event: 'Agent event', 'pull-request': 'Pull request update', delegation: 'Agent delegation', coordination: 'Agent coordination', background: 'Background work finished', resume: 'Resumed after a restart' };

  /**
   * A wake's label cut in two: where it came from (the kind, a pull request's
   * number) and what happened, `Pull request update, #904: checks passed`
   * reading `Pull request #904` and `checks passed`. A label the core worded
   * otherwise stays whole as the result, under its kind.
   */
  export function wakeLine(kind: WakeKind, label: string, names: { kind: string; pullRequest: string }): { origin: string; result: string } {
    let rest = label.trim();
    for (const lead of [CORE_LABELS[kind], names.kind]) {
      if (rest === lead) return { origin: names.kind, result: '' };
      const cut = [', ', ' · ', ': '].find(sep => rest.startsWith(lead + sep));
      if (cut) { rest = rest.slice(lead.length + cut.length).trim(); break; }
    }
    const one = kind === 'pull-request' && !rest.includes(';') ? /^#(\d+):\s*(.+)$/.exec(rest) : null;
    return one ? { origin: names.pullRequest.replace('{number}', one[1]!), result: one[2]! } : { origin: names.kind, result: rest };
  }
</script>

<script lang="ts">
  import { Activity, Bot, CalendarClock, ChevronRight, GitPullRequest, MessagesSquare, RotateCw, Zap } from '@lucide/svelte';
  import type { Message, MessagePart } from '@boite/contracts';
  import { clockTime, fullTime } from '../lib/format';
  import { promptText } from '../lib/message-display';
  import { keptText } from '../lib/kept-words';
  import { fill, strings } from '../lib/strings';
  import { routineTitle } from '../lib/schedule';
  import type { Store } from '../lib/store.svelte';
  import { mochiEvent, wakeOpening } from '../lib/wake-words';
  import { workflowDisplay } from '../lib/workflow-view';

  /**
   * A turn the core started by itself: on a persistent agent's thread a
   * routine came due or something happened on its desk or in its projects;
   * on any thread a watched pull request changed, a delegated agent, another
   * agent or background work wrote back, or the core resumed after a restart.
   * It opens on one short line at the column's start, in place of a prompt
   * bubble the user never wrote: where it came from, what happened and its
   * time. The rule across the column stays the day's (`DayDivider`), so a
   * long history reads its dates apart from its events. The prompt the agent
   * read unfolds under the line, in place. A council's round or end is named
   * in the reader's language, with the way to its salon.
   */
  let { store, message, kind }: { store?: Store; message: Message; kind: WakeKind } = $props();
  const ICONS = { routine: CalendarClock, event: Zap, 'pull-request': GitPullRequest, delegation: Bot, coordination: MessagesSquare, background: Activity, resume: RotateCw };
  const Icon = $derived(ICONS[kind]);
  let open = $state(false);
  const part = $derived(message.parts.find((p): p is Extract<MessagePart, { type: 'text' }> => p.type === 'text'));
  const council = $derived(part?.council);
  const label = $derived(council
    ? (council.round ? fill(strings.council.delivered, { round: String(council.round), topic: council.topic }) : fill(strings.council.deliveredEnd, { topic: council.topic }))
    : part ? said(promptText(part).trim()) || strings.chat.wake[kind] : strings.chat.wake[kind]);
  /** A workflow's divider or a BoiteOS job's end, written in English by the core, in the reader's language. */
  function said(text: string): string {
    if (kind === 'background' && text === JOB_ENDED) return strings.chat.wakeJobEnded;
    if (kind === 'event') return mochiEvent(text) ?? text;
    return wakeOpening(text) ?? ((kind === 'delegation' && workflowDisplay(text)) || keptText(text));
  }
  const cut = $derived(wakeLine(kind, label, { kind: wakeOpening(part ? promptText(part).trim() : '') ?? strings.chat.wake[kind], pullRequest: strings.chat.wakePullRequest }));
  const line = $derived(kind === 'routine' ? { ...cut, result: routineTitle(cut.result) } : cut);
  /** What the agent read, when it says more than the label. */
  const prompt = $derived(part && part.text.trim() !== label ? part.text.trim() : '');
</script>

<div class="marker" data-kind={kind} data-testid="wake-marker">
  <div class="wake">
    <button type="button" class="ghost small label" aria-expanded={prompt ? open : undefined} disabled={!prompt} title={prompt ? (open ? strings.chat.wakeHide : strings.chat.wakeShow) : undefined} onclick={() => (open = !open)}>
      <!-- One run of text, so a reader and a copy read "origin · result" with no stray spaces. -->
      <span class="origin ui-label" data-testid="wake-origin"><Icon size={13} strokeWidth={1.75} />{line.origin}</span>{#if line.result || part?.byPlugin}<span class="visually-hidden">{' · '}</span><span class="ui-label text" class:attributed={part?.byPlugin} data-testid="wake-result">{line.result}{#if part?.byPlugin}{line.result ? ' · ' : ''}{fill(strings.plugins.byPlugin, { name: part.byPlugin.pluginName })}{/if}</span>{/if}
      <span class="when">
        <time datetime={new Date(message.createdAt).toISOString()} title={fullTime(message.createdAt)}>{clockTime(message.createdAt)}</time>
        {#if prompt}<span class="fold-caret" class:open aria-hidden="true"><ChevronRight size={12} /></span>{/if}
      </span>
    </button>
    {#if council && store}
      <button type="button" class="small salon" onclick={() => store.panel.openCouncil(council.councilId, council.topic)} data-testid="wake-council-open">{strings.council.open}</button>
    {/if}
  </div>
</div>
{#if prompt}
  <div class="fold" class:open>
    <div class="inner"><p class="prompt" data-testid="wake-prompt">{prompt}</p></div>
  </div>
{/if}

<style>
  /* A short line, not a rule: the rule across the column is the day's. */
  .marker { align-self: stretch; container: wake-row / inline-size; margin: 4px 0; }
  .wake {
    display: flex;
    align-items: center;
    gap: 4px 8px;
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }
  .label {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 100%;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: auto;
    min-height: var(--control-sm);
    padding: 2px 6px 2px 2px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--color-muted-foreground);
    font-size: var(--text-xs);
  }
  .label:disabled { opacity: 1; cursor: default; }
  .label:hover:not(:disabled), .label:focus-visible { background: var(--color-hover); }
  .label:hover:not(:disabled) .text, .label:focus-visible .text { color: var(--color-foreground); }
  /* Where it came from: the kind's icon and name, a pull request's number. No box, no weight: what the agent answers
     under it is what is read. */
  .origin { flex: none; display: inline-flex; align-items: center; gap: 6px; white-space: nowrap; }
  .origin :global(svg) { flex: none; color: var(--color-subtle); }
  .text { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--color-muted-foreground); transition: color var(--dur-2) var(--ease-out-quint); }
  .text.attributed { white-space: normal; overflow-wrap: anywhere; }
  .salon { flex: none; }
  .when { display: inline-flex; flex: none; align-items: center; gap: 8px; color: var(--color-subtle); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .fold { display: grid; grid-template-rows: 0fr; transition: grid-template-rows var(--dur-3) var(--ease-out-quint); }
  .fold.open { grid-template-rows: 1fr; }
  .inner { min-height: 0; overflow: hidden; }
  .prompt {
    margin: 0 0 8px;
    padding: 8px 12px;
    border-radius: var(--radius-sm);
    background: var(--color-surface-2);
    color: var(--color-muted-foreground);
    font-size: var(--text-xs);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .label { min-height: var(--touch-target); justify-content: flex-start; text-align: left; }
  }
  /* A side panel can leave a desktop conversation as narrow as a phone. The line then runs as text: one line while it
     fits, and a long one wraps with its time after its last word. */
  @container wake-row (max-width: 560px) {
    .wake { flex-wrap: wrap; }
    .label { display: block; text-align: left; line-height: 1.6; }
    .origin, .text, .when { display: inline; }
    .origin :global(svg) { margin-right: 6px; vertical-align: -2px; }
    .text { margin-left: 8px; overflow: visible; white-space: normal; overflow-wrap: anywhere; }
    .when { margin-left: 8px; }
    .fold-caret { display: inline-block; margin-left: 4px; vertical-align: -2px; }
  }
</style>
