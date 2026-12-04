import { expect, test } from 'vitest';
import { mochiPanel, mochiTabOpen, toggleMochiTab, type MochiPanelStore } from './mochi-panel.svelte';

function fakeStore(): MochiPanelStore & { log: string[] } {
  const log: string[] = [];
  const store = {
    log,
    panelOpen: false,
    kind: null as string | null,
    panel: {
      get active() { return store.kind ? { kind: store.kind } : null; },
      open(kind: 'desk') { store.panelOpen = true; store.kind = kind; log.push(`open ${kind}`); },
      hide() { store.panelOpen = false; log.push('hide'); },
    },
  };
  return store as never;
}

test('a tab icon opens the panel on its tab, switches tab while open, and closes the panel when its tab is the one shown', () => {
  const store = fakeStore();
  mochiPanel.tab = 'activity';
  toggleMochiTab(store, 'card');
  expect(mochiPanel.tab).toBe('card');
  expect(mochiTabOpen(store, 'card')).toBe(true);
  expect(mochiTabOpen(store, 'activity')).toBe(false);

  toggleMochiTab(store, 'screen');
  expect(mochiPanel.tab).toBe('screen');
  expect(store.panelOpen).toBe(true);

  toggleMochiTab(store, 'screen');
  expect(store.panelOpen).toBe(false);
  expect(mochiTabOpen(store, 'screen')).toBe(false);
  expect(store.log).toEqual(['open desk', 'open desk', 'hide']);
});
