<script lang="ts">
  import { ChevronRight, Globe } from '@lucide/svelte';
  import { strings } from '../lib/strings';
  let { onclick, host, agent }: { onclick: () => void; host: string; agent: string } = $props();
</script>

<div>
  <button type="button" data-testid="agent-browser-background" {onclick}>
    <Globe size={16} strokeWidth={1.75} />
    <span class="ui-label">{agent} · {host || strings.agentBrowser.background}</span>
    <span class="action">{strings.agentBrowser.openPage}</span>
    <ChevronRight size={14} />
  </button>
</div>

<style>
  div { width: min(var(--content), 100% - 40px); margin: 0 auto; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { div { width: calc(100% - 24px); } }
  @media (max-width: 400px) { div { width: calc(100% - 16px); } }
  button { display: flex; align-items: center; gap: 8px; max-width: 100%; align-self: flex-start; min-height: var(--row); margin: 4px 0; padding: 4px 8px; border-radius: var(--radius-md); background: var(--color-surface-2); color: var(--color-foreground); text-align: left; }
  button:hover { background: var(--color-active); }
  .action { color: var(--color-muted-foreground); white-space: nowrap; font-size: var(--text-sm); }
  .ui-label { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; min-width: 0; font-size: var(--text-sm); }
</style>
