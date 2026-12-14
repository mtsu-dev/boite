import { LazyComponent } from './lazy-component.svelte';

// Release builds drop the Design canvas surface and composer pin strip.
export const designEntry = typeof __BOITE_HAS_DESIGN__ === 'undefined' || __BOITE_HAS_DESIGN__
  ? {
      DesignSurface: new LazyComponent(() => import('../components/design/DesignSurface.svelte')),
      ComposerDesignPins: new LazyComponent(() => import('../components/ComposerDesignPins.svelte')),
    }
  : null;
