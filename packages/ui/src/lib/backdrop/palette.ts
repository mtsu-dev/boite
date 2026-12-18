import { markFeature } from '@boite/contracts';
import type { Palette, Rgb } from './drawing';

markFeature('boite-feature:draft-backdrop');

function grey([r, g, b]: Rgb): Rgb {
  const value = Math.round((2 * r + 7 * g + b) / 10);
  return [value, value, value];
}

/** Let the browser resolve any theme colour (including oklch) to sRGB.
 * Only the accent keeps its hue, even when the theme tints its surfaces. */
export function watchPalette(element: Element, apply: (palette: Palette) => void): () => void {
  const sample = document.createElement('canvas');
  sample.width = sample.height = 1;
  const probe = sample.getContext('2d', { willReadFrequently: true });
  const scheme = matchMedia('(prefers-color-scheme: dark)');
  let last = '';
  function read() {
    const style = getComputedStyle(element);
    const colors = ['--color-background', '--color-foreground', '--color-accent'].map((key) => style.getPropertyValue(key).trim());
    const key = colors.join('|');
    if (key === last) return;
    last = key;
    function rgb(value: string | undefined, fallback: Rgb): Rgb {
      if (!probe || !value) return fallback;
      probe.clearRect(0, 0, 1, 1);
      probe.fillStyle = value;
      probe.fillRect(0, 0, 1, 1);
      const pixel = probe.getImageData(0, 0, 1, 1).data;
      return pixel[3] ? [pixel[0]!, pixel[1]!, pixel[2]!] : fallback;
    }
    const paper = grey(rgb(colors[0], [0, 0, 0]));
    const ink = grey(rgb(colors[1], [255, 255, 255]));
    apply({ paper, ink, dark: paper[0] < ink[0], accent: rgb(colors[2], ink) });
  }
  read();
  const observer = new MutationObserver((records) => {
    if (records.some(({ attributeName }) => attributeName !== 'data-at-rest' && attributeName !== 'data-motion')) read();
  });
  observer.observe(document.documentElement, { attributes: true });
  scheme.addEventListener('change', read);
  return () => {
    observer.disconnect();
    scheme.removeEventListener('change', read);
  };
}
