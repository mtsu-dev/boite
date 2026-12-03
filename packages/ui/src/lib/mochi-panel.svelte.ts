/**
 * The tabs of a mochi's panel (AgentDesk.svelte): Activity (what it does now
 * and the threads it follows), Screen (its browser) and Info (who it is, its
 * routines and memory). The three icons of the conversation's head
 * (AgentHeader.svelte) open the panel on their tab, or close it when that tab
 * is the one shown. The tab is the window's, kept from one mochi to the next.
 */
export type MochiTab = 'activity' | 'screen' | 'card';
export const MOCHI_TABS: readonly MochiTab[] = ['activity', 'screen', 'card'];

class MochiPanel {
  tab = $state<MochiTab>('activity');
}

export const mochiPanel = new MochiPanel();

/** What the tabs read of a Store: whether its panel is open, on which surface, and how to open or hide it. */
export interface MochiPanelStore {
  readonly panelOpen: boolean;
  readonly panel: { readonly active: { kind: string } | null; open(kind: 'desk'): unknown; hide(): void };
}

/** The panel shows the mochi's desk, on this tab. */
export function mochiTabOpen(store: MochiPanelStore, tab: MochiTab): boolean {
  return store.panelOpen && store.panel.active?.kind === 'desk' && mochiPanel.tab === tab;
}

export function toggleMochiTab(store: MochiPanelStore, tab: MochiTab): void {
  if (mochiTabOpen(store, tab)) {
    store.panel.hide();
    return;
  }
  mochiPanel.tab = tab;
  store.panel.open('desk');
}
