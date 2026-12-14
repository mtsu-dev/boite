<script lang="ts">
  import { untrack } from 'svelte';
  import { AGENT_RIGHTS_LISTS, type AgentProfile, type AgentRights, type AgentRightsList } from '@boite/contracts';
  import { proposedRights, rightsListProblem, shownRight, storedRight, type RightsListProblem } from '../../lib/agent-rights';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { errorText } from '../../lib/errors';
  import { fill, strings } from '../../lib/strings';

  /**
   * A mochi's rights in three lists (`AgentProfile.rights`): what it does
   * alone, what it shows on a decision card and waits for, and what it never
   * does, set apart. One rule per line. Only the owner writes them: in a
   * mochi's settings each list saves when its field is left, beside the
   * identity form's autosave, whose events stop here. While a mochi is being
   * created, `draft` holds them, from the proposed lists, for the creation.
   * A mochi made before the lists keeps none until the owner starts from the
   * proposed ones. A proposed line is stored as the core writes it and shown
   * in the app's language (lib/agent-rights.ts). Lines a list cannot keep
   * are left in its field with the reason under it, and nothing saves.
   */
  let { view, agent, draft = $bindable() }: { view: AgentsView; agent: AgentProfile | null; draft?: AgentRights } = $props();
  const labels = $derived(strings.agentRights);
  const owner = $derived(view.store.owner);
  // A creation starts from the proposed lists, once: the form keeps what the owner makes of them.
  untrack(() => { if (agent === null && draft === undefined) draft = proposedRights(); });
  const rights = $derived<AgentRights | null>(agent === null ? draft ?? null : agent.rights ?? null);
  const empty = $derived(rights === null || AGENT_RIGHTS_LISTS.every((list) => rights[list].length === 0));
  let busy = $state(false);
  let problems = $state<Partial<Record<AgentRightsList, RightsListProblem>>>({});
  const shown = (list: AgentRightsList): string => (rights?.[list] ?? []).map((line) => shownRight(line, labels.proposed)).join('\n');
  const problemText = (problem: RightsListProblem): string => problem.kind === 'twice'
    ? fill(labels.problems.twice, { line: shownRight(problem.line, labels.proposed) })
    : fill(labels.problems[problem.kind], { count: String(problem.kind === 'count' ? problem.count : 0), max: String(problem.max) });

  const stop = (event: Event) => event.stopPropagation();

  /** The newest record with these lists: a field this part does not show keeps what it holds. */
  async function save(next: AgentRights | null): Promise<boolean> {
    if (agent === null) { draft = next ?? { alone: [], ask: [], never: [] }; return true; }
    const id = agent.id;
    busy = true;
    view.error = '';
    try {
      await view.save('agents.profile.save', () => {
        const latest = view.snapshot?.profiles.find((p) => p.id === id) ?? agent!;
        const { id: _id, revision, createdAt: _created, updatedAt: _updated, builtin: _builtin, ...value } = latest;
        return { id, expectedRevision: revision, value: { ...value, rights: next } };
      });
      return true;
    } catch (error) {
      view.error = errorText(error);
      return false;
    } finally { busy = false; }
  }

  async function edit(list: AgentRightsList, field: HTMLTextAreaElement): Promise<void> {
    const before = rights?.[list] ?? [];
    const lines = field.value.split('\n').map((line) => storedRight(line, labels.proposed)).filter((line) => line.length > 0);
    // The owner fixes the lines where they typed them: the field keeps them and says why.
    const problem = rightsListProblem(lines);
    if (problem) { problems = { ...problems, [list]: problem }; return; }
    if (problems[list]) { const { [list]: _fixed, ...rest } = problems; problems = rest; }
    if (lines.join('\n') === before.join('\n')) return;
    const next: AgentRights = { alone: rights?.alone ?? [], ask: rights?.ask ?? [], never: rights?.never ?? [], [list]: lines };
    const none = AGENT_RIGHTS_LISTS.every((key) => next[key].length === 0);
    // A refused save puts the field back where the record stands.
    if (!await save(none ? null : next)) field.value = shown(list);
  }
</script>

<fieldset class="agent-field agent-rights" oninput={stop} onchange={stop} data-testid="agent-rights">
  <legend>{labels.title}</legend>
  <p class="hint">{labels.hint}</p>
  {#if empty && agent !== null}
    <div class="agent-rights-empty">
      <p class="hint" data-testid="agent-rights-empty">{labels.empty}</p>
      {#if owner}<button type="button" class="small" disabled={busy} onclick={async () => { if (await save(proposedRights())) problems = {}; }} data-testid="agent-rights-propose"><span class="ui-label">{labels.propose}</span></button>{/if}
    </div>
  {/if}
  <div class="agent-rights-lists">
    {#each AGENT_RIGHTS_LISTS as list (list)}
      <label class="rulebox" class:never={list === 'never'} data-testid="agent-rights-{list}">
        <b>{labels[list]}</b>
        <textarea rows={Math.max(2, (rights?.[list].length ?? 0) + 1)} value={shown(list)} placeholder={labels.placeholder}
          readonly={!owner} disabled={busy} aria-invalid={problems[list] ? 'true' : undefined} aria-describedby={problems[list] ? `agent-rights-${list}-problem` : undefined}
          onchange={(event) => void edit(list, event.currentTarget)} data-testid="agent-rights-{list}-lines"></textarea>
        {#if problems[list]}<span class="rights-problem" id="agent-rights-{list}-problem" role="alert" data-testid="agent-rights-{list}-problem">{problemText(problems[list])}</span>{/if}
      </label>
    {/each}
  </div>
</fieldset>

<style>
  .agent-rights { min-width: 0; margin: 0; padding: 0; border: 0; }
  .agent-rights > .hint { margin: 0 0 8px; font-size: var(--text-xs); }
  .agent-rights-empty { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 8px; margin-bottom: 8px; }
  .agent-rights-empty .hint { margin: 0; font-size: var(--text-xs); }
  /* Alone and Ask side by side; Never on its own row under them, set apart. */
  .agent-rights-lists { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .rulebox {
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    padding: 8px 10px;
    display: grid;
    gap: 2px;
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }
  .rulebox b { font-size: var(--text-sm); color: var(--color-foreground); font-weight: 600; }
  .rulebox.never { grid-column: 1 / -1; margin-top: 4px; }
  .rulebox.never b { color: var(--color-danger); }
  .agent-rights .rulebox textarea {
    min-height: 0;
    padding: 2px 0;
    border: none;
    background: transparent;
    box-shadow: none;
    resize: vertical;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }
  .agent-rights .rulebox textarea:focus-visible { outline: none; color: var(--color-foreground); }
  .rulebox:focus-within { border-color: var(--color-accent); }
  .rulebox:has(.rights-problem) { border-color: var(--color-danger); }
  .rights-problem { color: var(--color-danger); font-size: var(--text-xs); }
  /* A phone: one list under the other. */
  @media (max-width: 640px) {
    .agent-rights-lists { grid-template-columns: minmax(0, 1fr); }
  }
</style>
