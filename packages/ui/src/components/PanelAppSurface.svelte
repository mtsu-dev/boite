<script module lang="ts">
  import { markFeature } from '@boite/contracts';
  markFeature('boite-feature:panel-apps');
</script>

<script lang="ts">
  import { ChevronDown, Pin, PinOff, Trash2 } from '@lucide/svelte';
  import { onDestroy, untrack } from 'svelte';
  import type { PanelApp, PanelSource } from '@boite/contracts';
  import { confirm } from '../lib/confirm.svelte';
  import { errorText } from '../lib/errors';
  import { panelAppsEnabled } from '../lib/panel-apps.svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import PanelAppFrame from './PanelAppFrame.svelte';
  import SurfaceHead from './SurfaceHead.svelte';

  // RightPanel keys this surface by Store, viewing conversation and app.
  let { store, id, threadId }: { store: Store; id: string; threadId: string } = $props();
  const copy = $derived(strings.rightPanel.apps);
  let app = $state.raw<PanelApp>();
  let details = $state(false);
  let busy = $state(false);
  let failure = $state('');
  let retry = $state(0);
  let disposed = false;
  onDestroy(() => { disposed = true; });

  const ownerThread = $derived(app?.threadId);
  const maintainer = $derived(ownerThread && store.rowOf(ownerThread)?.title);
  const owner = $derived(store.principal === 'owner');
  const pending = $derived(owner ? app?.sources.filter(source => !source.approved).length : 0);
  const errors = $derived(app?.sources.filter(source => source.error).length);

  const project = $derived(store.openThread?.projectId ?? undefined);

  $effect(() => {
    void retry;
    void store.returns;
    const client = store.client;
    if (!client || store.connection !== 'ready') {
      app = undefined;
      return;
    }
    const target = { threadId, id };
    let revision = 0;
    const read = async () => {
      const current = ++revision;
      try {
        const previous = untrack(() => app);
        const next = await client.call('panelApps.read', previous ? { ...target, knownVersion: previous.version } : target);
        if (revision !== current || client !== store.client) return;
        if (next.id !== id || next.projectId !== project || (!next.pinned && next.threadId !== threadId)) {
          app = undefined;
          return;
        }
        app = previous && previous.version === next.version ? { ...next, html: previous.html } : next;
        failure = '';
      } catch (error) {
        if (revision !== current || client !== store.client) return;
        app = undefined;
        failure = errorText(error, store.core?.hostname);
      }
    };
    const off = client.on('panelApps.changed', event => {
      if (event.id !== id || event.projectId !== project) return;
      if (event.change === 'remove') { ++revision; app = undefined; }
      else void read();
    });
    void read();
    return () => { ++revision; off(); };
  });

  function kind(source: PanelSource): string {
    return source.spec.kind === 'file' && !app?.projectId ? copy.ownFile : copy[source.spec.kind];
  }

  function address(source: PanelSource, ownerThread: string): string {
    const spec = source.spec;
    return spec.kind === 'file' ? spec.path : spec.kind === 'https' ? spec.url : ownerThread;
  }

  async function manage(action: 'pin' | 'remove' | 'allow' | 'revoke', source?: PanelSource): Promise<void> {
    const client = store.client;
    const selected = app;
    if (!client || !selected || busy || !owner) return;
    const target = { threadId, id };
    busy = true;
    try {
      if (action === 'remove' && !await confirm.ask({
        title: fill(copy.removeTitle, { name: selected.name }), body: copy.removeBody,
        confirmLabel: copy.remove, cancelLabel: strings.common.cancel, danger: true
      })) return;
      if (action === 'allow' && source && !await confirm.ask({
        title: fill(copy.allowTitle, { name: selected.name }),
        body: [kind(source), address(source, selected.threadId), source.id].join('\n'),
        confirmLabel: copy.allow, cancelLabel: strings.common.cancel, focusCancel: true
      })) return;
      if (disposed || store.client !== client || !owner || !panelAppsEnabled(store) || !app) return;
      // The confirmed version and source id belong to the displayed request, even if a refresh landed meanwhile.
      if (action === 'remove') await client.call('panelApps.remove', { ...target, version: selected.version });
      else if (action === 'pin') await client.call('panelApps.pin', { ...target, pinned: !selected.pinned });
      else if (source) await client.call(action === 'allow' ? 'panelApps.allow' : 'panelApps.revoke', { ...target, sourceId: source.id });
    } catch (error) {
      if (!disposed && client === store.client) store.reportError(error);
    } finally {
      busy = false;
    }
  }
</script>

{#if app}
  <SurfaceHead>
    <button type="button" class="ghost small details" aria-expanded={details} onclick={() => details = !details} data-testid="panel-app-details">
      <ChevronDown size={14} />
      <span class="ui-label">{errors ? fill(copy.errors, { count: String(errors) }) : pending ? fill(copy.pending, { count: String(pending) }) : copy.details}</span>
    </button>
    {#if app.pinned}<span class="pinned" title={copy.pinned}><Pin size={14} /></span>{/if}
  </SurfaceHead>
  {#if details}
    <section aria-label={copy.details} data-testid="panel-app-info">
      <p>{app.mission}</p>
      <div class="maintainer">
        <p class="muted">{copy.maintained}</p>
        {maintainer ?? ''} <code class="muted">{app.threadId}</code>
      </div>
      {#if owner}
        <div class="actions">
          {#if app.projectId}
            <button type="button" disabled={busy} data-testid="panel-app-pin" onclick={() => manage('pin')}>
              {#if app.pinned}<PinOff size={14} />{copy.unpin}{:else}<Pin size={14} />{copy.pin}{/if}
            </button>
          {/if}
          <button type="button" class="ghost danger" disabled={busy} data-testid="panel-app-remove" onclick={() => manage('remove')}>
            <Trash2 size={14} />{copy.remove}
          </button>
        </div>
      {/if}
      {#if app.sources.length}
        <h3 class="section-label">{copy.sources}</h3>
        {#each app.sources as source (source.id)}
          <div class="source" data-source-id={source.id} role="group" aria-label={source.id}>
            <p>{kind(source)} <code class="muted">{source.id}</code></p>
            <code dir="ltr">{address(source, app.threadId)}</code>
            {#if source.error}<p role="alert">{copy.unavailable}</p>{/if}
            {#if owner}
              <div class="actions">
                {#if !source.approved}
                  <button type="button" disabled={busy} data-testid="panel-app-allow" onclick={() => manage('allow', source)}>{copy.allow}</button>
                {/if}
                <button type="button" class="ghost" disabled={busy} data-testid="panel-app-revoke" onclick={() => manage('revoke', source)}>
                  {source.approved ? copy.revoke : copy.decline}
                </button>
              </div>
            {/if}
          </div>
        {/each}
      {/if}
    </section>
  {/if}
  {#key app.version}
    <PanelAppFrame {app} {store} {threadId} />
  {/key}
{:else if failure}
  <section role="alert">{failure}<button type="button" onclick={() => retry++}>{strings.common.retry}</button></section>
{:else}
  <p class="muted loading-notice" role="status">{strings.parts.loading}</p>
{/if}

<style>
  .details { min-width: 0; }
  .details[aria-expanded='true'] :global(svg) { transform: rotate(180deg); }
  .pinned { display: inline-flex; color: var(--color-muted-foreground); }
  section {
    flex: none;
    max-height: 60%;
    overflow: auto;
    overflow-wrap: anywhere;
    padding: var(--space-3);
    border-bottom: 1px solid var(--color-border);
    font-size: var(--text-sm);
    background: var(--color-surface);
  }
  section, .source { display: flex; flex-direction: column; align-items: flex-start; gap: var(--space-2); }
  section > * { flex: none; max-width: 100%; }
  .source { width: 100%; border-top: 1px solid var(--color-border); padding-top: var(--space-2); }
  .actions { display: flex; flex-wrap: wrap; gap: var(--space-2); }
  .muted { color: var(--color-muted-foreground); }
  [role='alert'] { color: var(--color-danger); }
  code { font: var(--text-sm) var(--font-mono); white-space: pre-wrap; }
  p, h3 { margin: 0; }
  [role='status'] { padding: var(--space-3); font-size: var(--text-sm); }
</style>
