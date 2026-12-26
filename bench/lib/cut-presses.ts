/**
 * What a press gets 100 ms into a cut of 600 ms, which the page never told: `bench/cuts.ts --press`. Every button still
 * reads as live then, so what it does has to happen, a little later, and nothing may speak of a cut.
 */
import { join } from 'node:path';
import type { connect } from '../../packages/core/src/client.ts';
import type { BrowserPage } from '../../tests/e2e/lib/cdp.ts';
import { openSettings, toMobileList } from '../../tests/e2e/lib/mobile.ts';

const id = (name: string) => `[data-testid="${name}"]`;
/** Presses the first of these the page draws. */
const pressed = (selector: string) => `document.querySelector(${JSON.stringify(selector)}).click()`;
const drawn = (selector: string) => `!!document.querySelector(${JSON.stringify(selector)})?.checkVisibility()`;

/** The page of `bench/cuts.ts`, as this needs it. */
interface Stand {
  page: BrowserPage; way: { drop(shut?: boolean): void; open(): void };
  /** The long conversation. */
  thread: string;
  device: 'desktop' | 'phone'; tree: string;
  steady: number;
  client(): ReturnType<typeof connect>;
}

interface Ready {
  /** What is pressed, and when what it asked for is there: read in the page at each frame, or asked of the core. */
  press: string; done: string | (() => Promise<boolean>);
  /** Whether the core has it too, for a page that draws it before it is told. */
  core?(): Promise<boolean>;
  after?(): Promise<void>;
}

const row = ({ device }: Stand, thread: string) => device === 'phone' ? id(`mobile-thread-${thread}`) : `${id('thread-row')}[data-thread-id="${thread}"]`;

/** The list, and on a desktop the long conversation beside it. */
async function atList(world: Stand): Promise<void> {
  const { page, thread, device } = world;
  if (device === 'phone') { await toMobileList(page); return; }
  if (await page.evaluate<boolean>(drawn(id('settings-back')))) await page.click(id('settings-back'));
  await page.click(row(world, thread));
}

async function asOwner<T>(world: Stand, ask: (client: Awaited<ReturnType<typeof connect>>) => Promise<T>): Promise<T> {
  const client = await world.client();
  try { return await ask(client); } finally { client.close(); }
}

/** An idle conversation of one message, made elsewhere and never opened here. */
async function fresh(world: Stand, title: string, words: string): Promise<{ thread: string; after(): Promise<void> }> {
  const thread = await asOwner(world, async (client) => {
    const { projectId } = await client.call('threads.get', { threadId: world.thread, limit: 1 });
    const account = (await client.call('accounts.list', {})).find((entry) => entry.providerId === 'echo')!;
    const made = await client.call('threads.create', { projectId: projectId!, providerId: 'echo', accountId: account.id, title });
    await client.call('turns.start', { threadId: made.id, prompt: `/say ${words}` });
    return made.id;
  });
  await world.page.waitFor(`document.querySelector(${JSON.stringify(row(world, thread))})`);
  await Bun.sleep(1_000);
  return { thread, after: async () => { await asOwner(world, (client) => client.call('threads.remove', { threadId: thread })); } };
}

const archived = (world: Stand, thread: string) => asOwner(world, async (client) => (await client.call('threads.get', { threadId: thread, limit: 1 })).archived === true);

const PRESSES: Record<string, (world: Stand, run: number) => Promise<Ready>> = {
  async done(world, run) {
    await atList(world);
    const { thread, after } = await fresh(world, `Finished ${run}`, 'finished');
    const line = row(world, thread);
    return {
      press: world.device === 'phone' ? pressed(id(`mobile-swipe-archive-${thread}`))
        : `(() => { let box = document.querySelector(${JSON.stringify(line)}); while (!box.querySelector('${id('thread-done')}')) box = box.parentElement; box.querySelector('${id('thread-done')}').click(); })()`,
      done: `!document.querySelector(${JSON.stringify(line)})`, core: () => archived(world, thread), after,
    };
  },
  async restore(world, run) {
    await atList(world);
    const { thread, after } = await fresh(world, `Wanted again ${run}`, 'wanted');
    await asOwner(world, (client) => client.call('threads.archive', { threadId: thread, onlyIfIdle: true }));
    const again = `${id('done-thread')}[data-thread-id="${thread}"] ${id('done-thread-restore')}`;
    await world.page.waitFor(`document.querySelector(${JSON.stringify(again)})`);
    return { press: pressed(again), done: `!!document.querySelector(${JSON.stringify(row(world, thread))})`, core: async () => !await archived(world, thread), after };
  },
  async open(world, run) {
    await atList(world);
    const words = `never read here ${run}`;
    const { thread, after } = await fresh(world, `Unread ${run}`, words);
    return {
      press: pressed(row(world, thread)),
      done: `[...document.querySelectorAll('${id('timeline')} [data-mid]')].some(node => node.textContent.includes(${JSON.stringify(words)}) && node.checkVisibility())`,
      after: async () => { await atList(world); await after(); },
    };
  },
  async new(world) {
    await atList(world);
    const empty = `!document.querySelector('${id('timeline')} [data-mid]') && ${drawn(id('composer-input'))}`;
    if (world.device === 'desktop') return { press: pressed(id('new-thread')), done: empty };
    return {
      press: `(() => {
        document.querySelector('${id('mobile-new')}').click();
        const thread = () => { const item = document.querySelector('${id('mobile-new-thread')}'); if (item) item.click(); else requestAnimationFrame(thread); };
        thread();
      })()`,
      done: `${empty} && ${drawn(id('mobile-back'))}`,
    };
  },
  async setting(world) {
    const { page } = world, field = id('setting-tool-summaries');
    if (!await page.evaluate<boolean>(`!!document.querySelector('${field}')`)) {
      await openSettings(page);
      if (world.device === 'phone') { await page.click(`${id('mobile-settings-home')} ${id('settings-tab-general')}`); await page.click(id('mobile-settings-conversations')); }
      else await page.click(id('settings-tab-general'));
      await page.waitFor(`document.querySelector('${field}')`);
      await page.evaluate(`document.querySelector('${field}').scrollIntoView({ block: 'center' })`);
    }
    const kept = () => asOwner(world, async (client) => (await client.call('settings.get', {})).toolSummaries === true);
    const before = await kept();
    return { press: pressed(field), done: async () => await kept() !== before };
  },
  async dictation(world) {
    const { page } = world;
    await atList(world);
    if (world.device === 'phone') await page.click(row(world, world.thread));
    // Two files that are there make a voice engine that says it is ready; it is stopped before it is given a sound.
    await asOwner(world, async (client) => client.call('speech.configure', { ...await client.call('speech.config', {}), executable: process.execPath, modelPath: process.execPath }));
    await page.waitFor(`document.querySelector('${id('dictation-start')}:not([disabled])')`);
    return {
      press: pressed(id('dictation-start')), done: `document.querySelector('${id('dictation')}').dataset.phase === 'recording'`,
      after: async () => { if (await page.evaluate<boolean>(`!!document.querySelector('${id('dictation-cancel')}')`)) await page.click(id('dictation-cancel')); },
    };
  },
};

/** Notes what the page asks of its core, from before its first script: `--say` tells what a press sent, and when. */
export const LISTEN = `(() => {
  const send = WebSocket.prototype.send;
  window.__asked = [];
  WebSocket.prototype.send = function (data) {
    const method = typeof data === 'string' ? /"method":"([^"]+)"/.exec(data.slice(0, 200)) : null;
    window.__asked.push({ at: performance.now(), method: method ? method[1] : 'bytes' });
    return send.call(this, data);
  };
})();`;

/** Presses, then looks at each frame for what was asked for and for an error; `window.__press` says when each came. */
const watch = (press: string, done: string) => `(() => {
  const at = performance.now(), seen = window.__press = { at: performance.timeOrigin + at, done: null, error: null, said: null };
  const failure = () => document.querySelector('${id('error-toast')}, ${id('dictation-preview')}.error');
  const frame = () => {
    if (window.__press !== seen) return;
    const now = Math.round(performance.now() - at), wrong = failure();
    if (seen.done === null && ${done}) seen.done = now;
    if (seen.error === null && wrong) { seen.error = now; seen.said = wrong.textContent.replace(/\\s+/g, ' ').trim(); }
    requestAnimationFrame(frame);
  };
  ${press};
  requestAnimationFrame(frame);
  return seen;
})()`;

interface Seen { at: number; done: number | null; error: number | null; said: string | null }

async function once(world: Stand, name: string, run: number, shots: string, say: boolean): Promise<Seen> {
  const { page } = world;
  const { press, done, core, after } = await PRESSES[name]!(world, run);
  const shot = async (when: string) => { if (shots !== '' && run === 1) await page.screenshot(join(shots, `${world.device}-press-${name}-${world.tree}-${when}.png`)); };
  await Bun.sleep(Math.max(1_000, 11_000 - (Date.now() - world.steady)));
  world.way.drop(true);
  const back = Bun.sleep(600).then(() => world.way.open());
  await Bun.sleep(100);
  // As a finger would: a page may listen to the microphone only after a real press.
  const { result } = await page.send('Runtime.evaluate', { expression: watch(press, typeof done === 'string' ? done : 'false'), returnByValue: true, userGesture: true }) as { result: { value: Seen } };
  const { at } = result.value;
  await Bun.sleep(250);
  await shot('1-during');
  let seen: Seen, kept: number | null = null;
  do {
    await Bun.sleep(10);
    if (typeof done !== 'string' && await done()) kept ??= Math.round(Date.now() - at);
    seen = await page.evaluate<Seen>('window.__press');
  } while ((kept ?? seen.done) === null && Date.now() - at < (seen.error === null ? 4_000 : 2_000));
  await back;
  world.steady = Date.now();
  // An error may come after what was asked for.
  await Bun.sleep(800);
  seen = await page.evaluate<Seen>('window.__press');
  await shot('2-after');
  if (say) console.log(`    ${await page.evaluate<string>(`(() => { const from = window.__press.at - performance.timeOrigin; return window.__asked.filter(one => one.at >= from).map(one => Math.round(one.at - from) + ' ' + one.method).join(', '); })()`)}`);
  const came = core === undefined || await core();
  if (seen.error !== null) await page.evaluate(`document.querySelector('${id('error-toast')} button[aria-label]')?.click()`);
  await after?.();
  return { ...seen, done: came ? kept ?? seen.done : null };
}

/** Every press on every tree in turn, and the table of it. */
export async function presses(worlds: Stand[], runs: number, only: string[], shots: string, say: boolean): Promise<string[]> {
  const lines: string[] = [];
  for (const name of Object.keys(PRESSES)) {
    if (only.length > 0 && !only.includes(name)) continue;
    const rows = worlds.map(() => [] as Seen[]);
    for (let run = 1; run <= runs; run += 1) {
      for (const [index, world] of worlds.entries()) {
        const seen = await once(world, name, run, shots, say);
        rows[index]!.push(seen);
        console.log(`${world.device} ${name} ${world.tree} ${run}: ${JSON.stringify(seen)}`);
      }
    }
    for (const [index, { device, tree }] of worlds.entries()) {
      const seen = rows[index]!, times = seen.flatMap((one) => one.done ?? []).sort((a, b) => a - b);
      const said = [...new Set(seen.flatMap((one) => one.said ?? []))].join(' / ');
      lines.push(`| ${device}, ${name}, ${tree} | ${seen.filter((one) => one.error !== null).length}/${runs} | ${times.length}/${runs} | ${times.length === 0 ? '-' : `${times[Math.floor(times.length / 2)]} (${times.at(-1)})`} | ${said} |`);
    }
  }
  return lines;
}
