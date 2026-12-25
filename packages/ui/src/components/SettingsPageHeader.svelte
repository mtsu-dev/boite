<script lang="ts">
  import { Monitor, MonitorSmartphone } from '@lucide/svelte';
  import type { Snippet } from 'svelte';
  import type { ScopeKind } from '../lib/page-scope.svelte';
  import { strings } from '../lib/strings';
  import InfoTip from './InfoTip.svelte';
  import { experimentOn } from '../lib/experiments.svelte';

  let { title, page, scope, scopeTemplate, kind, picker, heading, actions, description, mobile = false, quota = false, section = false }: {
    title: string;
    page: string;
    scope?: string | null;
    scopeTemplate?: string;
    kind?: ScopeKind | null;
    picker?: Snippet<[string]>;
    heading?: Snippet;
    actions?: Snippet;
    description?: string;
    mobile?: boolean;
    quota?: boolean;
    section?: boolean;
  } = $props();
  function infoOf(page: string): string {
    switch (page) {
      case 'keyboard': return strings.keyboard.intro;
      case 'voice': return experimentOn('raw-audio') ? strings.speech.descriptionRaw : strings.speech.description;
      case 'accounts': return strings.providerSettings.intro;
      case 'plugins': return strings.plugins.intro;
      case 'usage': return `${strings.usage.intro} ${strings.usage.note}`;
      case 'machines': return strings.machines.intro;
      case 'experiments': return strings.settings.experiments.intro;
      case 'diagnostics': return strings.diagnostics.intro;
      case 'task-manager': return strings.taskManager.scope;
      case 'worktrees': return strings.settings.worktrees.intro;
      default: return '';
    }
  }
  const info = $derived(infoOf(page));
  const picks = $derived(kind === 'machine' ? picker : undefined);
  /** The line around the machine's name, so the name never breaks at its hyphen ("bsw-" then "03"). */
  const named = $derived.by(() => {
    if (!scope || kind !== 'machine') return null;
    const [before = '', after = ''] = (scopeTemplate ?? strings.settings.scopeMachine).split('{machine}');
    if (!scope.startsWith(before) || !scope.endsWith(after) || scope.length <= before.length + after.length) return null;
    return { before, name: scope.slice(before.length, scope.length - after.length), after };
  });
</script>

<!-- On a desktop page the scope sits on the title's own line, so it stays in view with the title
     while the page scrolls (SettingsShell keeps the header pinned); the phone keeps it under the title. -->
<div class="heading" class:mobile class:quota class:limits={page === 'limits'} class:section class:title-row={!!scope && !mobile}
  data-testid={mobile ? undefined : 'settings-title-row'}>
  <svelte:element this={section ? 'h2' : 'h1'} class="ui-label-box title">
    {#if heading}{@render heading()}{:else}<span class="ui-label">{title}</span>{/if}
    {#if info && !description}<InfoTip topic={title} text={info} testid={mobile ? 'mobile-settings-info' : 'settings-info'} />{/if}
    {@render actions?.()}
  </svelte:element>
  {#if description}<p class="hint">{description}</p>{/if}
  {#if scope}
    <p class="scope page-scope" class:picks data-testid={mobile ? 'mobile-settings-page-scope' : 'settings-scope'} data-scope={kind}>
      {#if kind === 'device'}<MonitorSmartphone size={14} strokeWidth={1.75} aria-hidden="true" />
      {:else if !picks}<Monitor size={14} strokeWidth={1.75} aria-hidden="true" />{/if}
      {#if picks}{@render picks(scopeTemplate ?? strings.settings.scopeMachine)}{:else if named}<span class="ui-label">{named.before}<span class="machine-name">{named.name}</span>{named.after}</span>{:else}<span class="ui-label">{scope}</span>{/if}
    </p>
  {/if}
</div>

<style>
  .heading { display: flex; flex-direction: column; align-items: flex-start; min-width: 0; }
  .title { min-width: 0; margin: 0; color: var(--color-foreground); font-size: var(--settings-title); font-weight: 650; line-height: 1.2; letter-spacing: -0.02em; }
  .heading.title-row { flex-flow: row wrap; align-items: center; gap: var(--space-1) var(--space-3); max-width: 100%; }
  /* The scope beside the title: a quiet pill, the picker's own edge when it holds the machine picker. */
  .heading:not(.mobile) .page-scope { margin: 0; min-width: 0; padding: 2px 10px; border: 1px solid var(--color-border); border-radius: var(--radius-full); line-height: 1.4; }
  .heading:not(.mobile) .page-scope.picks { padding: 0; border-color: transparent; }
  .mobile { flex: 1; align-items: stretch; }
  .mobile .title, .section .title { font-size: var(--text-md); font-weight: 600; line-height: inherit; letter-spacing: inherit; }
  .mobile.quota { margin-right: 54px; }
  /* Limits adds the pin's square beside the refresh (LimitsPage.svelte). */
  .mobile.quota.limits { margin-right: 100px; }
  /* Short of room, the machine's pill takes the next line whole rather than squeeze the words before it. */
  .mobile .page-scope.picks { flex-wrap: wrap; }
  .mobile .page-scope { min-width: 0; margin: 2px 0 0; gap: 2px 6px; color: var(--color-subtle); line-height: 1.3; }
  .page-scope > .ui-label { min-width: 0; overflow-wrap: anywhere; }
  .machine-name { display: inline-block; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; vertical-align: bottom; }
  .page-scope > :global(svg) { flex: none; }
  .scope :global(.trigger.text) { margin: -2px 0; color: var(--color-foreground); box-shadow: inset 0 0 0 1px var(--color-edge); }
  .scope :global(.pick-name) { overflow: hidden; max-width: 28ch; text-overflow: ellipsis; white-space: nowrap; }
</style>
