import { markFeature } from '@boite/contracts';
import { layout, neutral, sheet, type Palette, type SceneFactory, type SceneOptions } from './drawing';
import { BACKDROP_SCENES, scenes, type SceneId } from './scenes';
import { watchPalette } from './palette';

markFeature('boite-feature:draft-backdrop');

// Only the two small masks per scene survive closing Appearance. Red stores
// the ink weight, green the accent. Changing the accent needs no new drawing.
const masks = new Map<string, ImageData>();

function thumbnail(id: SceneId, create: SceneFactory, dark: boolean, size: HTMLCanvasElement): ImageData {
  const options: SceneOptions = { ...layout(false), dark, paper: [0, 0, 0], ink: [255, 0, 0], accent: [0, 255, 0] };
  const frame = sheet(options.w, options.h, ctx => create(options)(ctx, 0, neutral(options)));
  const tile = sheet(size.width, size.height);
  const ctx = tile.getContext('2d', { alpha: false });
  if (!ctx) throw new Error('Canvas 2D unavailable for background preview');
  ctx.imageSmoothingQuality = 'high';
  // Keep the translucent strokes of the finer line drawings legible.
  const passes = id === 'swell' ? 4 : ['silk', 'dial', 'echoes'].includes(id) ? 2 : 1;
  for (let n = 0; n < passes; n++) ctx.drawImage(frame, 0, 0, tile.width, tile.height);
  const mask = ctx.getImageData(0, 0, tile.width, tile.height);
  frame.width = tile.width = 0;
  return mask;
}

function tint(tile: HTMLCanvasElement, mask: ImageData, { paper, ink, accent }: Palette) {
  const ctx = tile.getContext('2d');
  if (!ctx) return;
  const bitmap = ctx.createImageData(mask);
  for (let j = 0; j < mask.data.length; j += 4) {
    const u = mask.data[j]! / 255, v = mask.data[j + 1]! / 255;
    for (let i = 0; i < 3; i++) bitmap.data[j + i] = (1 - u - v) * paper[i]! + u * ink[i]! + v * accent[i]!;
    bitmap.data[j + 3] = 255;
  }
  ctx.putImageData(bitmap, 0, 0);
}

/** Fetch illustrations only when the gallery comes into view. Cold tiles
 * share the work over successive frames, without starting animation loops. */
export function swatches(grid: HTMLElement) {
  if (!grid.querySelector('canvas')?.getContext('2d')) return;
  const tiles = grid.querySelectorAll('canvas');
  let generation = 0;
  let unwatch: (() => void) | undefined;

  async function show(palette: Palette) {
    const current = ++generation;
    for (const [index, id] of BACKDROP_SCENES.entries()) {
      const tile = tiles[index]!;
      const key = id + palette.dark;
      let mask = masks.get(key);
      if (!mask) {
        try {
          const { default: create } = await scenes[id]();
          await new Promise<number>(requestAnimationFrame);
          if (current !== generation) return;
          mask = thumbnail(id, create, palette.dark, tile);
          masks.set(key, mask);
        } catch {
          // A missing scene leaves its labelled button and the other tiles usable.
          if (current !== generation) return;
          continue;
        }
      }
      tint(tile, mask, palette);
    }
  }

  function hide() {
    generation++;
    unwatch?.();
    unwatch = undefined;
  }
  const observer = new IntersectionObserver(entries => {
    const entry = entries.at(-1);
    if (entry?.isIntersecting && grid.isConnected) unwatch ??= watchPalette(grid, show);
    else hide();
  });
  observer.observe(grid);
  return { destroy() { observer.disconnect(); hide(); } };
}
