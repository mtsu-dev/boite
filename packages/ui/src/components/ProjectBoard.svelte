<script module lang="ts">
  /** Each project's half-written card, kept while the drawer shows the terminal or another project's board. */
  const drafts = new Map<string, string>();
</script>

<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { MessagesSquare, Play, Plus, Puzzle } from '@lucide/svelte';
  import { CONVERSATION_PROFILE_ID, TODO_TEXT_MAX, threadBusy, type SharedBoardCommand, type SharedProjectThread, type ThreadId, type Todo } from '@boite/contracts';
  import { confirm } from '../lib/confirm.svelte';
  import { BOARD_COLUMNS, cardColumn, type BoardColumn } from '../lib/board';
  import { separator, type MenuItem } from '../lib/menu';
  import { fill, strings } from '../lib/strings';
  import { count as countText, titleFrom } from '../lib/format';
  import { errorText } from '../lib/errors';
  import { secureId } from '../lib/secure-id';
  import { sameSharedProject, sharedTodo } from '../lib/shared-ui';
  import { contactsParts } from '../lib/contacts-entry';
  import type { Store } from '../lib/store.svelte';
  import GoalChecklist from './GoalChecklist.svelte';
  import InfoTip from './InfoTip.svelte';
  import Menu from './Menu.svelte';
  import ProviderLogo from './ProviderLogo.svelte';

  /**
   * The project's todos in four columns. To do holds the cards nobody works
   * on; a card put In progress starts a `/goal2` conversation on it, and its
   * bar is that goal's checklist; In review holds a goal under review and the
   * cards an agent or a passed review left for the user to confirm; Done is
   * what the user confirmed. A card moves by drag on a desktop and by its
   * menu anywhere. A phone, or a board too narrow for four columns, shows one
   * column a screen, swiped like a home screen, with a dot per column under it.
   */
  let { store, threadId, narrow }: { store: Store; threadId: ThreadId; narrow: boolean } = $props();

  /** Four columns at their narrowest (`.column`), their gaps and the board's padding: below it, the board pages like a phone's. */
  const FOUR_COLUMNS = 4 * 168 + 3 * 8 + 20;
  let width = $state(0);
  let pager = $derived(narrow || width > 0 && width < FOUR_COLUMNS);

  type Column = BoardColumn;
  const COLUMNS = BOARD_COLUMNS;

  let projectId = $derived(store.openThread?.projectId ?? null);
  let sharedProjectId = $derived(contactsParts ? store.shared.boards[threadId] : undefined);
  let scope = $derived(sharedProjectId ? {threadId, sharedProjectId} : null);
  let shared = $derived(scope ? store.shared.view(scope) : undefined);
  let projects = $derived(contactsParts ? (store.shared.projects[threadId] ?? []).filter(p => p.shared.state === 'active') : []);
  let held = $derived(scope ? (shared?.board ?? []).map(card => sharedTodo(card, projectId ?? '', scope!.sharedProjectId)) : (projectId ? store.todos[projectId] ?? [] : []).filter(todo => !todo.shared));
  let todos = $derived(held.filter(todo => !store.removingTodos.includes(todo.id)));
  let error = $state('');
  /** Cards whose conversation is being made: they sit In progress from the drop. */
  let starting = $state<string[]>([]);
  /** Cards moved while the machine has not answered yet: they sit where they were put. */
  let moving = $state<Record<string, Column>>({});
  let unfolded = $state<string[]>([]);
  let dragged = $state<string | null>(null);
  let over = $state<Column | null>(null);
  // Project IDs collide across machines: the machine is part of the key, as for threads.
  let draftKey = $derived(projectId ? store.threadKey(projectId) : '');
  let draft = $derived(drafts.get(draftKey) ?? '');
  let adding = $derived(Boolean(drafts.get(draftKey)));
  $effect(() => { if (draftKey) drafts.set(draftKey, draft); });
  /** Over the machine's limit the text stays in the field and the line under it says so; Enter adds nothing. */
  let tooLong = $derived(draft.trim().length > TODO_TEXT_MAX);
  let board = $state<HTMLElement | undefined>(undefined);
  let page = $state(0);
  let selected = $state<SharedProjectThread | null>(null);
  type BoardEdit = {kind: 'update'; text?: string; status?: Todo['status']} | {kind: 'release'; claimId: string} | {kind: 'remove'};

  $effect(() => {
    if (projectId) untrack(() => void store.loadTodos(threadId));
  });
  $effect(() => {
    if (contactsParts && store.connection === 'ready') untrack(() => { void store.shared.load(threadId).catch(e => { error = errorText(e); }); });
  });
  $effect(() => { const captured = scope; if (captured) return untrack(() => store.shared.watch(captured, ['board', 'threads'])); });
  async function apply(todo: Todo, command: BoardEdit, at = scope) {
    if (!at) return;
    const receipt = await store.shared.call('sharedBoard.apply', {...at, command: {...command, cardId: todo.id, requestId: secureId()} as SharedBoardCommand});
    if (!['applied', 'queued'].includes(receipt.outcome)) throw new Error(strings.shared.conflict);
  }

  function localWorker(todo: Todo): boolean {
    return !todo.shared || Boolean(shared?.project && todo.shared.card.assignment && sameSharedProject(todo.shared.card.assignment.worker.project, shared.project.local));
  }

  function foreignWorker(todo: Todo): SharedProjectThread | undefined {
    const worker = todo.shared?.card.assignment?.worker;
    return worker ? shared?.threads.find(row => store.shared.threadKey(row.ref) === store.shared.threadKey(worker)) : undefined;
  }

  async function resume(todo: Todo): Promise<void> {
    error = '';
    if (scope && todo.shared?.card.assignment && localWorker(todo)) await store.shared.call('sharedBoard.start', {...scope, threadId: todo.shared.card.assignment.worker.threadId, cardId: todo.id, claimId: todo.shared.card.assignment.claimId});
    else if (!scope && await approveStart(todo)) await store.resumeCardGoal(threadId, todo);
  }

  /** A new card inherits the open thread's model, but not its delegation
   * profiles. An existing conversation may have a separate reviewer. */
  async function approveStart(todo: Todo): Promise<boolean> {
    const client = store.client;
    const origin = threadId;
    if (!client) return false;
    const linked = todo.goalThreadId;
    const readThread = () => linked
      ? client.call('threads.get', { threadId: linked, limit: 1, compactToolParts: true })
      : store.openThread;
    const from = await readThread();
    if (!from || from.id !== (linked ?? origin)) return false;
    const { providerId, accountId, model: selectedModel } = from;
    const models = store.providerOf(providerId)?.models ?? [];
    const fallback = linked ? null : models.find(model => model.default)?.id ?? models[0]?.id;
    const model = selectedModel ?? fallback ?? fill(strings.board.defaultModel, { provider: providerId });
    const profiles = linked ? (await client.call('delegation.get', { threadId: linked })).config.profiles : [];
    const reviewer = profiles.find(p => p.id.toLowerCase() === 'reviewer' || p.name.trim().toLowerCase() === 'reviewer')
      ?? profiles.find(p => p.id === CONVERSATION_PROFILE_ID);
    const current = (hasGoal = false) => {
      if (store.client !== client || threadId !== origin || scope) return false;
      const card = todos.find(card => card.id === todo.id && card.goalThreadId === linked && card.text === todo.text);
      if (!card) return false;
      if (card.goal || (linked && hasGoal)) { error = strings.board.goalPresent; return false; }
      return true;
    };
    if (!current(!!from.activity?.goal)) return false;
    const accepted = await confirm.ask({
      title: strings.board.startTitle,
      body: fill(strings.board.startBody, { card: titleFrom(todo.text, 100), model, reviewer: reviewer?.model ?? model }),
      confirmLabel: strings.board.start,
      cancelLabel: strings.common.cancel
    });
    if (!accepted || !current()) return false;
    // Plain goals do not appear on cards. Recheck the thread even on older cores.
    const latest = await readThread();
    if (!current(!!latest?.activity?.goal)) return false;
    if (!latest || latest.id !== from.id || latest.model !== selectedModel || latest.accountId !== accountId || latest.providerId !== providerId) {
      error = strings.board.modelChanged;
      return false;
    }
    return true;
  }

  function columnOf(todo: Todo): Column {
    return starting.includes(todo.id) ? 'doing' : moving[todo.id] ?? cardColumn(todo);
  }

  /** In progress with no goal on its conversation: a start cut short, or the goal removed there. */
  function stalled(todo: Todo): boolean {
    return Boolean(todo.goalThreadId) && !todo.goal && todo.status === 'open' && !starting.includes(todo.id);
  }

  let columns = $derived(COLUMNS.map((column) => ({ column, cards: todos.filter((todo) => columnOf(todo) === column) })));

  /** On a phone the board would leave the conversation it opens a sliver: it steps aside, Panel or Ctrl+J brings it back. */
  function openConversation(id: ThreadId): void {
    if (narrow || window.matchMedia?.('(pointer: coarse)').matches) store.hideBoard();
    void store.open(id);
  }

  async function move(todo: Todo, to: Column): Promise<void> {
    // A card whose conversation is being made waits for it: a second move would race the link the start writes.
    if (columnOf(todo) === to || starting.includes(todo.id)) return;
    if (scope && todo.shared) {
      if (pager) goTo(COLUMNS.indexOf(to));
      error = '';
      starting = [...starting, todo.id];
      try {
        if (to === 'doing' && !todo.shared.card.assignment) await store.shared.startCard(scope, todo.shared.card);
        else if (to === 'doing' && localWorker(todo) && ['reserved', 'uncertain'].includes(todo.shared.card.assignment!.state)) await resume(todo);
        else if (to === 'todo' && todo.shared.card.assignment) await apply(todo, {kind: 'release', claimId: todo.shared.card.assignment.claimId});
        else await apply(todo, {kind: 'update', status: to === 'done' ? 'done' : to === 'review' ? 'claimed' : 'open'});
      } catch (e) { error = errorText(e); }
      finally { starting = starting.filter(id => id !== todo.id); }
      return;
    }
    if (scope || todo.shared) return;
    error = '';
    if (to === 'doing' && !todo.goalThreadId) {
      try {
        if (!await approveStart(todo)) return;
        starting = [...starting, todo.id];
        if (pager) goTo(COLUMNS.indexOf(to));
        await store.startCardGoal(threadId, todo);
      } catch (e) { error = errorText(e); }
      finally { starting = starting.filter((id) => id !== todo.id); }
      return;
    }
    const linked = todo.goalThreadId;
    let detach: { threadId: ThreadId; stop: boolean } | undefined;
    if (to === 'todo' && linked) {
      const thread = store.threads.find(thread => thread.id === linked);
      const active = todo.goal?.status === 'active' || thread && threadBusy(thread);
      const origin = threadId;
      const client = store.client;
      const choice = active ? await confirm.choose({
        title: strings.board.returnTitle,
        body: fill(strings.board.returnBody, { card: titleFrom(todo.text, 100) }),
        cancelLabel: strings.common.cancel,
        altLabel: strings.board.detach,
        confirmLabel: strings.board.stop,
        danger: true
      }) : 'alt';
      if (choice === 'cancel' || threadId !== origin || client !== store.client || scope) return;
      detach = { threadId: linked, stop: choice === 'confirm' };
    }
    moving = { ...moving, [todo.id]: to };
    let moved = false;
    try {
      moved = detach
        ? await store.updateTodo(threadId, todo.id, { status: 'open', goalThreadId: null }, detach)
        : await store.updateTodo(threadId, todo.id, { status: to === 'done' ? 'done' : to === 'review' ? 'claimed' : 'open' });
    } finally {
      // The answer brought the list that places it; a refusal puts it back, its reason in the error.
      const { [todo.id]: _done, ...rest } = moving;
      moving = rest;
    }
    if (moved && pager) goTo(COLUMNS.indexOf(to));
  }

  /**
   * Off the board and the panel at once, with Undo while the toast offers it
   * (`removeTodoLater`); the machine forgets the card only then, even with
   * the board closed meanwhile.
   */
  function remove(todo: Todo): void {
    const captured = scope;
    const from = threadId;
    store.removeTodoLater(todo, () => captured ? apply(todo, {kind: 'remove'}, captured).catch(e => { error = errorText(e); }) : store.removeTodo(from, todo.id));
  }

  function actions(todo: Todo): MenuItem[] {
    const here = columnOf(todo);
    return [
      ...COLUMNS.filter((column) => column !== here).map((column) => ({ id: `move:${column}`, label: fill(strings.board.moveTo, { column: strings.board.columns[column] }), disabled: starting.includes(todo.id) || Boolean(scope && !shared?.authorityAvailable && (column === 'doing' || column === 'todo' && todo.shared?.card.assignment)) })),
      ...(todo.goalThreadId ? [separator('sep-thread'), ...(stalled(todo) && localWorker(todo) ? [{ id: 'resume', label: strings.board.resume, glyph: Play }] : []),
        { id: 'open', label: strings.board.openThread, glyph: MessagesSquare, disabled: !localWorker(todo) && !foreignWorker(todo) }] : []),
      separator('sep-remove'),
      { id: 'remove', label: strings.board.remove, danger: true }
    ];
  }

  function pick(todo: Todo, id: string): void {
    if (id.startsWith('move:')) void move(todo, id.slice(5) as Column);
    else if (id === 'open' && todo.goalThreadId) { if (localWorker(todo)) openConversation(todo.goalThreadId); else selected = foreignWorker(todo) ?? null; }
    else if (id === 'resume') void resume(todo).catch(e => { error = errorText(e); });
    else if (id === 'remove') remove(todo);
  }

  /** The agent on a card's goal: its model, the machine it runs on, and whether a turn is running. */
  function agentOf(todo: Todo): { providerId: string; label: string; running: boolean } | null {
    if (todo.shared?.card.assignment) {
      const assignment = todo.shared.card.assignment, project = shared?.project;
      const own = project && sameSharedProject(assignment.worker.project, project.local);
      const info = assignment.workerInfo;
      return {providerId: info?.agent.split(' ')[0] ?? '', label: [own ? strings.shared.you : project?.contact.name, info?.machine, info?.agent].filter(Boolean).join(' · '), running: assignment.state === 'running'};
    }
    const thread = todo.goalThreadId ? store.threads.find((entry) => entry.id === todo.goalThreadId) : undefined;
    if (!thread) return null;
    const model = thread.model ? store.providers.find((provider) => provider.id === thread.providerId)?.models.find((entry) => entry.id === thread.model)?.name ?? thread.model : null;
    const machine = store.core?.hostname;
    return { providerId: thread.providerId, label: [model, machine].filter(Boolean).join(' · '), running: thread.status === 'running' };
  }

  async function add(): Promise<void> {
    const text = draft.trim();
    const key = draftKey;
    if (!text) { adding = false; return; }
    if (tooLong) return;
    error = '';
    // Emptied at once, ready for the next card: a slow answer never leaves Enter looking ignored, nor sends the card twice.
    draft = '';
    // The store reports its own refusal and answers no card: the text comes back then too.
    let added = false;
    try {
      if (scope) {
        const receipt = await store.shared.call('sharedBoard.apply', {...scope, command: {kind: 'add', text, cardId: secureId(), requestId: secureId()}});
        if (!['applied', 'queued'].includes(receipt.outcome)) throw new Error(strings.shared.conflict);
        added = true;
      } else added = Boolean(await store.addTodo(threadId, text));
    } catch (e) {
      error = errorText(e);
    }
    if (!added) {
      // Back in the project it was written for, even when another one is open by now.
      if (key !== draftKey) { if (!drafts.get(key)) drafts.set(key, text); }
      else if (!draft) draft = text;
      return;
    }
    // The newest card leads To do: the column scrolls back to it, wherever it was read.
    await tick();
    const list = board?.querySelector<HTMLElement>('[data-column=todo] .cards');
    if (list) list.scrollTop = 0;
  }

  function toggle(todo: Todo): void {
    unfolded = unfolded.includes(todo.id) ? unfolded.filter((id) => id !== todo.id) : [...unfolded, todo.id];
  }

  function onScroll(): void {
    if (board && board.clientWidth > 0) page = Math.round(board.scrollLeft / board.clientWidth);
  }

  function goTo(index: number): void {
    if (!board) return;
    page = index;
    const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches || document.documentElement.dataset.motion === 'reduced';
    board.scrollTo({ left: index * board.clientWidth, behavior: reduced ? 'auto' : 'smooth' });
  }

  function drop(event: DragEvent, column: Column): void {
    event.preventDefault();
    const todo = todos.find((entry) => entry.id === dragged);
    dragged = null;
    over = null;
    if (todo) void move(todo, column);
  }

  function focusOnMount(node: HTMLInputElement): void {
    node.focus();
  }
</script>

{#if projects.length || scope}
  <div class="sharing" data-testid="board-sharing">
    <Menu items={[{id: '', label: strings.shared.local}, ...projects.map(p => ({id: p.shared.id, label: fill(strings.shared.with, {name: p.contact.name})}))]} label={strings.shared.board} testid="board-sharing-menu" onpick={id => { store.shared.boards[threadId] = id || undefined; }}>
      <span>{scope ? fill(strings.shared.with, {name: shared?.project?.contact.name ?? ''}) : strings.shared.local}</span>
    </Menu>
    {#if scope && shared?.project?.shared.state === 'revoked'}<span>{strings.shared.state.revoked}</span>
    {:else if scope && !shared?.project?.shared.access.every(a => a.board)}<span>{strings.shared.boardWaiting}</span>
    {:else if scope && !shared?.authorityAvailable}<span role="status">{strings.shared.authorityUnavailable}</span>{/if}
  </div>
{/if}
{#if error || shared?.error}<p class="board-error" role="alert" data-testid="board-error">{error || shared?.error}</p>{/if}
<div class="board" class:pager bind:this={board} bind:clientWidth={width} onscroll={pager ? onScroll : undefined} data-testid="project-board">
  {#each columns as { column, cards } (column)}
    <section class="column" class:over={over === column} data-column={column} data-testid="board-column"
      aria-label={strings.board.columns[column]}
      ondragover={(event) => { if (dragged) { event.preventDefault(); over = column; } }}
      ondragleave={(event) => { if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node | null)) over = null; }}
      ondrop={(event) => drop(event, column)}>
      <header class="column-head">
        <span class="ui-label">{strings.board.columns[column]}</span>
        {#if column === 'doing'}<InfoTip topic={strings.board.columns.doing} text={strings.board.doingHint} testid="board-doing-hint" />{/if}
        <span class="count ui-label" data-testid="board-count">{cards.length}</span>
      </header>
      <ul class="cards">
        {#each cards as todo (todo.id)}
          {@const agent = agentOf(todo)}
          {@const listed = todo.goal?.checklist?.items.filter((item) => item.status !== 'cancelled') ?? []}
          {@const ticked = listed.filter((item) => item.status === 'done').length}
          {@const open = unfolded.includes(todo.id) && todo.goal?.checklist}
          <li class="card" class:done={column === 'done'} class:lifted={dragged === todo.id} draggable={!pager && !starting.includes(todo.id)}
            data-testid="board-card" data-todo={todo.id}
            ondragstart={(event) => { dragged = todo.id; event.dataTransfer?.setData('text/plain', todo.id); if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move'; }}
            ondragend={() => { dragged = null; over = null; }}>
            <div class="card-head">
              {#if todo.goal?.checklist}
                <button type="button" class="ghost text" aria-expanded={Boolean(open)} title={todo.text} data-testid="board-card-text" onclick={() => toggle(todo)}>{todo.text}</button>
              {:else}
                <span class="text" title={todo.text} data-testid="board-card-text">{todo.text}</span>
              {/if}
              <Menu items={actions(todo)} onpick={(id) => pick(todo, id)} variant="ghost" placement="bottom" align="end" label={strings.board.actions} testid="board-card-menu">
                <span class="dots" aria-hidden="true">···</span>
              </Menu>
            </div>
            {#if agent}
              <span class="agent ui-label" data-testid="board-card-agent">
                <ProviderLogo providerId={agent.providerId} size={12} />
                <span class="agent-label">{agent.label}</span>
                {#if agent.running}<span class="running" aria-hidden="true"></span>{/if}
              </span>
            {/if}
            {#if todo.plugin}
              <span class="agent ui-label" data-testid="board-card-plugin" title={todo.plugin.pluginId}><Puzzle size={12} strokeWidth={1.75} aria-hidden="true" /><span class="agent-label">{fill(strings.plugins.byPlugin, { name: todo.plugin.pluginName })}</span></span>
            {/if}
            {#if todo.shared?.card.pending}<span class="state muted ui-label">{strings.shared.queued}</span>{/if}
            {#if todo.shared?.card.assignment?.state === 'reserved' || todo.shared?.card.assignment?.state === 'uncertain'}<span class="state muted ui-label">{todo.shared.card.assignment.state === 'reserved' ? strings.shared.reserved : strings.shared.uncertain}</span>{/if}
            {#if listed.length > 0}
              <div class="progress-row" data-testid="board-card-progress">
                <progress max={listed.length} value={ticked} aria-hidden="true"></progress>
                <span class="meta ui-label">{fill(ticked < 2 ? strings.activity.checklistCountOne : strings.activity.checklistCount, { done: String(ticked), total: String(listed.length) })}</span>
              </div>
            {/if}
            {#if starting.includes(todo.id)}
              <span class="state muted ui-label" data-testid="board-card-state">{strings.board.starting}</span>
            {:else if todo.goal?.reviewing}
              <span class="state review ui-label" data-testid="board-card-state">{strings.board.reviewing}</span>
            {:else if todo.status === 'claimed'}
              <span class="state awaiting ui-label" data-testid="board-card-state">{strings.board.awaiting}</span>
            {:else if stalled(todo)}
              <span class="state muted ui-label" data-testid="board-card-state">{strings.board.stalled}</span>
            {:else if todo.status === 'open' && todo.goal?.status === 'complete'}
              <span class="state review ui-label" data-testid="board-card-state">{strings.board.goalComplete}</span>
            {:else if todo.status === 'open' && todo.goal?.status === 'paused'}
              <span class="state muted ui-label" data-testid="board-card-state">{strings.board.goalPaused}</span>
            {/if}
            {#if open && todo.goal?.checklist}
              <div class="checklist"><GoalChecklist {store} checklist={todo.goal.checklist} dense /></div>
            {/if}
          </li>
        {/each}
      </ul>
      {#if column === 'todo' && (!scope || shared?.project?.shared.state === 'active' && shared.project.shared.access.every(a => a.board))}
        {#if adding}
          <form class="add-form" onsubmit={(event) => { event.preventDefault(); void add(); }}>
            <input class="add-input" bind:value={draft} placeholder={strings.board.addPlaceholder} aria-label={strings.board.add} data-testid="board-add-input"
              aria-invalid={tooLong} use:focusOnMount
              onkeydown={(event) => { if (event.key === 'Escape') { event.stopPropagation(); draft = ''; adding = false; } }}
              onblur={() => { if (!draft.trim()) adding = false; }} />
            {#if tooLong}<p class="too-long" role="alert" data-testid="board-too-long">{fill(strings.board.tooLong, { max: countText(TODO_TEXT_MAX), count: countText(draft.trim().length) })}</p>{/if}
          </form>
        {:else}
          <button type="button" class="ghost small add" data-testid="board-add" onclick={() => (adding = true)}>
            <Plus size={13} strokeWidth={1.75} /><span class="ui-label">{strings.board.add}</span>
          </button>
        {/if}
      {/if}
    </section>
  {/each}
</div>
{#if pager}
  <div class="pages" role="tablist" aria-label={strings.board.pages} data-testid="board-pages">
    {#each columns as { column, cards }, index (column)}
      <button type="button" role="tab" class="page" class:on={page === index} aria-selected={page === index}
        aria-label={fill(strings.board.page, { column: strings.board.columns[column], count: String(cards.length) })}
        data-testid="board-page" onclick={() => goTo(index)}></button>
    {/each}
  </div>
{/if}

{#if contactsParts && selected && scope}{#await contactsParts.SharedThreadDialog() then module}<module.default {store} {scope} target={selected} onclose={() => { selected = null; }} />{/await}{/if}

<style>
  .sharing { display: flex; gap: 8px; align-items: center; padding: 2px 12px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .sharing > span { min-width: 0; overflow-wrap: anywhere; }
  .board-error { padding: 0 12px; margin: 4px 0; font-size: var(--text-xs); color: var(--color-danger); }
  .board {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 8px;
    padding: 8px 10px 10px;
    overflow-x: auto;
    overscroll-behavior-x: contain;
  }

  /* A phone: one column a screen, swiped and snapped like a home screen's pages. */
  .board.pager {
    gap: 0;
    padding: 6px 0 0;
    scroll-snap-type: x mandatory;
    scrollbar-width: none;
  }

  .board.pager::-webkit-scrollbar { display: none; }

  /* Four columns fit beside the contacts column on a 1280 px window; narrower, the board pages (FOUR_COLUMNS). */
  .column {
    flex: 1 1 0;
    min-width: 168px;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 6px;
    border-radius: var(--radius-md);
    background: color-mix(in oklab, var(--color-surface-3) 55%, transparent);
    transition: box-shadow var(--dur-1) var(--ease-out-quint);
  }

  .pager .column {
    flex: 0 0 100%;
    min-width: 0;
    scroll-snap-align: start;
    scroll-snap-stop: always;
    background: none;
    padding: 0 12px;
  }

  .column.over { box-shadow: inset 0 0 0 1px var(--color-muted-foreground); }

  /* One height with or without the "i", so every column's first card starts on the same line. */
  .column-head {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
    height: 22px;
    padding: 0 4px 4px;
    font-size: var(--text-xs);
    font-weight: 500;
    color: var(--color-muted-foreground);
  }

  .pager .column-head { font-size: var(--text-sm); padding: 2px 0 8px; }

  .count { margin-left: auto; font-variant-numeric: tabular-nums; }

  /* A column longer than the drawer fades its last card out instead of cutting
     it through a line. The fade is the bottom padding, so at rest it covers
     nothing (the same mask as the sidebar's rows). */
  .cards {
    list-style: none;
    margin: 0;
    padding: 0 0 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    mask-image: linear-gradient(to bottom, black calc(100% - 10px), transparent);
  }

  .card {
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: none;
    padding: 8px 6px 8px 10px;
    border-radius: var(--radius-md);
    background: var(--color-surface-2);
    font-size: var(--text-sm);
    line-height: 1.4;
  }

  .card[draggable='true'] { cursor: grab; }
  .card[draggable='true']:hover { border-color: var(--color-edge); }
  .card.lifted { opacity: 0.5; }
  .card.done .text { color: var(--color-muted-foreground); }

  .card-head {
    display: flex;
    align-items: flex-start;
    gap: 4px;
  }

  /* A long card keeps to four lines, so one card never fills its column; its title holds the rest. */
  .text {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
    text-align: left;
    color: var(--color-foreground);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    overflow: hidden;
  }

  /* The text that unfolds the checklist reads as the card's text, not as a button. */
  /* A button keeps its text on one line; a card's wraps like the others. */
  button.text {
    white-space: normal;
    justify-content: flex-start;
    padding: 0;
    height: auto;
    border: none;
    font: inherit;
    font-weight: inherit;
    line-height: inherit;
    background: none;
    cursor: pointer;
  }

  .card button.text:is(:hover, :active, :focus):not(:disabled) { background: none; color: var(--color-foreground); }

  .dots {
    font-size: var(--text-sm);
    letter-spacing: -1px;
    line-height: 1;
    color: var(--color-muted-foreground);
  }

  .card-head :global(.trigger) {
    height: 20px;
    min-width: 24px;
    padding: 0 4px;
    margin-top: -1px;
  }

  .agent {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }

  .agent-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  .running {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--color-live);
    animation: running 1.2s var(--loop-ease-out-quint-36) infinite var(--loops);
  }

  @keyframes running {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.3; }
  }

  @media (prefers-reduced-motion: reduce) { .running { animation: none; } }
  :global(html[data-motion='reduced']) .running { animation: none; }

  .progress-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  progress {
    flex: 1;
    min-width: 0;
    appearance: none;
    height: 4px;
    border: none;
    border-radius: var(--radius-sm);
    overflow: hidden;
    background: var(--color-surface-3);
  }

  progress::-webkit-progress-bar { background: var(--color-surface-3); }
  progress::-webkit-progress-value { background: var(--color-accent); transition: width var(--dur-3); }
  progress::-moz-progress-bar { background: var(--color-accent); }

  @media (prefers-reduced-motion: reduce) { progress::-webkit-progress-value { transition: none; } }

  .meta {
    flex: none;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
    font-variant-numeric: tabular-nums;
  }

  .state { font-size: var(--text-xs); font-weight: 500; }
  /* Under review at full ink; waiting on the user in the sidebar's "needs you". */
  .state.review { color: var(--color-foreground); }
  .state.awaiting { color: var(--color-live); }
  .state.muted { color: var(--color-muted-foreground); }

  .checklist {
    padding-top: 4px;
    border-top: 1px solid var(--color-border);
  }

  .add {
    flex: none;
    align-self: flex-start;
    display: flex;
    align-items: center;
    gap: 5px;
    margin-top: 6px;
    color: var(--color-muted-foreground);
  }

  .add-form { flex: none; margin-top: 6px; }

  .add-input {
    width: 100%;
    height: var(--input);
    font-size: var(--text-sm);
  }

  .too-long { margin: 4px 0 0; font-size: var(--text-xs); color: var(--color-danger); }

  .pages {
    display: flex;
    justify-content: center;
    gap: 2px;
    flex: none;
    padding: 2px 0 6px;
  }

  /* A dot with a finger-sized target around it. */
  .page {
    width: 22px;
    height: 22px;
    padding: 0;
    display: grid;
    place-items: center;
    background: none;
    border: none;
  }

  .page::after {
    content: '';
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--color-subtle);
    transition: background var(--dur-1), transform var(--dur-1) var(--ease-out-quint);
  }

  .page.on::after { background: var(--color-foreground); transform: scale(1.15); }
</style>
