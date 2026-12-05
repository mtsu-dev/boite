<script lang="ts">
  import type { ProjectGroup } from '../lib/project-rows';
  import { strings } from '../lib/strings';
  import { movePicker, moveTargets, recoverTargets } from '../lib/thread-move.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import ProjectSearch from './ProjectSearch.svelte';

  /**
   * "Move to project" from a thread's menus: the project search of the draft's
   * "Change project" over the thread's machine, its own project checked. A
   * move keeps its machine, so no machine heads the rows, and nothing opens a
   * folder from here. A thread whose folder is gone opens it too (`recover`):
   * its own project is a pick then, and the shell's folder dialog a row.
   */
  const OPEN_FOLDER = 'open-folder';
  let recover = $derived(movePicker.request?.recover ?? null);
  let rows = $derived.by(() => {
    const request = movePicker.request;
    if (!request) return [];
    const owner = request.store;
    const machine = workspace.machinesOr(owner).find((m) => m.store === owner) ?? { id: 'local', label: strings.machines.local, store: owner };
    return request.recover ? recoverTargets(owner, request, machine) : moveTargets(owner, request, machine);
  });
  let groups = $derived<ProjectGroup[]>(rows.length ? [{ id: 'projects', machine: null, rows }] : []);
  let footer = $derived(recover?.openFolder ? { id: OPEN_FOLDER, label: strings.drafts.pickFolder } : undefined);

  function pick(id: string) {
    if (id === OPEN_FOLDER) return movePicker.openFolder();
    const projectId = rows.find((row) => row.id === id)?.tile?.project.id;
    if (projectId) movePicker.pick(projectId);
    else movePicker.close();
  }
</script>

<ProjectSearch
  popover={movePicker.popover}
  testid={recover ? 'folder-recovery-project' : 'move-project'}
  label={recover ? strings.folderRecovery.pickLabel : strings.threadMove.moveTo}
  {groups}
  several={false}
  empty={recover ? strings.folderRecovery.noProject : strings.threadMove.noOtherProject}
  {footer}
  onpick={pick}
  onclose={() => movePicker.close()}
/>
