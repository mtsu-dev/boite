import type { Store, Page } from './store.svelte';
import { experimentOn } from './experiments.svelte';
import { mobileOverlay } from './mobile-history';

/** Remember the page under Settings, including the project and incident the user was reading. */
export function settingsOrigin(active: () => Store, mobile: () => boolean) {
  let from = $state<Page>('chat');
  function leave() {
    const store = active();
    const target = store.incidentPage;
    if (from === 'agents') store.showAgents();
    else if (from === 'incidents' && target && experimentOn('incidents')) store.showIncidents(target.projectId, target.incidentId, target);
    else if (from === 'home') store.showHome();
    else store.showChat();
  }
  $effect.pre(() => {
    const page = active().page;
    if (page !== 'settings') from = page;
    else if (mobile()) return mobileOverlay(leave);
  });
  return { get from() { return from; }, leave };
}
