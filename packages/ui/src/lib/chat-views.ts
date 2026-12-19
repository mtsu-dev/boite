import { LazyComponent } from './lazy-component.svelte';
import { loadCouncilSalon } from './council-entry';

export const councilSalon = new LazyComponent(loadCouncilSalon);
export const findBar = new LazyComponent(() => import('../components/FindBar.svelte'));
