import type { AgentBrowserTab } from '@boite/contracts';
import type { Store } from './store.svelte';
import { parseUrl } from './parse-url';
import { offerSurface } from './panel-offer';
import { rightPanel } from './right-panel.svelte';
import { liveViews } from './live-view.svelte';

/**
 * The tab a question's Open brought forward, per thread key: the panel's
 * browser picks it, as a click in its strip would, so the agent working in
 * another tab meanwhile does not take the view away (`AgentBrowserSurface`).
 */
export const browserPicks = $state<Record<string, string>>({});

export function showAgentBrowser(store: Store, threadId: string): void {
  bringBrowser(store, threadId);
  uncover(store);
}

function bringBrowser(store: Store, threadId: string): void {
  const key = store.threadKey(threadId);
  liveViews.show('agent-browser', key);
  const panel = rightPanel.for(key);
  const tab = panel.surfaces.find(surface => surface.kind === 'agent-browser');
  if (tab) panel.activate(tab.id);
  else panel.open('agent-browser');
}

/** A phone's list leaves the panel under it. */
function uncover(store: Store): void {
  if (matchMedia('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)').matches) store.sidebarOpen = false;
}

/** Reports background activity. An explicit show request opens the live tab. */
export function watchAgentBrowser(store: Store, threadId: string, onlive: (live: boolean) => void = () => {}, onshow?: () => void, ontabs?: (tabs: AgentBrowserTab[]) => void): () => void {
  const client = store.client;
  if (!client) return () => {};
  let received = false, stopped = false;
  let retry: ReturnType<typeof setTimeout> | undefined;
  const off = client.on('browser.remoteChanged', (event) => {
    if (event.threadId !== threadId) return;
    received = true;
    onlive(event.live);
    ontabs?.(event.tabs);
    if (event.show && event.live) {
      if (offerSurface(rightPanel.for(store.threadKey(threadId)), () => bringBrowser(store, threadId))) return;
      uncover(store);
      onshow?.();
    }
  });
  // The subscription to a conversation just opened may still be on its way.
  const ask = (attempt: number) => {
    void client.call('browser.remoteStatus', { threadId }).then(
      ({ live, tabs }) => { if (!stopped && !received) { onlive(live); ontabs?.(tabs); } },
      () => { if (!stopped && attempt < 4) retry = setTimeout(() => ask(attempt + 1), 1000); }
    );
  };
  ask(0);
  return () => { stopped = true; clearTimeout(retry); off(); };
}

export function agentBrowserActivity(current: () => Store, onshow: () => void) {
  let live = $state(false);
  let host = $state('');
  function page(tabs: AgentBrowserTab[]) {
    const tab = tabs.find(item => item.active) ?? tabs[0];
    // Page titles, path segments and queries may contain private sign-in details.
    host = (tab && parseUrl(tab.url)?.hostname) ?? '';
  }
  const threadId = $derived(current().openThread?.id);

  $effect(() => {
    const store = current();
    void store.connection;
    live = false;
    host = '';
    if (threadId && store.client?.state === 'ready') {
      return watchAgentBrowser(store, threadId, value => { live = value; }, onshow, page);
    }
  });

  return {
    get host() { return host; },
    belongsTo(store: Store, id: string) { return current() === store && threadId === id; },
    get background() {
      if (!live) return false;
      const store = current();
      const panel = store.panel;
      return !(panel.isOpen && panel.active?.kind === 'agent-browser'
        && (store.localCore || liveViews.shown('agent-browser', store.threadKey(threadId ?? ''))));
    },
    open() {
      if (threadId) showAgentBrowser(current(), threadId);
    },
  };
}
