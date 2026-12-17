<script lang="ts">
  import { onMount, tick } from 'svelte';
  import type { AgentBrain, AgentNotebook } from '@boite/contracts';
  import { AGENT_MEMORY_MAX } from '@boite/contracts';
  import { memorySize } from '../../lib/agent-merge-plan';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { revealElement } from '../../lib/settings-flash';
  import { strings } from '../../lib/strings';

  /**
   * The agent's brain folder: MEMORY.md, what it keeps between conversations
   * and rewrites after a turn the user saw, then AGENTS.md, its ways of working.
   * `notebooks`: its notebooks below, one per domain, read here and written by
   * the mochi; `focus` opens these and brings them into view (a merged mochi's
   * domain card leads here).
   */
  let { view, agentId, notebooks = false, focus = [], ondone, oncancel }: {
    view: AgentsView;
    agentId: string;
    notebooks?: boolean;
    focus?: string[];
    /** Called with the brain once saved: the desk goes back to reading it. */
    ondone?: (brain: AgentBrain) => void;
    oncancel?: () => void;
  } = $props();
  let brain = $state<AgentBrain | null>(null);
  let books = $state<AgentNotebook[]>([]);
  let texts = $state<Record<string, string>>({});
  let opened = $state<string[]>([]);
  let shelf = $state<HTMLElement>();
  const labels = $derived(strings.agents);
  /** A built-in bot's AGENTS.md is Boite's: shown, never edited here. */
  const builtin = $derived(!!view.snapshot?.profiles.find(p => p.id === agentId)?.builtin);
  onMount(() => {
    void view.call('agents.brain.get', { agentId }).then(value => { brain = value; });
    if (notebooks) void listBooks();
  });
  async function save() { if (brain) { const saved = await view.call('agents.brain.save', { agentId, expectedRevision: brain.revision, instructions: brain.instructions, memory: brain.memory }); if (saved) { brain = saved; ondone?.(saved); } } }

  /** Read beside the brain's own call, which holds the view's one pending call. */
  async function listBooks(): Promise<void> {
    const client = view.store.client;
    if (!client) return;
    try {
      books = (await client.call('agents.notebooks.list', { agentId })).notebooks;
    } catch {
      return;
    }
    const wanted = focus.filter(name => books.some(book => book.name === name));
    if (!wanted.length) return;
    opened = wanted;
    await Promise.all(wanted.map(read));
    await tick();
    const first = [...(shelf?.querySelectorAll<HTMLElement>('[data-notebook]') ?? [])].find(book => book.dataset.notebook === wanted[0]) ?? null;
    revealElement(first, true, window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth');
  }

  async function read(name: string): Promise<void> {
    if (texts[name] !== undefined) return;
    const client = view.store.client;
    if (!client) return;
    try {
      const book = await client.call('agents.notebook.get', { agentId, name });
      texts[name] = book.text;
    } catch {
      // Gone meanwhile: its line stays, empty, until the list is read again.
    }
  }

  function toggled(name: string, open: boolean): void {
    opened = open ? [...new Set([...opened, name])] : opened.filter(value => value !== name);
    if (open) void read(name);
  }
</script>

{#if brain}
  <form class="card agents-form" data-testid="agent-brain" onsubmit={e => { e.preventDefault(); void save(); }}>
    <h2>{labels.brainFiles}</h2>
    <p class="hint">{labels.brainHint} <code class="agent-brain-path" data-testid="agent-brain-path">{brain.path}</code></p>
    <label class="agent-field"><span>{labels.notes}<small class="hint">{labels.notesHint}</small></span><textarea rows="8" maxlength={AGENT_MEMORY_MAX} bind:value={brain.memory} readonly={!view.store.owner} data-testid="agent-brain-memory"></textarea></label>
    <label class="agent-field"><span>{labels.procedures}<small class="hint">{labels.proceduresHint}</small></span><textarea rows="6" maxlength="32000" bind:value={brain.instructions} readonly={!view.store.owner || builtin} class:agent-locked-field={builtin} data-testid="agent-brain-instructions"></textarea></label>
    {#if builtin}<p class="hint agent-locked">{labels.builtin.locked}</p>{/if}
    {#if view.store.owner}<div class="agent-form-actions"><button class="primary" disabled={view.pending}><span class="ui-label">{strings.common.save}</span></button>{#if oncancel}<button type="button" class="ghost" onclick={oncancel}>{strings.common.cancel}</button>{/if}</div>{/if}
  </form>
{/if}
{#if books.length}
  <section class="card agent-notebooks" bind:this={shelf} data-testid="agent-notebooks">
    <h2>{labels.notebooks}</h2>
    <p class="hint">{labels.notebooksHint}</p>
    {#each books as book (book.name)}
      <details class="agent-notebook" open={opened.includes(book.name)} ontoggle={event => toggled(book.name, event.currentTarget.open)} data-notebook={book.name} data-testid="agent-notebook-{book.name}">
        <summary>
          <code>{book.name}</code>
          {#if book.about}<span class="agent-notebook-about">{book.about}</span>{/if}
          <span class="agent-notebook-size">{memorySize(book.characters)}</span>
        </summary>
        {#if texts[book.name] !== undefined}<pre data-testid="agent-notebook-text">{texts[book.name]}</pre>{/if}
      </details>
    {/each}
  </section>
{/if}

<style>
  /* A folder path is one long word: it wraps at the panel edge, whole and selectable, never cut. */
  .agent-brain-path { overflow-wrap: anywhere; user-select: text; }
  .agent-notebooks { display: flex; flex-direction: column; gap: 8px; margin-top: 16px; min-width: 0; }
  .agent-notebooks h2 { margin: 0; }
  .agent-notebooks > .hint { margin: 0 0 4px; }
  .agent-notebook { min-width: 0; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); }
  .agent-notebook summary { display: flex; align-items: baseline; gap: 8px; min-width: 0; padding: 8px 10px; cursor: pointer; font-size: var(--text-sm); }
  .agent-notebook summary code { flex: none; }
  .agent-notebook-about { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--color-muted-foreground); }
  .agent-notebook-size { flex: none; margin-left: auto; font-size: var(--text-xs); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .agent-notebook pre { max-height: 60vh; margin: 0; padding: 0 10px 10px; overflow-x: hidden; overflow-y: auto; font-size: var(--text-xs); line-height: 1.5; white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
