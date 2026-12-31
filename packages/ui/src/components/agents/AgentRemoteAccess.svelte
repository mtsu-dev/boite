<script lang="ts">
  import { Plus } from '@lucide/svelte';
  import { tick } from 'svelte';
  import { AGENT_REMOTE_ACCESSES_MAX, AGENT_REMOTE_NAME_MAX, type AgentRemoteAccess } from '@boite/contracts';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { errorText } from '../../lib/errors';
  import { experimentOn } from '../../lib/experiments.svelte';
  import { lockedBy } from '../../lib/policy';
  import { fill, strings } from '../../lib/strings';
  import LinkNote from '../LinkNote.svelte';
  import PolicyLock from '../PolicyLock.svelte';
  import RemoteAccessCard from './RemoteAccessCard.svelte';

  /**
   * Remote access in a mochi's settings, after its triggers: the outside
   * agents that reach it over MCP, each with its address, a token shown once
   * and the webhook Boite calls them back on. Shown with the `remote-access`
   * experiment on, against a core that lists them.
   */
  let { view, agentId }: { view: AgentsView; agentId: string } = $props();
  const t = $derived(strings.agentRemote);
  const accesses = $derived(view.snapshot?.remoteAccesses?.filter(access => access.agentId === agentId) ?? []);
  const locked = $derived(lockedBy(view.store.policy, 'mochiRemoteAccess') !== null);
  const canEdit = $derived(view.store.owner && view.snapshot?.profiles.find(agent => agent.id === agentId)?.status !== 'archived');
  const full = $derived(accesses.length >= AGENT_REMOTE_ACCESSES_MAX);
  let adding = $state(false);
  let name = $state('');
  let error = $state('');
  let creating = $state(false);
  /** The token of the access just created or rotated: shown once, until hidden or the mochi changes. */
  let token = $state<{ id: string; value: string } | null>(null);
  let section = $state<HTMLElement>();
  let activeAgentId = '';
  $effect(() => {
    const id = agentId;
    if (activeAgentId && activeAgentId !== id) { adding = false; token = null; name = ''; error = ''; }
    activeAgentId = id;
  });

  async function create() {
    const value = name.trim();
    if (!value || creating) return;
    creating = true;
    error = '';
    try {
      const result = await view.save('agents.remote.save', () => ({ value: { agentId, name: value, enabled: true, notifyUrl: null, onReply: true } }));
      adding = false;
      name = '';
      if (result.token) token = { id: result.access.id, value: result.token };
      await tick();
      section?.querySelector(`[data-testid="remote-${CSS.escape(result.access.id)}"]`)?.scrollIntoView?.({ block: 'nearest' });
    } catch (failure) { error = errorText(failure); }
    finally { creating = false; }
  }

  function cancel() { adding = false; name = ''; error = ''; }
  function reveal(access: AgentRemoteAccess, value: string) { token = { id: access.id, value }; }
</script>

{#if experimentOn('remote-access') && view.snapshot?.remoteAccesses !== undefined}
  <section bind:this={section} class="agent-routines agent-remote" data-testid="agent-remote">
    <div class="agent-card-head agent-pane-head">
      <div class="remote-title">
        <h2>{t.title}<PolicyLock store={view.store} keys={['mochiRemoteAccess']} /></h2>
        <p class="hint">{t.hint}</p>
      </div>
      {#if canEdit && !adding && !full}
        <button type="button" class="small" disabled={locked} onclick={() => { adding = true; }} data-testid="remote-add"><Plus size={14} strokeWidth={1.75} />{t.add}</button>
      {/if}
    </div>
    {#each accesses as access (access.id)}
      <RemoteAccessCard {view} {access} canEdit={canEdit && !locked} token={token?.id === access.id ? token.value : null}
        ontoken={value => reveal(access, value)} ondismiss={() => { token = null; }} />
    {:else}
      {#if !adding}<p class="hint empty">{t.empty}</p>{/if}
    {/each}
    {#if full && canEdit}<p class="hint">{fill(t.full, { max: String(AGENT_REMOTE_ACCESSES_MAX) })}</p>{/if}
    {#if adding && canEdit}
      <form class="card agents-form remote-new" onsubmit={event => { event.preventDefault(); void create(); }} data-testid="remote-form">
        <label class="agent-field">{t.name}
          <!-- svelte-ignore a11y_autofocus: Add remote access asks for the name next. -->
          <input type="text" bind:value={name} required maxlength={AGENT_REMOTE_NAME_MAX} autofocus autocomplete="off" oninput={() => { error = ''; }}
            onkeydown={event => { if (event.key === 'Escape' && !event.defaultPrevented) { event.preventDefault(); event.stopPropagation(); cancel(); } }} data-testid="remote-name" />
          <span class="hint">{t.nameHint}</span>
        </label>
        <LinkNote link={view.store.link} typed={false} />
        {#if error}<p class="hint failed" role="alert" data-testid="remote-error">{error}</p>{/if}
        <div class="agent-actions">
          <button type="submit" class="primary small" disabled={creating || !name.trim() || locked || view.store.link === 'plain'} data-testid="remote-create">{t.create}</button>
          <button type="button" class="ghost small" onclick={cancel}>{strings.common.cancel}</button>
        </div>
      </form>
    {/if}
  </section>
{/if}

<style>
  .agent-remote { gap: 8px; }
  .agent-remote .agent-pane-head { margin-bottom: 0; }
  .remote-title { display: grid; gap: 4px; min-width: 0; }
  .remote-title h2 { display: flex; align-items: center; margin: 0; }
  .remote-title .hint, .empty { margin: 0; }
  .remote-new.card { margin: 0; gap: 12px; }
  .hint.failed { color: var(--color-danger); margin: 0; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .agent-remote .agent-pane-head { flex-wrap: wrap; }
    .agent-remote .agent-pane-head button, .agent-actions button { min-height: var(--control-touch); }
  }
</style>
