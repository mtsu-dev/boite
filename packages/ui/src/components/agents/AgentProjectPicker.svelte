<script lang="ts">
  import { Search } from '@lucide/svelte';
  import { count } from '../../lib/format';
  import { checkShown, clearShown, filterMachines, projectLabel, selectable, type PickerMachine } from '../../lib/agent-project-picker';
  import { fill, strings } from '../../lib/strings';

  /**
   * The projects a mochi looks after, in its settings (AgentEditor.svelte): it follows their threads, starts new ones
   * and answers for them. A filter over every machine's projects and the total checked head the list; each machine
   * then says how many of its projects are checked, with "Select all" and "None" for the boxes the filter shows
   * (lib/agent-project-picker.ts). The boxes and what they save are the editor's `projectIds`: a box says so by its own
   * change event, Select all and None through `onchange`. The filter is no edit: its keys stay out of the form's autosave.
   */
  let { machines, projectIds = $bindable(), onchange }: { machines: PickerMachine[]; projectIds: string[]; onchange: () => void } = $props();
  const labels = $derived(strings.agents);
  let query = $state('');
  const shown = $derived(filterMachines(machines, query));
  const any = $derived(machines.some(machine => machine.projects.length > 0));
  const several = $derived(machines.length > 1);
  const total = $derived(projectIds.length === 1 ? labels.projectsCheckedOne : fill(labels.projectsCheckedMany, { count: count(projectIds.length) }));

  function toggle(id: string) {
    projectIds = projectIds.includes(id) ? projectIds.filter(value => value !== id) : [...projectIds, id];
  }
</script>

<fieldset class="agent-field" data-testid="agent-projects">
  <legend>{labels.projects}</legend>
  {#if any}
    <div class="agent-project-bar">
      <label class="agent-project-filter">
        <Search size={14} aria-hidden="true" />
        <input type="search" bind:value={query} placeholder={labels.projectsFilter} aria-label={labels.projectsFilter} data-testid="agent-projects-filter"
          oninput={event => event.stopPropagation()} onchange={event => event.stopPropagation()} />
      </label>
      <span class="agent-project-total ui-label" data-testid="agent-projects-checked" data-count={projectIds.length}>{total}</span>
    </div>
  {/if}
  {#each shown as machine (machine.id)}
    {@const checked = machine.projects.filter(project => projectIds.includes(project.id)).length}
    {@const canAdd = machine.shown.some(project => !projectIds.includes(project.id) && selectable(machine, projectIds, project.id))}
    {@const canClear = machine.shown.some(project => projectIds.includes(project.id))}
    <fieldset class="agent-project-machine" aria-label={machine.name} data-testid="agent-project-machine-{machine.id}">
      {#if machine.projects.length}
        <div class="agent-project-head">
          {#if several}<span class="agent-project-name ui-label">{machine.name}</span>{/if}
          <span class="agent-project-count ui-label" data-testid="agent-project-count-{machine.id}" aria-label={fill(labels.projectsCountLabel, { checked: count(checked), total: count(machine.projects.length) })}>{fill(labels.projectsCount, { checked: count(checked), total: count(machine.projects.length) })}</span>
          {#if machine.shown.length}
            <span class="agent-project-actions">
              <button type="button" class="ghost small" disabled={!canAdd} aria-label={fill(labels.projectsAllOn, { machine: machine.name })} data-testid="agent-project-all-{machine.id}"
                onclick={() => { projectIds = checkShown(projectIds, machine, machine.shown); onchange(); }}>{labels.projectsAll}</button>
              <button type="button" class="ghost small" disabled={!canClear} aria-label={fill(labels.projectsNoneOn, { machine: machine.name })} data-testid="agent-project-none-{machine.id}"
                onclick={() => { projectIds = clearShown(projectIds, machine.shown); onchange(); }}>{labels.projectsNone}</button>
            </span>
          {/if}
        </div>
      {:else if several}<span class="agent-project-name ui-label">{machine.name}</span>{/if}
      {#if machine.reason}<p class="hint">{machine.reason}</p>{/if}
      {#if machine.shown.length}
        <div class="agent-checks">
          {#each machine.shown as project (project.id)}
            <label class="agent-chip-check" title={project.path}><input type="checkbox" checked={projectIds.includes(project.id)} disabled={!selectable(machine, projectIds, project.id)} onchange={() => toggle(project.id)} data-testid="agent-project-{project.id}" /><span class="ui-label">{projectLabel(project)}</span></label>
          {/each}
        </div>
      {:else if !machine.reason && !machine.projects.length}<p class="hint">{labels.noProjects}</p>{/if}
    </fieldset>
  {/each}
  {#if any && !shown.length}<p class="hint" data-testid="agent-projects-none">{labels.projectsNoMatch}</p>{/if}
  {#if any}<p class="hint agent-projects-hint">{labels.projectsHint}</p>{/if}
</fieldset>

<style>
  .agent-project-bar { display: flex; align-items: center; gap: 8px; margin-bottom: 10px; }
  .agent-project-filter { display: flex; flex: 1; align-items: center; gap: 6px; min-width: 0; height: var(--control); padding: 0 10px; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); color: var(--color-muted-foreground); font-weight: 400; }
  .agent-project-filter:focus-within { border-color: var(--color-edge); }
  .agent-project-filter input { flex: 1; min-width: 0; height: 100%; padding: 0; border: 0; background: none; box-shadow: none; outline: none; color: var(--color-foreground); font-size: var(--text-sm); }
  .agent-project-total { flex: none; padding: 2px 8px; border-radius: var(--radius-full); background: var(--color-active); color: var(--color-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .agent-project-head { display: flex; align-items: center; gap: 8px; min-height: 28px; margin-bottom: 6px; }
  .agent-project-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); font-weight: 500; color: var(--color-foreground); }
  .agent-project-count { flex: none; font-size: var(--text-xs); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .agent-project-actions { display: flex; gap: 2px; margin-left: auto; }
  fieldset.agent-project-machine { min-width: 0; margin: 0; padding: 0; border: 0; }
</style>
