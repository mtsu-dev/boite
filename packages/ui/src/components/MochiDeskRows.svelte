<script lang="ts">
  import type { AgentWatch } from '@boite/contracts';
  import { minuteClock } from '../lib/clock.svelte';
  import { projectName } from '../lib/format';
  import { GroupLinks } from '../lib/group-links.svelte';
  import { hostName } from '../lib/machine-host';
  import type { RowPlace } from '../lib/row-place';
  import { fill, strings } from '../lib/strings';
  import { workspace, type Machine } from '../lib/workspace.svelte';
  import ThreadCard from './ThreadCard.svelte';

  /**
   * The threads a mochi still handles, under its card in the sidebar's Mochis category (lib/sidebar-mochis.ts
   * `deskInHand`, first launched first): a project card's rows, the project's name on the line under the title, the
   * machine's too once several are connected. They stay in their project's card as well, with the mochi's mention
   * (`DESK_UNDER_MOCHI`). A thread of another machine of the group lists once this client reaches that machine and
   * holds its row; a thread no store holds yet lists nothing.
   */
  let { machine, watches, name }: {
    /** The mochi's machine: a watch without `coreId` lives there. */
    machine: Machine;
    watches: AgentWatch[];
    /** The mochi's name, for the list's spoken name. */
    name: string;
  } = $props();
  const now = $derived(minuteClock.now);
  const home = $derived(workspace.machines.find(entry => entry.store === workspace.primary)?.id);

  const rows = $derived(watches.flatMap(watch => {
    const owner = watch.coreId === undefined ? machine : workspace.machines.find(entry => GroupLinks.coreOf(entry) === watch.coreId);
    const thread = owner?.store.threads.find(entry => entry.id === watch.threadId);
    if (!owner || !thread) return [];
    const project = thread.projectId ? owner.store.projects.find(entry => entry.id === thread.projectId) : undefined;
    const projectText = project ? projectName(project) : undefined;
    const host = hostName(owner, workspace.machines, home) ?? undefined;
    const text = [projectText, host?.text].filter((part): part is string => !!part).join(' ');
    const where: RowPlace | undefined = text ? { project: projectText, host, text } : undefined;
    return [{ key: `${owner.id}:${thread.id}`, machine: owner, project, thread, where }];
  }));
</script>

{#if rows.length}
  <div class="desk" role="group" aria-label={fill(strings.sidebar.mochis.desk, { name })} data-testid="sidebar-mochi-desk">
    {#each rows as row (row.key)}
      <ThreadCard machine={row.machine} project={row.project} thread={row.thread} {now} classic showDone where={row.where} />
    {/each}
  </div>
{/if}

<style>
  .desk { display: flex; flex-direction: column; padding-top: 2px; }
</style>
