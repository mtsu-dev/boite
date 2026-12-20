import { LazyComponent } from './lazy-component.svelte';

export const panelAppEntry = typeof __BOITE_HAS_PANEL_APPS__ === 'undefined' || __BOITE_HAS_PANEL_APPS__
  ? new LazyComponent(() => import('../components/PanelAppSurface.svelte'))
  : null;
