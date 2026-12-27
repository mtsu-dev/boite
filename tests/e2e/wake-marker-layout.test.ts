import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startUi } from './lib/ui';

/**
 * A council's wake line in a narrow conversation: the kind, the topic, the
 * time and the salon button each keep their own place. The desktop width
 * leaves the conversation as narrow as a phone beside the sidebar, where no
 * phone media query applies.
 */
let server: { close(): Promise<void> };
let page: BrowserPage;
const topics = ['Landscape review', 'branch/remote-conversation-'.repeat(4)];

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent`, windowSize: { width: 1280, height: 900 } });
  await page.waitFor('globalThis.__boiteTest?.workspace.active.openThread');
  await page.evaluate(`(() => {
    const thread = __boiteTest.workspace.active.openThread;
    const base = thread.turns[0];
    const at = Date.now() - 600000;
    const topics = ${JSON.stringify(topics)};
    thread.status = 'idle'; thread.progress = null; thread.background = [];
    const execution = { providerId: thread.providerId, accountId: thread.accountId, model: null, effort: null, permissionMode: 'default', operation: 'delegation', automatic: true };
    thread.turns = topics.map((_, i) => ({ ...base, id: 'wake-turn-' + i, status: 'done', queuedAt: at + i * 60000, startedAt: at + i * 60000,
      finishedAt: at + i * 60000 + 900, usage: null, error: null, execution }));
    thread.messages = topics.flatMap((topic, i) => {
      const common = { threadId: thread.id, turnId: 'wake-turn-' + i, state: 'complete', createdAt: at + i * 60000 };
      return [
        { ...common, id: 'wake-' + i, role: 'system', parts: [{ type: 'text', text: 'Results of the first round.', displayText: 'Council round 1: ' + topic,
          council: { councilId: 'council_example', topic, round: 1 } }] },
        { ...common, id: 'answer-' + i, role: 'assistant', parts: [{ type: 'text', text: 'Read, the ridge stays.' }] },
      ];
    });
  })()`);
  await page.waitFor(`document.querySelectorAll('[data-testid="wake-council-open"]').length === ${topics.length}`);
}, 90_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

for (const [name, width, mobile] of [['phone', 390, true], ['narrow-desktop', 760, false]] as const) {
  test(`the delegation line keeps its topic, time and salon button apart: ${name}`, async () => {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height: 844, deviceScaleFactor: 1, mobile });
    await page.waitFor(`innerWidth === ${width}`);
    await page.settleAnimations();
    await page.screenshot(join(import.meta.dir, '.artifacts', `wake-marker-${name}.png`));
    const markers = await page.evaluate<{ column: number; topic: number; missing: string[]; overlaps: string[]; outside: string[] }[]>(`
      [...document.querySelectorAll('[data-testid="wake-marker"]')].map(marker => {
        const column = marker.getBoundingClientRect();
        // The topic runs as text after the kind, so it is measured line by line.
        const parts = ['[data-testid="wake-origin"]', '[data-testid="wake-result"]', 'time', '[data-testid="wake-council-open"]']
          .map(selector => ({ selector, box: marker.querySelector(selector)?.getBoundingClientRect(), lines: [...marker.querySelector(selector)?.getClientRects() ?? []] }));
        const drawn = parts.filter(part => part.box && part.box.width > 0);
        const apart = (a, b) => a.right <= b.left + 0.5 || b.right <= a.left + 0.5 || a.bottom <= b.top + 0.5 || b.bottom <= a.top + 0.5;
        return {
          column: column.width,
          topic: parts[1].box?.width ?? 0,
          missing: parts.filter(part => !drawn.includes(part)).map(part => part.selector),
          overlaps: drawn.flatMap((a, i) => drawn.slice(i + 1).filter(b => a.lines.some(x => b.lines.some(y => !apart(x, y)))).map(b => a.selector + ' / ' + b.selector)),
          outside: drawn.filter(part => part.box.left < column.left - 1 || part.box.right > column.right + 1).map(part => part.selector),
        };
      })`);
    expect(markers).toHaveLength(topics.length);
    for (const marker of markers) {
      expect(marker.column).toBeLessThanOrEqual(560);
      expect(marker).toMatchObject({ missing: [], overlaps: [], outside: [] });
      expect(marker.topic).toBeGreaterThan(60);
    }
  }, 30_000);
}
