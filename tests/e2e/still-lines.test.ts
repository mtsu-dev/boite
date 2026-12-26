import { afterAll, beforeAll, expect, test } from 'bun:test';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startDevUi } from './lib/ui.ts';

/**
 * What a person is told while they do nothing (their machine out of reach, a mochi's memory pass after its
 * answer) says so in the room it has: the conversation stays where it is.
 */
const id = (name: string) => `[data-testid=${name}]`;
let server: Awaited<ReturnType<typeof startDevUi>>, page: BrowserPage, port = 0;

beforeAll(async () => {
  port = await freePort();
  server = await startDevUi(port);
  page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1440, height: 900 } });
}, 60_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

const device = async (mobile: boolean) => {
  await page.send('Emulation.setDeviceMetricsOverride', { ...(mobile ? { width: 390, height: 844 } : { width: 1440, height: 900 }), deviceScaleFactor: 1, mobile });
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: mobile, maxTouchPoints: 5 });
};
const height = (selector: string) => page.evaluate<number>(`Math.round(document.querySelector('${selector}').getBoundingClientRect().height)`);
/** Where the last thing said stands, from the top of the window. */
const words = () => page.evaluate<number>(`Math.round([...document.querySelectorAll('${id('timeline')} [data-mid]')].at(-1).getBoundingClientRect().top)`);
const settled = () => page.evaluate('new Promise(done => setTimeout(() => requestAnimationFrame(() => requestAnimationFrame(done)), 250))');

test.each([['a phone', true], ['a computer', false]] as const)('a machine that goes out of reach while it works moves nothing above the composer of %s', async (_, phone) => {
  await device(phone);
  await page.navigate(`http://127.0.0.1:${port}/?fake=1&contactNotice=0&open=recent&working=2`);
  await page.waitFor(`document.querySelector('${id('composer')}')`, 60_000);
  // A conversation each: the words kept for one would take its box's button before the other is measured.
  await page.evaluate(`import('/src/lib/store.svelte.ts').then(async ({ store }) => { await store.open('t-working-${phone ? 1 : 2}'); return null; })`);
  // Words in the box take its button, so the turn's Stop goes on the line over it.
  await page.waitFor(`document.querySelector('${id('composer-stop')}')`, 15_000);
  await page.type(id('composer-input'), 'Then');
  await page.waitFor(`document.querySelector('${id('agent-dock-label')}')`, 15_000);
  await settled();
  const working = await height(id('timeline'));
  await page.evaluate(`import('/src/lib/store.svelte.ts').then(({ store }) => { store.client.drop(); return null; })`);
  await page.waitFor(`document.querySelector('${id('composer-offline')}')`, 30_000);
  await settled();
  expect(await page.evaluate<boolean>(`document.querySelector('${id('agent-dock-label')}') === null`)).toBe(true);
  expect(await height(id('timeline'))).toBe(working);
  // The button is drawn in the line's height and answers over a finger's.
  if (phone) expect(await page.evaluate<number>(`(() => {
    const button = document.querySelector('${id('thread-reconnect')}'), box = button.getBoundingClientRect(), x = box.left + box.width / 2;
    let rows = 0;
    for (let y = box.top - 20; y < box.bottom + 20; y++) if (button.contains(document.elementFromPoint(x, y))) rows++;
    return rows;
  })()`)).toBeGreaterThanOrEqual(43);
  // Back at once: the working line takes its place again, and the words stay where they are.
  const away = await words();
  await page.evaluate(`import('/src/lib/store.svelte.ts').then(async ({ store }) => { await store.client.restore(); return null; })`);
  await page.waitFor(`document.querySelector('${id('agent-dock-label')}') && !document.querySelector('${id('composer-offline')}')`, 30_000);
  await settled();
  expect(await words()).toBe(away);
}, 60_000);

test("a mochi's memory mark takes no other mark's place and moves nothing, whatever it says", async () => {
  await device(true);
  await page.navigate(`http://127.0.0.1:${port}/?fake=1&agents=1&contactNotice=0`);
  await page.waitFor(`document.querySelector('${id('mobile-list')}')`, 60_000);
  await page.evaluate(`import('/src/lib/agents.svelte.ts').then(async ({ AgentsView, openAgent }) => {
    const { store } = await import('/src/lib/store.svelte.ts');
    const view = globalThis.__view = AgentsView.of(store);
    await view.refresh();
    await openAgent(store, view.snapshot.profiles.find(one => one.name === 'Mira').id);
    return null;
  })`);
  await page.waitFor(`document.querySelector('${id('memory-pass')}')`, 15_000);
  /** The mark says \`status\`, or is not there; where the answer's buttons stand, and how tall the conversation is. */
  const says = async (status: string | null) => {
    await page.evaluate(`(() => {
      const view = globalThis.__view, first = globalThis.__first ??= view.snapshot;
      view.snapshot = { ...first, status: first.status.map(one => one.memory ? { ...one, memory: ${status === null ? 'null' : `{ ...one.memory, status: '${status}' }`} } : one) };
      return null;
    })()`);
    await settled();
    return page.evaluate<{ mark: boolean; buttons: number[]; tall: number }>(`(() => {
      const timeline = document.querySelector('${id('timeline')}'), last = [...timeline.querySelectorAll('${id('turn-summary')}')].at(-1);
      return { mark: !!last.querySelector('${id('memory-pass')}'), buttons: [...last.querySelectorAll('.tail button')].map(one => Math.round(one.getBoundingClientRect().top)), tall: timeline.scrollHeight };
    })()`);
  };
  const { mark, ...without } = await says(null);
  expect(mark).toBe(false);
  expect(without.buttons.length).toBeGreaterThan(0);
  for (const status of ['running', 'unchanged', 'done', 'error']) expect([status, await says(status)]).toEqual([status, { mark: true, ...without }]);
}, 60_000);
