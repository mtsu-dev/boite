<script lang="ts">
  import type { McpOAuthConfig } from '@boite/contracts';
  import { untrack } from 'svelte';
  import { strings } from '../lib/strings';
  import SettingSwitch from './SettingSwitch.svelte';

  /**
   * Whether an HTTP server signs in with OAuth, in the server form. A preset
   * that signs in only says what comes after saving; a custom server gets the
   * switch, and a hand-pasted Authorization header stays the way without it.
   * Turning it off and on again keeps a preset's client ID and scope.
   */
  let { oauth = $bindable(), locked = false }: { oauth?: McpOAuthConfig; locked?: boolean } = $props();
  const t = $derived(strings.mcp.signIn);
  let kept: McpOAuthConfig = untrack(() => oauth) ?? {};
</script>

{#if locked}
  {#if oauth}<p class="hint" data-testid="mcp-oauth-after-save">{t.afterSave}</p>{/if}
{:else}
  <div class="option">
    <label class="switch"><SettingSwitch checked={oauth !== undefined} onchange={event => { if (oauth) kept = oauth; oauth = event.currentTarget.checked ? kept : undefined; }} data-testid="mcp-oauth-switch" />{t.option}</label>
    <p class="hint">{t.optionHint}</p>
  </div>
{/if}

<style>
  .option { display: grid; gap: var(--space-1); }
  .switch { display: flex; align-items: center; gap: var(--space-2); font-size: var(--text-sm); font-weight: 550; color: var(--color-foreground); }
  .hint { margin: 0; color: var(--color-subtle); font-size: var(--text-sm); overflow-wrap: anywhere; }
</style>
