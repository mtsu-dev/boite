<script lang="ts">
  import { ChevronRight, FolderX } from '@lucide/svelte';
  import { projectName } from '../lib/format';
  import type { ProjectEntry } from '../lib/project-view.svelte';
  import { needsYou } from '../lib/status-order';
  import { strings } from '../lib/strings';
  import type { projectRollup } from '../lib/thread-state';
  import MachineIcon from './MachineIcon.svelte';
  import ProjectRollup from './ProjectRollup.svelte';
  import ProjectThreadCount from './ProjectThreadCount.svelte';
  import ProjectTile from './ProjectTile.svelte';

  /**
   * What a project card's header says, inside the button that folds it, in the sidebar and on a phone: the tile, the
   * machine once two are listed (`multi`: its own icon, its name and state in the tooltip), the project's name, the
   * fold chevron, then the folded card's total and what its threads do. The machine's name is written after the
   * project's when another machine has a project of that name, or when `named` asks: a phone has no tooltip.
   */
  let { entry, multi, homonyms, named = false, collapsed, rollup = null }: {
    entry: ProjectEntry; multi: boolean; homonyms: ReadonlySet<string>; named?: boolean; collapsed: boolean;
    rollup?: ReturnType<typeof projectRollup>;
  } = $props();
  const { machine, project } = $derived(entry);
  const owner = $derived(machine.store);
  const name = $derived(projectName(project));
</script>

<ProjectTile {project} store={owner} size={18} />
{#if multi}<span class="host" data-testid="project-host" class:away={owner.connectionShown !== 'ready'}
  title={`${machine.label} · ${strings.connection[owner.connectionShown]}`} aria-label={machine.label}><MachineIcon icon={machine.icon} os={owner.core?.os} size={14} /></span>{/if}
<span class="names">
  <span class="name project-title" class:gone={project.missing === true} title={`${name}\n${multi ? `${project.path} · ${machine.label}` : project.path}`}>{name}</span>
  {#if multi && (named || homonyms.has(name))}<span class="host-name" data-testid="project-host-name" aria-hidden="true">{machine.label}</span>{/if}
</span>
<span class="fold-caret" class:open={!collapsed} aria-hidden="true"><ChevronRight size={16} /></span>
{#if collapsed}<ProjectThreadCount {entry} />{/if}{#if project.missing === true}<span class="missing" data-testid="project-missing" title={strings.sidebar.projectMissing} aria-label={strings.sidebar.projectMissing}><FolderX size={13} aria-hidden="true" /></span>{/if}{#if rollup && !needsYou(rollup.kind) && rollup.kind !== 'done'}<ProjectRollup {rollup} />{/if}

<style>
  /* If the counters leave too little room for both names, put the machine below the project. */
  .names { display: flex; flex-wrap: wrap; align-items: center; min-width: 0; gap: 2px 8px; }
  /* Two complete lines fit the sticky header, and the padding keeps an accent and a descender inside the clip. */
  .name, .host-name { min-width: 0; padding-block: 0.15em; margin-block: -0.15em; line-height: 1.15; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* A full size step over the rows' 14 px: the card reads as a place, its rows as what is in it. */
  .name { text-align: left; font-size: var(--text-title); font-weight: var(--weight-title); letter-spacing: -0.01em; color: var(--color-foreground); }
  /* Its folder left the disk: the name steps back and a mark says why. */
  .name.gone { color: var(--color-muted-foreground); }
  .missing { display: flex; flex: none; color: var(--color-danger); }
  .fold-caret { color: var(--color-muted-foreground); }
  .host { display: flex; flex: none; color: var(--color-muted-foreground); }
  .host-name { color: var(--color-muted-foreground); font-size: var(--text-xs); font-weight: 400; }
  /* The rows under it carry no machine icon, so the header says the machine is unreachable. */
  .host.away { color: var(--color-danger); }
</style>
