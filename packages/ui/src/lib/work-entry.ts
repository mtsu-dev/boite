import { LazyComponent } from './lazy-component.svelte';

// Release builds drop the activity button and the panel it loads.
export const workEntry = typeof __BOITE_HAS_WORK_DETAILS__ === 'undefined' || __BOITE_HAS_WORK_DETAILS__
  ? new LazyComponent(() => import('../components/ThreadWork.svelte'))
  : null;
