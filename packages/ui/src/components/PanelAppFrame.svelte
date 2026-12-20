<script module lang="ts">
  import { markFeature } from '@boite/contracts';
  markFeature('boite-feature:panel-apps');
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { VIEW_SANDBOX, type PanelApp } from '@boite/contracts';
  import { viewTheme, watchViewTheme } from '../lib/inline-view';
  import { PANEL_HOST, panelDocument, snapshot } from '../lib/panel-app-document';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';

  let { app, store, threadId }: { app: PanelApp; store: Store; threadId: string } = $props();
  let mount: HTMLDivElement;
  let port = $state.raw<MessagePort>();
  let theme = $state.raw(viewTheme());
  let failed = $state(false);
  const appId = $derived(app.id);
  const publication = $derived(app.version);

  $effect(() => watchViewTheme(() => { theme = viewTheme(); }));

  // Each publication has a new browsing context and channel. State and source
  // updates travel on the same port and keep the page's transient UI alive.
  $effect(() => {
    const id = appId;
    const version = publication;
    const client = store.client;
    const thread = threadId;
    if (!client) return;
    const frame = document.createElement('iframe');
    frame.title = untrack(() => app.name);
    frame.setAttribute('sandbox', VIEW_SANDBOX);
    frame.referrerPolicy = 'no-referrer';
    frame.setAttribute('allow', "camera 'none'; microphone 'none'; geolocation 'none'; clipboard-read 'none'; clipboard-write 'none'");
    let channel: MessagePort | undefined;
    let saving = false;
    let active = true;
    let sent = false;
    const deadline = setTimeout(() => { failed = true; }, 20_000);
    function receive(event: MessageEvent) {
      if (channel || event.source !== frame.contentWindow || event.origin !== 'null' || event.ports.length !== 1) return;
      if (!sent && event.data === 'panel-host') {
        sent = true;
        event.ports[0]!.postMessage(panelDocument(app, theme));
        event.ports[0]!.close();
        return;
      }
      if (!sent || event.data !== 'panel-port') return;
      clearTimeout(deadline);
      failed = false;
      channel = event.ports[0]!;
      port = channel;
      channel.onmessage = async ({ data }) => {
        if (saving || data?.type !== 'save' || !Number.isSafeInteger(data.stateVersion) || typeof data.json !== 'string'
          || client !== store.client || id !== app.id || version !== app.version || thread !== threadId) return;
        saving = true;
        try {
          if (data.json.length > 512 * 1024) throw new RangeError();
          const saved = await client!.call('panelApps.save', {
            threadId: thread, id, version, stateVersion: data.stateVersion, state: JSON.parse(data.json),
          });
          channel?.postMessage({ type: 'saved', snapshot: snapshot(saved, theme) });
        } catch {
          channel?.postMessage({ type: 'error' });
        } finally { saving = false; }
      };
    }
    window.addEventListener('message', receive);
    mount.replaceChildren(frame);
    failed = false;
    void store.viewBlock(PANEL_HOST).then(result => {
      if (!active) return;
      if (result.ok) frame.src = result.value;
      else failed = true;
    });
    return () => {
      active = false;
      clearTimeout(deadline);
      window.removeEventListener('message', receive);
      channel?.close();
      port = undefined;
      frame.remove();
    };
  });

  $effect(() => {
    port?.postMessage({ type: 'update', snapshot: $state.snapshot(snapshot(app, theme)) });
  });
</script>

{#if failed}<p role="alert">{strings.artifacts.failed}</p>{/if}
<div class="panel-frame" bind:this={mount}></div>

<style>
  .panel-frame { flex: 1; min-height: 0; height: 100%; }
  .panel-frame :global(iframe) { display: block; width: 100%; height: 100%; border: 0; }
</style>
