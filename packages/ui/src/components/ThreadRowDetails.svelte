<script lang="ts">
  import { AlarmClock, GitBranch } from '@lucide/svelte';
  import type { ThreadSummary } from '@boite/contracts';
  import { strings } from '../lib/strings';
  import PullRequestBadge from './PullRequestBadge.svelte';

  let { offline, branch, pullRequest, snoozed = null }: {
    offline: boolean; branch?: string | null; pullRequest?: ThreadSummary['pullRequest'];
    /** A row put off until later: when it comes back, "Back tomorrow at 09:00" (lib/snooze.ts), in its branch's place. */
    snoozed?: string | null;
  } = $props();
</script>

{#if snoozed}
  <span class="snoozed" data-testid="thread-snoozed"><AlarmClock size={12} aria-hidden="true" /><span class="ui-label">{snoozed}</span></span>
{/if}{#if offline}
  <span class="offline-chip" data-testid="thread-offline">{strings.connection.offline}</span>
{/if}{#if pullRequest}
  <PullRequestBadge {pullRequest} />
{/if}{#if branch && !snoozed}
  <span class="branch" data-testid="thread-branch" title={branch}><GitBranch size={12} /><span class="ui-label">{branch}</span></span>
{/if}

<style>
  .offline-chip { flex: none; padding: 0 6px; border: 1px solid var(--color-edge); border-radius: var(--radius-sm); }
  .snoozed { display: flex; align-items: center; gap: 4px; flex: none; max-width: 100%; overflow: hidden; }
  .snoozed :global(svg) { flex: none; }
  .snoozed .ui-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .branch { display: flex; align-items: center; gap: 4px; flex: 0 1 auto; min-width: 0; padding-block: 0.3em; margin-block: -0.3em; overflow: hidden; }
  .branch :global(svg) { flex: none; }
  .branch .ui-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
