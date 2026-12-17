<script lang="ts">
  import type { AgentProfile } from '@boite/contracts';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { errorText } from '../../lib/errors';
  import { strings } from '../../lib/strings';

  /**
   * "May ask for access to this machine", in a mochi's settings: on, it may
   * ask from its own conversation for administrator access (HostAccessCard),
   * and each request still waits for the owner. Only the owner turns it on or
   * off; it saves at once, beside the identity form's autosave, so its events
   * stop here and that form does not save too.
   */
  let { view, agent }: { view: AgentsView; agent: AgentProfile } = $props();
  const s = $derived(strings.hostAccess);
  const owner = $derived(view.store.owner);
  const on = $derived(agent.hostAccess === true);
  let busy = $state(false);
  const stop = (event: Event) => event.stopPropagation();

  async function toggle(input: HTMLInputElement) {
    const next = input.checked;
    busy = true;
    view.error = '';
    try {
      // The newest record with only this field changed.
      await view.save('agents.profile.save', () => {
        const latest = view.snapshot?.profiles.find(p => p.id === agent.id) ?? agent;
        const { id, revision, createdAt: _created, updatedAt: _updated, builtin: _builtin, ...value } = latest;
        return { id, expectedRevision: revision, value: { ...value, hostAccess: next } };
      });
    } catch (error) {
      view.error = errorText(error);
    } finally {
      busy = false;
      // A refused save puts the switch back where the record stands.
      input.checked = on;
    }
  }
</script>

<div class="agent-field agent-host-access" oninput={stop} onchange={stop} data-testid="agent-host-access">
  <span class="text">{s.switchLabel}<small class="hint" data-testid="agent-host-access-warning">{s.switchWarning}</small></span>
  <input type="checkbox" role="switch" aria-label={s.switchLabel} checked={on} disabled={busy || !owner} onchange={event => void toggle(event.currentTarget)} data-testid="agent-host-access-switch" />
</div>

<style>
  .agent-host-access { display: flex; flex-direction: row; align-items: center; justify-content: space-between; gap: 16px; }
  .text { display: flex; flex: 1; flex-direction: column; gap: 2px; min-width: 0; }
  .text .hint { font-weight: 400; }
</style>
