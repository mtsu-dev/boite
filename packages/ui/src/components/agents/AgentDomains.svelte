<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { AGENT_DOMAIN_NAME_MAX, domainFieldClash, type AgentDomain, type AgentDomains } from '@boite/contracts';
  import { domainRefusal, domainsLine, type DomainRefusal } from '../../lib/agent-domains';
  import { memorySize } from '../../lib/agent-merge-plan';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { count } from '../../lib/format';
  import { revealElement } from '../../lib/settings-flash';
  import { fill, strings } from '../../lib/strings';
  import AgentAvatar from './AgentAvatar.svelte';

  /**
   * A merged mochi's domains, under its identity (AgentEditor.svelte): a card per mochi it was made of, with what
   * its notebook says. Edit opens one card at a time, full width: its name, role and rules, which
   * `agents.domain.save` writes back to the notebook's sections, refusing rather than writing over a notebook
   * changed since the card read it. Nothing shows for a mochi that is not merged, or on a core without the list.
   * The cards' fields are no edit of the profile: their keys stay out of the form's autosave.
   */
  let { view, agentId, onlist, onnotebook }: {
    view: AgentsView;
    agentId: string;
    /** The list as read: the editor names the instructions "Common rules" once the mochi has domains. */
    onlist?: (list: AgentDomains) => void;
    /** Leads to a domain's notebook in the brain, with its parts. */
    onnotebook?: (names: string[]) => void;
  } = $props();
  const words = $derived(strings.agents.domains);
  const routines = $derived(view.snapshot?.routines ?? []);
  let list = $state<AgentDomains | null>(null);
  /** The notebook of the card open for editing. */
  let open = $state<string | null>(null);
  let draft = $state({ name: '', role: '', instructions: '', rules: '' });
  let refusal = $state<DomainRefusal | null>(null);
  let saving = $state(false);
  let root = $state<HTMLElement>();
  let nameField = $state<HTMLInputElement>();

  async function load(): Promise<void> {
    const client = view.store.client;
    if (!client || view.store.core?.features?.botDomains !== true) return;
    try {
      const next = await client.call('agents.domains.list', { agentId });
      list = next;
      onlist?.(next);
    } catch {
      // A reading aid: without it the settings read as any mochi's, and the notebooks stay in the brain.
    }
  }
  onMount(() => { void load(); });

  async function edit(domain: AgentDomain): Promise<void> {
    open = domain.notebook;
    draft = { name: domain.name, role: domain.role, instructions: domain.instructions, rules: domain.rules ?? '' };
    refusal = null;
    await tick();
    nameField?.focus();
  }

  function cancel(): void {
    open = null;
    refusal = null;
  }

  async function save(domain: AgentDomain): Promise<void> {
    if (saving || !draft.name.trim()) return;
    // A line the notebook reads as one of its headings would end the section: said here, before the core refuses it.
    for (const [field, value] of [['role', draft.role], ['instructions', draft.instructions], ['rules', domain.rules === null ? '' : draft.rules]] as const) {
      const heading = domainFieldClash(field, value);
      if (heading !== null) { refusal = { text: fill(words.refused.clash, { heading }), reload: false }; return; }
    }
    saving = true;
    refusal = null;
    try {
      const saved = await view.save('agents.domain.save', () => ({
        agentId, notebook: domain.notebook, expectedRevision: domain.revision,
        name: draft.name.trim(), role: draft.role, instructions: draft.instructions,
        ...(domain.rules === null ? {} : { rules: draft.rules }),
      }));
      if (list) list = { ...list, domains: list.domains.map(item => item.notebook === saved.notebook ? saved : item) };
      open = null;
    } catch (error) {
      refusal = domainRefusal(error, domain);
    } finally {
      saving = false;
    }
  }

  /** Reads the domains again and opens the card on what its notebook now says. */
  async function reload(): Promise<void> {
    const notebook = open;
    await load();
    const fresh = list?.domains.find(domain => domain.notebook === notebook);
    if (fresh) await edit(fresh); else cancel();
  }

  /** Its routines as the settings list them below (AgentRoutines.svelte). */
  function routinesOf(domain: AgentDomain) {
    return domain.routineIds.flatMap(id => routines.filter(routine => routine.id === id));
  }

  function routinesLine(found: number): string {
    return found === 0 ? words.routinesNone : found === 1 ? words.routinesOne : fill(words.routinesMany, { count: count(found) });
  }

  /** Scrolls to the routine's card in these settings and rings it once. */
  function showRoutine(id: string): void {
    const scope: ParentNode = root?.closest('.agent-sheet-body') ?? document;
    const target = [...scope.querySelectorAll<HTMLElement>('[data-routine]')].find(card => card.dataset.routine === id) ?? null;
    const motion: ScrollBehavior = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth';
    if (revealElement(target, true, motion)) target!.focus({ preventScroll: true });
  }

  /** Enter in a card's line saves the card, not the settings form around it. */
  function enter(event: KeyboardEvent, domain: AgentDomain): void {
    if (event.key !== 'Enter' || event.isComposing) return;
    event.preventDefault();
    void save(domain);
  }

  const stop = (event: Event) => event.stopPropagation();
</script>

{#if list && list.domains.length}
  <div class="agent-domains" bind:this={root} oninput={stop} onchange={stop} role="group" aria-label={words.heading} data-testid="agent-domains">
    <div class="agent-domains-head">
      <span class="agent-domains-title">{words.heading}</span>
      <span class="hint">{domainsLine(list)}</span>
    </div>
    <div class="agent-domain-grid">
      {#each list.domains as domain (domain.notebook)}
        {@const editing = open === domain.notebook}
        {@const own = routinesOf(domain)}
        <div class="agent-domain" class:open={editing} data-testid="agent-domain-{domain.notebook}" data-open={editing}>
          <div class="agent-domain-head">
            <AgentAvatar kind="profile" id={domain.agentId ?? domain.from} name={domain.from} avatar={domain.avatar} size={28} />
            <span class="agent-domain-who">
              <span class="agent-domain-name">{domain.name}</span>
              <span class="agent-domain-from">{fill(words.formerly, { name: domain.from })}</span>
            </span>
            {#if !editing && view.store.owner}
              <button type="button" class="ghost small" aria-label={fill(words.editLabel, { name: domain.name })} onclick={() => void edit(domain)} data-testid="agent-domain-edit">{words.edit}</button>
            {/if}
          </div>
          {#if editing}
            <label class="agent-field">{words.name}<input bind:this={nameField} bind:value={draft.name} required maxlength={AGENT_DOMAIN_NAME_MAX} onkeydown={event => enter(event, domain)} data-testid="agent-domain-name" /></label>
            <label class="agent-field">{words.role}
              {#if domain.role.includes('\n')}<textarea rows="2" bind:value={draft.role} data-testid="agent-domain-role"></textarea>
              {:else}<input bind:value={draft.role} onkeydown={event => enter(event, domain)} data-testid="agent-domain-role" />{/if}
            </label>
            <label class="agent-field">{words.instructions}<textarea rows="4" bind:value={draft.instructions} data-testid="agent-domain-instructions"></textarea></label>
            {#if domain.rules !== null}
              <label class="agent-field"><span>{words.rules}<small class="hint">{fill(words.rulesHint, { name: domain.from })}</small></span><textarea rows="6" bind:value={draft.rules} data-testid="agent-domain-rules"></textarea></label>
            {/if}
            <div class="agent-domain-line">
              <span class="agent-domain-label">{words.memory}</span>
              <span class="agent-domain-value">{domain.parts.length
                ? fill(words.notebookParts, { name: domain.notebook, count: count(domain.parts.length + 1), size: memorySize(domain.characters) })
                : fill(words.notebook, { name: domain.notebook, size: memorySize(domain.characters) })}</span>
              {#if onnotebook}<button type="button" class="ghost small" onclick={() => onnotebook([domain.notebook, ...domain.parts])} data-testid="agent-domain-notebook">{words.openNotebook}</button>{/if}
            </div>
            <div class="agent-domain-line">
              <span class="agent-domain-label">{words.routines}</span>
              <span class="agent-domain-chips">
                {#each own as routine (routine.id)}
                  <button type="button" class="agent-domain-chip link" aria-label={fill(words.showRoutine, { name: routine.name })} onclick={() => showRoutine(routine.id)} data-testid="agent-domain-routine">{routine.name}</button>
                {:else}<span class="hint">{words.routinesNone}</span>{/each}
              </span>
            </div>
            {#if refusal}
              <p class="agent-domain-refusal" role="alert" data-testid="agent-domain-refusal">
                <span>{refusal.text}</span>
                {#if refusal.reload}<button type="button" class="small" onclick={() => void reload()} data-testid="agent-domain-reload">{words.reload}</button>{/if}
              </p>
            {/if}
            <div class="agent-domain-actions">
              <button type="button" class="primary small" disabled={saving || !draft.name.trim()} onclick={() => void save(domain)} data-testid="agent-domain-save">{strings.common.save}</button>
              <button type="button" class="ghost small" onclick={cancel} data-testid="agent-domain-cancel">{strings.common.cancel}</button>
            </div>
          {:else}
            {#if domain.role}<p class="agent-domain-role">{domain.role}</p>{/if}
            <div class="agent-domain-chips">
              <span class="agent-domain-chip">{fill(words.memoryChip, { size: memorySize(domain.characters) })}</span>
              <span class="agent-domain-chip">{routinesLine(own.length)}</span>
              {#if domain.problem}<span class="agent-domain-chip problem" data-testid="agent-domain-problem">{words.problems[domain.problem]}</span>{/if}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  </div>
{/if}

<style>
  .agent-domains { display: flex; flex-direction: column; gap: 8px; min-width: 0; }
  .agent-domains-head { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 8px; }
  .agent-domains-title { font-size: var(--text-sm); font-weight: 500; }
  .agent-domains-head .hint { font-size: var(--text-xs); }
  .agent-domain-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 8px; }
  .agent-domain { display: grid; align-content: start; gap: 10px; min-width: 0; padding: 10px; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); }
  .agent-domain.open { grid-column: 1 / -1; border-color: var(--color-accent); }
  .agent-domain-head { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .agent-domain-head > :global(:first-child) { flex: none; }
  .agent-domain-who { flex: 1; min-width: 0; }
  .agent-domain-name, .agent-domain-from { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .agent-domain-name { font-size: var(--text-sm); font-weight: 600; }
  .agent-domain-from { font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .agent-domain-role { margin: 0; font-size: var(--text-sm); overflow-wrap: anywhere; }
  .agent-domain-chips { display: flex; flex-wrap: wrap; gap: 4px; min-width: 0; }
  .agent-domain-chip { padding: 1px 8px; border-radius: var(--radius-md); background: var(--color-active); color: var(--color-foreground); font-size: var(--text-xs); font-weight: 400; white-space: nowrap; }
  .agent-domain-chip.problem { color: var(--color-danger); }
  button.agent-domain-chip { height: auto; min-height: 0; border: 0; cursor: pointer; max-width: 100%; overflow: hidden; text-overflow: ellipsis; }
  button.agent-domain-chip:hover { color: var(--color-accent-text); }
  .agent-domain-line { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; min-width: 0; font-size: var(--text-sm); }
  .agent-domain-label { flex: none; width: 72px; font-weight: 500; }
  .agent-domain-value { min-width: 0; overflow-wrap: anywhere; color: var(--color-muted-foreground); }
  .agent-domain-refusal { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; margin: 0; font-size: var(--text-sm); color: var(--color-danger); }
  .agent-domain-actions { display: flex; flex-wrap: wrap; gap: 8px; }
</style>
