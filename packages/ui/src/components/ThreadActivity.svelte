<script lang="ts">
  import { tick } from 'svelte';
  import { errorText } from '../lib/errors';
  import { intervalChip } from '../lib/schedule';
  import { keptText } from '../lib/kept-words';
  import { Check, ChevronDown, Circle, CircleCheck, CircleDot, Hand, ListTodo, Pause, Play, Repeat, Reply, Square, Target, X } from '@lucide/svelte';
  import { focusComposer } from '../lib/focus';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { titleFrom } from '../lib/format';
  import { undo, UNDO_MS } from '../lib/undo.svelte';
  import Spinner from './Spinner.svelte';

  let { store }: { store: Store } = $props();
  let activity = $derived(store.openThread?.activity);
  let expanded = $state(false);
  /** The control on its way to the machine, `goal:complete` say: every button waits, the pressed one spins. */
  let saving = $state<string | null>(null);
  /** Goals and loops removed while their Undo is offered, by `thread:kind`: paused, off the bar, still on the machine. */
  let removing = $state<string[]>([]);
  let shownGoal = $derived(removing.includes(`${store.openThread?.id}:goal`) ? null : activity?.goal);
  let shownLoop = $derived(removing.includes(`${store.openThread?.id}:loop`) ? null : activity?.loop);

  let visible = $derived(Boolean(shownGoal && !shownGoal.dismissed || shownLoop || activity?.tasks.length && !activity.tasksDismissed));
  // Keep completed content mounted during the fade out, without occupying chat space.
  let tasks = $derived(activity?.tasksDismissed && visible ? [] : activity?.tasks ?? []);
  let goal = $derived(shownGoal?.dismissed && visible ? null : shownGoal);
  let loop = $derived(shownLoop);
  /** The agent stopped on a blocker: the user's next message is its answer and resumes the goal. */
  let blocked = $derived(goal?.status === 'paused' && !goal.retired && goal.blocked === true);
  let done = $derived(tasks.filter((task) => task.status === 'completed').length);
  let current = $derived(tasks.find((task) => task.status === 'in_progress')?.text ??
    (done === tasks.length ? strings.activity.allTasksDone : strings.activity.waitingTasks));
  let history = $derived([...(loop?.history ?? [])].reverse());
  const detailsId = $props.id();

  function interval(ms: number) {
    return ms % 60_000 === 0 ? intervalChip(ms / 60_000) : fill(strings.units.elapsed.seconds, { s: String(ms / 1000) });
  }

  function iteration(count: number, total?: number | null) {
    return total ? fill(strings.activity.iterationOf, { count: String(count), total: String(total) })
      : fill(strings.activity.iteration, { count: String(count) });
  }

  type Action = 'pause' | 'resume' | 'remove' | 'complete';

  async function send(threadId: string, kind: 'goal' | 'loop', action: Action): Promise<boolean> {
    if (!store.client) return false;
    try {
      const value = await store.client.call('threads.activity.control', { threadId, kind, action });
      if (store.openThread?.id === threadId) store.openThread.activity = value;
      return true;
    } catch (error) {
      store.error = errorText(error);
      return false;
    }
  }

  async function control(kind: 'goal' | 'loop', action: Action): Promise<boolean> {
    const thread = store.openThread;
    if (!thread || saving) return false;
    saving = `${kind}:${action}`;
    try { return await send(thread.id, kind, action); } finally { saving = null; }
  }

  let bar = $state<HTMLElement | undefined>(undefined);
  /**
   * The row whose Pause or Resume was clicked, until the pointer leaves the
   * button: the one that takes its place has no tooltip meanwhile, as WebKitGTK
   * reads the title under a still pointer and shows it at the next click, the
   * old action's word on the new button.
   */
  let clicked = $state<string | null>(null);
  /** Pause or Resume, a new button once pressed: one that held the focus hands it to the button now there. */
  async function press(event: MouseEvent, kind: 'goal' | 'loop', action: 'pause' | 'resume'): Promise<void> {
    const focused = document.activeElement === event.currentTarget;
    if (event.detail > 0) clicked = kind;
    await (action === 'pause' ? pause(kind) : control(kind, action));
    if (!focused) return;
    await tick();
    if (document.activeElement === document.body) bar?.querySelector<HTMLElement>(`[data-testid=activity-${kind}-pause], [data-testid=activity-${kind}-resume]`)?.focus({ preventScroll: true });
  }

  /** A running loop's one Stop: the loop pauses, then its turn stops. The composer shows no Stop of its own meanwhile. */
  let loopTurn = $derived(store.busy && loop?.status === 'active');
  async function pause(kind: 'goal' | 'loop'): Promise<boolean> {
    const turn = kind === 'loop' && loopTurn;
    if (!await control(kind, 'pause')) return false;
    if (turn) await store.stop();
    return true;
  }

  /*
   * Remove waits out its Undo: the goal or loop pauses at once, as its pause
   * button does, stopping a loop's running turn; it leaves the bar and goes
   * from the machine when the offer expires, which stops a goal's own turn
   * still running. Undo brings it back as it was, running again if it ran.
   */
  async function remove(kind: 'goal' | 'loop') {
    const thread = store.openThread;
    const entry = thread?.activity?.[kind];
    if (!thread || !entry) return;
    const running = entry.status === 'active';
    if (running && !await pause(kind)) return;
    const key = `${thread.id}:${kind}`;
    const shown = () => { removing = removing.filter((item) => item !== key); };
    removing = [...removing, key];
    const timer = setTimeout(() => {
      // A goal started here since then is not the one removed.
      const now = store.openThread?.id === thread.id ? store.openThread.activity?.[kind] : undefined;
      if (now?.status === 'active') { shown(); return; }
      void send(thread.id, kind, 'remove').finally(shown);
    }, UNDO_MS);
    const message = 'objective' in entry ? fill(strings.activity.removedGoal, { text: titleFrom(entry.objective) }) : strings.activity.removedLoop;
    undo.offer(message, async () => {
      clearTimeout(timer);
      shown();
      if (running) await send(thread.id, kind, 'resume');
    });
  }
</script>

{#if activity}
  <section bind:this={bar} class="activity" class:hidden={!visible} data-testid="thread-activity" aria-label={strings.activity.tasks} inert={!visible}>
    {#each ['goal', 'loop'] as kind (kind)}
      {@const entry = kind === 'goal' ? goal : loop}
      {@const waiting = kind === 'goal' && blocked}
      {#if entry}
        <div class="entry" class:blocked={waiting}>
        <div class="activity-row" class:finished={entry.status === 'complete'} data-testid="activity-{kind}" data-blocked={waiting || undefined}>
          {#if waiting}<Hand size={16} />{:else if kind === 'goal'}<Target size={16} />{:else}<Repeat size={16} />{/if}
          <span class="kind ui-label">{kind === 'goal' ? strings.activity.goal : strings.activity.loop}</span>
          <span class="objective" title={'objective' in entry ? entry.objective : entry.prompt}>
            {#if 'objective' in entry}{entry.objective}{:else}{iteration(entry.iterations, entry.maxIterations)}{/if}
          </span>
          {#if !waiting}<span class="meta status ui-label-box" class:live={entry.status === 'active'}><span class="ui-label">{kind === 'goal' ? strings.activity.goalState[entry.status] : strings.activity[entry.status]}</span></span>{/if}
          {#if entry.status !== 'complete' && !(kind === 'goal' && goal?.retired)}
            {@const action = entry.status === 'active' ? 'pause' : 'resume'}
            {@const stops = kind === 'loop' && loopTurn}
            <!-- A new button for each action: WebKitGTK keeps showing the tooltip of a title changed in place.
                 Not for each turn of a loop: the keyboard would lose the button at every iteration. -->
            {#key action}
            <button type="button" class="ghost small icon" disabled={Boolean(saving) || store.connection !== 'ready'} aria-busy={saving === `${kind}:${action}` || undefined}
              aria-label={stops ? strings.activity.stopLoop : entry.status === 'active' ? strings.activity.pause : strings.activity.resume}
              title={clicked === kind ? undefined : stops ? strings.activity.stopLoop : entry.status === 'active' ? strings.activity.pause : strings.activity.resume}
              data-testid="activity-{kind}-{action}" onpointerleave={() => { if (clicked === kind) clicked = null; }}
              onclick={(event) => void press(event, kind as 'goal' | 'loop', action)}>
              {#if saving === `${kind}:${action}`}<Spinner size={14} />{:else if stops}<Square size={14} />{:else if entry.status === 'active'}<Pause size={16} />{:else}<Play size={16} />{/if}
            </button>
            {/key}
          {/if}
          {#if kind === 'goal' && entry.status !== 'complete'}
            <button type="button" class="ghost small icon" disabled={Boolean(saving) || store.connection !== 'ready'} aria-busy={saving === 'goal:complete' || undefined} aria-label={strings.activity.finish} title={strings.activity.finish} data-testid="activity-goal-finish" onclick={() => void control('goal', 'complete')}>{#if saving === 'goal:complete'}<Spinner size={14} />{:else}<Check size={16} />{/if}</button>
          {/if}
          <button type="button" class="ghost small icon" disabled={Boolean(saving) || store.connection !== 'ready'} aria-label={strings.activity.remove} title={strings.activity.remove} onclick={() => void remove(kind as 'goal' | 'loop')}><X size={16} /></button>
        </div>
        {#if waiting}
          <div class="blocker" data-testid="activity-goal-blocked">
            <span class="waiting-dot" aria-hidden="true"></span>
            <p><span class="ask">{strings.activity.blocked}</span> <span class="hint">{strings.activity.blockedHint}</span></p>
            <button type="button" class="small reply" onclick={() => focusComposer({ typing: true })}><Reply size={14} />{strings.activity.reply}</button>
          </div>
        {:else if entry.error}<p class="error">{keptText(entry.error)}</p>{/if}
        </div>
      {/if}
    {/each}
    {#if tasks.length || loop}
      <button type="button" class="ghost tasks-toggle" aria-expanded={expanded} aria-controls={detailsId}
        data-testid="activity-tasks-toggle"
        onclick={() => { expanded = !expanded; }}
        onkeydown={(event) => { if (event.key === 'Escape') { expanded = false; event.stopPropagation(); } }}>
        <span class="toggle-line">
          <ListTodo size={16} />
          <span class="current ui-label">{tasks.length ? current : strings.activity.history}</span>
          {#if tasks.length}<span class="count ui-label">{fill(strings.activity.taskCount, { done: String(done), total: String(tasks.length) })}</span>{/if}
          <ChevronDown size={16} class={expanded ? 'turned' : ''} />
        </span>
        <!-- Inside the toggle so its hover fill covers the bar and the card's air
             is the same above the first line and under the bar. The count
             already says it in words, the bar only draws it. -->
        {#if tasks.length}<progress max={tasks.length} value={done} aria-hidden="true"></progress>{/if}
      </button>
      <div class="disclosure-fold" class:open={expanded} inert={!expanded}>
        <div id={detailsId}>
          {#if tasks.length}
            <ul data-testid="activity-tasks">
              {#each tasks as task (task.id)}
                <li class:done={task.status === 'completed'}>
                  <span class="task-mark" data-status={task.status} title={strings.activity[task.status]} role="img" aria-label={strings.activity[task.status]}>
                    {#if task.status === 'completed'}<CircleCheck size={14} />{:else if task.status === 'in_progress'}<CircleDot size={14} />{:else}<Circle size={14} />{/if}
                  </span>
                  <span>{task.text}</span>
                </li>
              {/each}
            </ul>
          {/if}
          {#if loop}
            {#if loop.intervalMs > 0}<p class="meta cadence">{fill(strings.activity.every, { interval: interval(loop.intervalMs) })}</p>{/if}
            <ol class="history" aria-label={strings.activity.history}>
              {#each history as run (run.turnId)}
                <li><div class="run-heading"><span>{iteration(run.iteration)}</span><span class="meta">{strings.activity[run.status]}</span></div>{#if run.summary}<p>{run.summary}</p>{/if}</li>
              {:else}<li class="meta">{strings.activity.noHistory}</li>{/each}
            </ol>
          {/if}
        </div>
      </div>
    {/if}
  </section>
{/if}

<style>
  /* The head of the composer card, in the flow, so the timeline gives way to
     it: the goal, the loop and the tasks as plain lines. Four pixels around
     every line, so a hover fill sits inset by the same four pixels on every
     side. */
  /* Past its share of the window only the open list scrolls: the rows and their buttons stay in view above it. */
  .activity { display: flex; flex-direction: column; overflow: hidden; padding: 4px; font-size: var(--text-sm); }
  .activity > * { flex: none; }
  .activity > .disclosure-fold { flex: 0 1 auto; min-height: 0; }
  .disclosure-fold.open > div { overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; }
  .activity.hidden { display: none; }
  .activity-row { display: flex; align-items: center; gap: 8px; min-height: var(--control); min-width: 0; padding: 0 2px 0 8px; }
  .activity-row > :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .activity-row button { flex: none; }
  .kind { flex: none; white-space: nowrap; font-weight: 600; color: var(--color-foreground); }
  .status { padding: 2px 8px; border-radius: var(--radius-sm); background: var(--color-surface-2); }
  .status.live { color: var(--color-accent-text); }
  .finished .status { color: var(--color-success); }
  /*
   * A blocked goal waits on the user. The question's yellow marks it in two
   * places, the hand and a slow dot, over a faint wash; the words stay in the
   * text colors so they read in both themes.
   */
  .entry.blocked { border-radius: var(--radius-md); background: color-mix(in srgb, var(--color-live) 6%, transparent); }
  .entry.blocked .activity-row > :global(svg:first-child) { color: var(--color-live); }
  .blocker { display: flex; align-items: center; gap: 8px; min-height: var(--control); padding: 0 4px 4px 13px; }
  .waiting-dot { flex: none; width: 6px; height: 6px; margin-inline: 5px; border-radius: var(--radius-full); background: var(--color-live); box-shadow: 0 0 0 3px color-mix(in srgb, var(--color-live) 22%, transparent); animation: pulse 1.8s var(--loop-ease-in-out-54) infinite var(--loops); }
  .blocker p { flex: 1; min-width: 0; margin: 0; line-height: 1.45; overflow-wrap: anywhere; }
  .ask { font-weight: 600; color: var(--color-foreground); }
  .hint { color: var(--color-muted-foreground); }
  .reply { flex: none; gap: 6px; color: var(--color-foreground); }
  .reply:hover { background: var(--color-hover); }
  .objective, .current { flex: 1; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; min-width: 0; text-align: left; }
  .meta, .count { color: var(--color-muted-foreground); font-size: var(--text-xs); flex: none; }
  .tasks-toggle { display: flex; flex-direction: column; align-items: stretch; justify-content: center; gap: 6px; width: 100%; height: auto; min-height: var(--control); padding: 6px 8px; font-weight: 400; color: var(--color-foreground); }
  .toggle-line { display: flex; align-items: center; gap: 8px; min-width: 0; line-height: 16px; }
  .toggle-line > :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .toggle-line > :global(svg:last-child) { transition: transform var(--motion-duration) var(--motion-curve); }
  .toggle-line > :global(.turned) { transform: rotate(180deg); }
  progress { display: block; appearance: none; width: 100%; height: 3px; border: none; border-radius: var(--radius-sm); overflow: hidden; background: var(--color-surface-3); }
  progress::-webkit-progress-bar { background: var(--color-surface-3); }
  progress::-webkit-progress-value { background: var(--color-accent); transition: width var(--motion-duration) var(--motion-curve); }
  progress::-moz-progress-bar { background: var(--color-accent); }
  ul, ol { list-style: none; margin: 0; padding: 2px 8px 6px; }
  li { display: flex; align-items: flex-start; gap: 8px; padding: 4px 0; line-height: 1.5; overflow-wrap: anywhere; }
  /* The same box as the toggle's icon, so the task text starts under its line. */
  .task-mark { display: inline-flex; align-items: center; justify-content: center; width: 16px; height: 1.5em; flex: none; color: var(--color-muted-foreground); }
  .task-mark[data-status='completed'] { color: var(--color-success); }
  .task-mark[data-status='in_progress'] { color: var(--color-live); }
  .done { color: var(--color-muted-foreground); }
  .history li { display: block; border-top: 1px solid var(--color-border); padding-block: 8px; }
  .run-heading { display: flex; justify-content: space-between; gap: 12px; }
  .history p { margin: 4px 0 0; white-space: pre-wrap; }
  .cadence { margin: 8px 8px 0; }
  .error { margin: 2px 8px 6px; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .activity-row { gap: 6px; }
    /* A finger's target, as the context meter's (`ContextControl`): the icons alone were 25 to 30 px to hit. */
    .activity-row button { min-width: var(--touch-target); min-height: var(--touch-target); }
    /* A phone has no tooltip and little width beside the state and the buttons: the objective takes two lines. */
    .objective { white-space: normal; overflow-wrap: anywhere; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; padding-block: 4px; }
    .blocker { align-items: flex-start; }
    .waiting-dot { margin-top: 7px; }
  }
  :global(html[data-motion='reduced']) .waiting-dot { animation: none; }
  @media (prefers-reduced-motion: reduce) { .waiting-dot { animation: none; } .activity, progress::-webkit-progress-value, .toggle-line > :global(svg:last-child) { transition: none; } }
</style>
