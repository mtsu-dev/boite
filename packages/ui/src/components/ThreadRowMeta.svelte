<script lang="ts">
  import { Folder } from '@lucide/svelte';
  import type { AgentProfile, Project, ThreadSummary } from '@boite/contracts';
  import type { RowPlace } from '../lib/row-place';
  import MachineIcon from './MachineIcon.svelte';
  import MachinePlace from './MachinePlace.svelte';
  import ThreadBot from './ThreadBot.svelte';
  import ThreadRowDetails from './ThreadRowDetails.svelte';

  /**
   * The line under a thread row's title, in the sidebar and in a phone's lists: its mochi, its project and its machine
   * when the list says where it lives (`where`), when it comes back, "Offline", its pull request, then its branch at
   * the line's end. A branch alone opens no line: with nothing beside it the row keeps to its title, and the
   * conversation's own header names it. `named` writes the machine's name after its icon: a phone has no tooltip.
   */
  let { thread, project, bot, attention, open = false, place, where, named = false, offline, snoozed, pullRequest }: {
    thread: ThreadSummary; project: Project | undefined; bot: AgentProfile | null; attention: boolean; open?: boolean;
    place: string | null; where: RowPlace | undefined; named?: boolean;
    offline: boolean; snoozed: string | null; pullRequest: ThreadSummary['pullRequest'];
  } = $props();
</script>

<div class="metadata" class:has-bot={bot !== null} data-testid="thread-where" title={where?.text}>
  {#if bot}<ThreadBot {bot} {open} {attention} />{/if}
  {#if place}<span class="project-name" data-testid="thread-project" title={project?.path}><Folder size={12} /><span class="ui-label">{place}</span></span>{/if}
  {#if where?.host}{@const { icon, os, away, text } = where.host}{#if named}<MachinePlace host={where.host} />{:else}<span class="machine" class:away title={text} aria-label={text}><MachineIcon {icon} {os} size={12} /></span>{/if}{/if}
  <ThreadRowDetails {offline} {snoozed} {pullRequest} branch={where || pullRequest ? thread.branch : undefined} />
</div>

<style>
  .metadata { display: flex; align-items: center; gap: 12px; min-width: 0; font-weight: 400; color: var(--color-subtle); pointer-events: none; }
  .metadata :global(a) { font-weight: 500; }
  .metadata > span { display: flex; align-items: center; gap: 4px; min-width: 0; }
  .project-name > .ui-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .metadata :global(svg) { flex: none; }
  .machine.away { color: var(--color-danger); }
  .project-name { flex: 1; }
  /* Beside a branch or its machine, the project keeps its length up to half the line and the branch takes the rest. */
  .project-name:has(~ :global(:is(.machine, .machine-place, .branch))) { flex: 0 0 auto; max-width: 50%; }
  /* A machine written out keeps its name whole, and the branch is what gets cut. */
  .project-name:has(~ :global(.machine-place)) { max-width: 35%; }
  .metadata > :global(.machine-place) { flex: none; max-width: 30%; }
  .metadata > :global(.branch) { margin-left: auto; }
  .has-bot > :is(.project-name, :global(.branch)) { flex: 1 1 0; overflow: hidden; }
  .has-bot > :global(.branch) { justify-content: flex-end; }
</style>
