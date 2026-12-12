<script lang="ts">
  import { untrack } from 'svelte';
  import { ChevronRight, Search, X } from '@lucide/svelte';
  import { count } from '../../lib/format';
  import { checkShown, checkedOn, clearShown, filterMachines, openOnStart, projectLabel, selectable, type PickerMachine } from '../../lib/agent-project-picker';
  import { fill, strings } from '../../lib/strings';

  /**
   * The projects a mochi looks after, in its settings (AgentEditor.svelte): it follows their threads, starts new ones
   * and answers for them. Folded, it shows the checked ones alone, by machine, each with a cross that takes it off,
   * and their count. "Add projects" unfolds every machine's projects under a filter: a row per machine, saying how
   * many of its projects are checked, open when it holds a checked one (all of them while none is checked, as for a
   * new mochi, which starts unfolded), with "Select all" and "None" for the boxes the filter shows
   * (lib/agent-project-picker.ts). The boxes and what they save are the editor's `projectIds`: a box says so by its
   * own change event, a cross, Select all and None through `onchange`. Folding, the rows and the filter are no edit:
   * their keys stay out of the form's autosave.
   */
  let { machines, projectIds = $bindable(), onchange }: { machines: PickerMachine[]; projectIds: string[]; onchange: () => void } = $props();
  const labels = $derived(strings.agents);
  const listId = $props.id();
  let query = $state('');
  let expanded = $state(untrack(() => projectIds.length === 0));
  /** The machines whose rows are open, set each time the list unfolds. */
  let opened = $state<string[]>(untrack(() => openOnStart(machines, projectIds)));
  const shown = $derived(filterMachines(machines, query));
  const filtering = $derived(query.trim() !== '');
  const any = $derived(machines.some(machine => machine.projects.length > 0));
  const several = $derived(machines.length > 1);
  const picked = $derived(checkedOn(machines, projectIds));
  const total = $derived(projectIds.length === 1 ? labels.projectsCheckedOne : fill(labels.projectsCheckedMany, { count: count(projectIds.length) }));

  function toggle(id: string) {
    projectIds = projectIds.includes(id) ? projectIds.filter(value => value !== id) : [...projectIds, id];
  }
  function remove(id: string) {
    projectIds = projectIds.filter(value => value !== id);
    onchange();
  }
  function unfold() {
    expanded = !expanded;
    if (expanded) opened = openOnStart(machines, projectIds);
    else query = '';
  }
  /** A machine's row: always open alone or under a filter, else as the owner left it. */
  const rowOpen = (id: string) => !several || filtering || opened.includes(id);
  function toggleRow(id: string) {
    opened = opened.includes(id) ? opened.filter(value => value !== id) : [...opened, id];
  }
  const stop = (event: Event) => event.stopPropagation();
</script>

<fieldset class="agent-field" data-testid="agent-projects">
  <legend>{labels.projects}</legend>
  {#if any}
    {#if picked.length}
      <div class="agent-project-picked" data-testid="agent-projects-picked">
        {#each picked as entry (entry.machine.id)}
          <div class="agent-project-group" data-testid="agent-projects-picked-{entry.machine.id}">
            {#if several}<span class="agent-project-group-name ui-label">{entry.machine.name}</span>{/if}
            {#each entry.projects as project (project.id)}
              {@const label = projectLabel(project)}
              <span class="agent-project-chip" title={project.path} data-testid="agent-project-chip-{project.id}">
                <span class="agent-project-chip-name ui-label">{label}</span>
                <button type="button" class="ghost icon" aria-label={fill(labels.projectsRemove, { name: label })} title={fill(labels.projectsRemove, { name: label })} onclick={() => remove(project.id)} data-testid="agent-project-remove-{project.id}"><X size={12} strokeWidth={2} aria-hidden="true" /></button>
              </span>
            {/each}
          </div>
        {/each}
      </div>
    {/if}
    <div class="agent-project-bar">
      <button type="button" class="small" aria-expanded={expanded} aria-controls={listId} onclick={unfold} data-testid="agent-projects-toggle">{expanded ? labels.projectsClose : labels.projectsAdd}</button>
      <span class="agent-project-total ui-label" data-testid="agent-projects-checked" data-count={projectIds.length}>{total}</span>
    </div>
  {/if}
  {#if expanded || !any}
    <div class="agent-project-list" id={listId}>
      {#if any}
        <label class="agent-project-filter">
          <Search size={14} aria-hidden="true" />
          <input type="search" bind:value={query} placeholder={labels.projectsFilter} aria-label={labels.projectsFilter} data-testid="agent-projects-filter" oninput={stop} onchange={stop} />
        </label>
      {/if}
      {#each shown as machine (machine.id)}
        {@const checked = machine.projects.filter(project => projectIds.includes(project.id)).length}
        {@const open = rowOpen(machine.id)}
        {@const canAdd = machine.shown.some(project => !projectIds.includes(project.id) && selectable(machine, projectIds, project.id))}
        {@const canClear = machine.shown.some(project => projectIds.includes(project.id))}
        <fieldset class="agent-project-machine" aria-label={machine.name} data-testid="agent-project-machine-{machine.id}">
          {#if machine.projects.length || several}
            <div class="agent-project-head">
              {#if several && !filtering}
                <button type="button" class="ghost small agent-project-row" aria-expanded={open} onclick={() => toggleRow(machine.id)} data-testid="agent-project-open-{machine.id}"><ChevronRight size={14} strokeWidth={1.75} aria-hidden="true" /><span class="agent-project-name ui-label">{machine.name}</span></button>
              {:else if several}<span class="agent-project-name ui-label">{machine.name}</span>{/if}
              {#if machine.projects.length}
                <span class="agent-project-count ui-label" data-testid="agent-project-count-{machine.id}" aria-label={fill(labels.projectsCountLabel, { checked: count(checked), total: count(machine.projects.length) })}>{fill(labels.projectsCount, { checked: count(checked), total: count(machine.projects.length) })}</span>
              {/if}
              {#if open && machine.shown.length}
                <span class="agent-project-actions">
                  <button type="button" class="ghost small" disabled={!canAdd} aria-label={fill(labels.projectsAllOn, { machine: machine.name })} data-testid="agent-project-all-{machine.id}"
                    onclick={() => { projectIds = checkShown(projectIds, machine, machine.shown); onchange(); }}>{labels.projectsAll}</button>
                  <button type="button" class="ghost small" disabled={!canClear} aria-label={fill(labels.projectsNoneOn, { machine: machine.name })} data-testid="agent-project-none-{machine.id}"
                    onclick={() => { projectIds = clearShown(projectIds, machine.shown); onchange(); }}>{labels.projectsNone}</button>
                </span>
              {/if}
            </div>
          {/if}
          {#if machine.reason}<p class="hint">{machine.reason}</p>{/if}
          {#if open}
            {#if machine.shown.length}
              <div class="agent-checks">
                {#each machine.shown as project (project.id)}
                  <label class="agent-chip-check" title={project.path}><input type="checkbox" checked={projectIds.includes(project.id)} disabled={!selectable(machine, projectIds, project.id)} onchange={() => toggle(project.id)} data-testid="agent-project-{project.id}" /><span class="ui-label">{projectLabel(project)}</span></label>
                {/each}
              </div>
            {:else if !machine.reason && !machine.projects.length}<p class="hint">{labels.noProjects}</p>{/if}
          {/if}
        </fieldset>
      {/each}
      {#if any && !shown.length}<p class="hint" data-testid="agent-projects-none">{labels.projectsNoMatch}</p>{/if}
    </div>
  {/if}
  {#if any}<p class="hint agent-projects-hint">{labels.projectsHint}</p>{/if}
</fieldset>

<style>
  .agent-project-picked { display: flex; flex-direction: column; gap: 6px; margin-bottom: 10px; min-width: 0; }
  .agent-project-group { display: flex; flex-wrap: wrap; align-items: center; gap: 4px; min-width: 0; }
  .agent-project-group-name { margin-right: 4px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .agent-project-chip { display: inline-flex; align-items: center; gap: 2px; max-width: 100%; min-width: 0; height: 26px; padding: 0 2px 0 10px; border: 1px solid var(--color-edge); border-radius: var(--radius-md); background: var(--color-active); font-size: var(--text-sm); font-weight: 400; }
  .agent-project-chip-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .agent-project-chip button { flex: none; width: 22px; height: 22px; min-height: 0; padding: 0; color: var(--color-muted-foreground); }
  .agent-project-chip button:hover { color: var(--color-foreground); }
  .agent-project-bar { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .agent-project-list { display: flex; flex-direction: column; margin-top: 10px; padding-top: 10px; border-top: 1px solid var(--color-border); min-width: 0; }
  .agent-project-filter { display: flex; align-items: center; gap: 6px; min-width: 0; height: var(--control); margin-bottom: 10px; padding: 0 10px; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); color: var(--color-muted-foreground); font-weight: 400; }
  .agent-project-filter:focus-within { border-color: var(--color-edge); }
  .agent-project-filter input { flex: 1; min-width: 0; height: 100%; padding: 0; border: 0; background: none; box-shadow: none; outline: none; color: var(--color-foreground); font-size: var(--text-sm); }
  .agent-project-total { flex: none; margin-left: auto; padding: 2px 8px; border-radius: var(--radius-full); background: var(--color-active); color: var(--color-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .agent-project-head { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; min-height: 28px; margin-bottom: 6px; }
  .agent-project-row { display: inline-flex; align-items: center; gap: 4px; min-width: 0; max-width: 100%; padding-left: 2px; }
  .agent-project-row :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .agent-project-row[aria-expanded='true'] :global(svg) { transform: rotate(90deg); }
  .agent-project-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--text-sm); font-weight: 500; color: var(--color-foreground); }
  .agent-project-count { flex: none; font-size: var(--text-xs); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .agent-project-actions { display: flex; gap: 2px; margin-left: auto; }
  fieldset.agent-project-machine { min-width: 0; margin: 0; padding: 0; border: 0; }
</style>
