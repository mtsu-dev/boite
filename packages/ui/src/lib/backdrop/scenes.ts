import { markFeature } from '@boite/contracts';
import type { SceneFactory } from './drawing';

markFeature('boite-feature:draft-backdrop');

/** Picker order. A draft fetches just the one illustration it displays. */
export const scenes = {
  neon: () => import('./scenes/neon.js'),
  lake: () => import('./scenes/lake.js'),
  park: () => import('./scenes/park.js'),
  silk: () => import('./scenes/silk.js'),
  dial: () => import('./scenes/dial.js'),
  swell: () => import('./scenes/swell.js'),
  chrome: () => import('./scenes/chrome.js'),
  minidisc: () => import('./scenes/minidisc.js'),
  aqua: () => import('./scenes/aqua.js'),
  memory: () => import('./scenes/memory.js'),
  riviera: () => import('./scenes/riviera.js'),
  echoes: () => import('./scenes/echoes.js'),
} satisfies Record<string, () => Promise<{ default: SceneFactory }>>;

export type SceneId = keyof typeof scenes;
export const BACKDROP_SCENES = Object.keys(scenes) as readonly SceneId[];
