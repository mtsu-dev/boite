/**
 * Refresh the Appearance swatches after changing the illustrations or their
 * order. Run manually with bun tests/e2e/backdrop-previews.ts.
 */
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startDevUi } from './lib/ui';

const port = await freePort();
const server = await startDevUi(port);
let page: BrowserPage | undefined;
try {
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1` });
  const image = await page.evaluate<string>(`(async () => {
    const { scenes } = await import('/src/lib/backdrop/scenes.ts');
    const { layout, neutral, sheet } = await import('/src/lib/backdrop/drawing.ts');
    const width = 256, height = 174;
    const entries = Object.entries(scenes);
    const atlas = sheet(width * entries.length, height * 2);
    const ctx = atlas.getContext('2d');
    ctx.imageSmoothingQuality = 'high';
    // Store ink and accent weights in red and green, the remainder is paper.
    for (const [i, [id, load]] of entries.entries()) {
      const { default: create } = await load();
      for (const dark of [true, false]) {
        const opts = { ...layout(false), dark, paper: [0,0,0], ink: [255,0,0], accent: [0,255,0] };
        const frame = sheet(opts.w, opts.h, c => create(opts)(c, 0, neutral(opts)));
        const x = i * width, y = dark ? 0 : height;
        ctx.fillStyle = 'black';
        ctx.fillRect(x, y, width, height);
        // Keep fine strokes legible after downsampling.
        const passes = id === 'swell' ? 4 : ['silk', 'dial', 'echoes'].includes(id) ? 2 : 1;
        for (let n = 0; n < passes; n++) ctx.drawImage(frame, x, y, width, height);
      }
    }
    const pixels = ctx.getImageData(0, 0, atlas.width, atlas.height);
    for (let j = 0; j < pixels.data.length; j += 4) {
      pixels.data[j] = Math.round(pixels.data[j] / 8) * 8;
      pixels.data[j+1] = Math.round(pixels.data[j+1] / 8) * 8;
    }
    ctx.putImageData(pixels, 0, 0);
    return atlas.toDataURL();
  })()`, 60_000);
  if (!image.startsWith('data:image/png;base64,')) throw new Error('Missing backdrop swatches');
  await Bun.write(join(import.meta.dir, '../../packages/ui/src/lib/backdrop/previews.png'), Buffer.from(image.split(',')[1]!, 'base64'));
} finally {
  await page?.close();
  await server.close();
}
