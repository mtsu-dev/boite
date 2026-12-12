<script lang="ts">
  import type { ThreadMoveMachine } from '@boite/contracts';
  import type { ProjectGroup } from '../lib/project-rows';
  import { strings } from '../lib/strings';
  import { machineMovePicker as picker } from '../lib/thread-machine-move.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import ProjectSearch from './ProjectSearch.svelte';

  const key = (target: ThreadMoveMachine) => JSON.stringify([target.coreId, target.projectId]);
  let groups = $derived.by<ProjectGroup[]>(() => {
    const request = picker.request;
    if (!request || !picker.targets.length) return [];
    return [{ id: 'machines', machine: null, rows: picker.targets.map(target => ({
      id: key(target), label: target.machine, hint: target.project, title: target.project, active: false, tile: null,
      machine: workspace.machineOf(target.coreId) ?? { id: target.coreId, label: target.machine, store: request.store },
      fields: [{ text: target.machine }, { text: target.project }],
    })) }];
  });

  function pick(id: string) {
    const target = picker.targets.find(entry => key(entry) === id);
    if (target) void picker.pick(target);
  }
</script>

<ProjectSearch popover={picker.popover} testid="move-machine"
  label={strings.threadMove.machine.menu} {groups} several={false}
  placeholder={strings.threadMove.machine.search} noMatch={strings.threadMove.machine.noMatch}
  empty={picker.error || (picker.loading ? strings.threadMove.machine.loading : strings.threadMove.machine.empty)}
  onpick={pick} onclose={refocus => picker.close(refocus)} />
