/** The window of one machine, which shows the other one too: the pages of one core, that talk to both. */
import { existsSync } from 'node:fs';
import { userInfo } from 'node:os';
import { join } from 'node:path';
import { BrowserPage, findBrowser } from '../../tests/e2e/lib/cdp.ts';
import type { End } from './server-upgrade-neighbours.ts';
import { until } from './server-upgrade-owner.ts';
import type { Story } from './server-upgrade-story.ts';

const id = (name: string): string => `[data-testid="${name}"]`;
/** Where the captures go, when the machine has this folder. */
const CAPTURES = '/tmp/captures';
const WAIT = 40_000;

function browser(): string | undefined {
  try { return findBrowser(); } catch { return undefined; }
}

async function capture(page: BrowserPage, story: Story, name: string): Promise<void> {
  if (existsSync(CAPTURES)) await page.screenshot(join(CAPTURES, `${userInfo().username} ${story.step} ${name}.png`.replaceAll(' ', '-').replaceAll(',', '')));
}

/** A turn that a person has there by the page. */
async function turn(page: BrowserPage, thread: string, words: string): Promise<void> {
  await page.click(`${id('thread-row')}[data-thread-id="${thread}"]`);
  await page.waitFor(`document.body.innerText.includes('I paint the shed')`, WAIT);
  await page.type(id('composer-input'), words);
  await page.click(id('composer-send'));
  await page.waitFor(`document.body.innerText.split(${JSON.stringify(words)}).length > 2 && !document.querySelector('${id('composer-stop')}')`, WAIT);
}

/** The browser that the agent has on the other machine: its page is shown here, and a tap here comes there. */
async function browses(page: BrowserPage, story: Story, from: End, to: End): Promise<void> {
  const site = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response(`<title>The shed</title><body style="margin:0"><button style="width:100vw;height:100vh;font-size:60px" onclick="this.textContent='Taps: '+(this.taps=(this.taps||0)+1)">Taps: 0</button>`, { headers: { 'content-type': 'text/html' } }) });
  const threadId = to.thread, frame = `document.querySelector('${id('remote-browser-frame')}')`;
  const { tabId } = await to.client.call('browser.command', { threadId, action: { kind: 'open', url: `http://127.0.0.1:${site.port}/` } });
  try {
    await page.waitFor(`document.querySelector('${id('agent-browser-background')}')`, WAIT);
    await page.click(id('agent-browser-background'));
    const spot = `(() => {
      const frame = ${frame}, button = frame?.closest('button');
      if (!button || button.disabled || frame.width <= 100) return null;
      const rect = frame.getBoundingClientRect(), x = rect.x + rect.width / 2, y = rect.y + rect.height / 3;
      return button.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
    })()`;
    await page.waitFor(spot, WAIT);
    const at = await page.evaluate<{ x: number; y: number }>(spot);
    for (const type of ['mousePressed', 'mouseReleased'] as const) await page.send('Input.dispatchMouseEvent', { type, ...at, button: 'left', clickCount: 1 });
    await until('the tap there', 20, async () => JSON.stringify(await to.client.call('browser.command', { threadId, tabId, action: { kind: 'snapshot' } })).includes('Taps: 1'));
    await capture(page, story, `${from.name} in the browser of ${to.name}`);
  } finally {
    // It is the person's for 15 s after a tap.
    await until('the end of the tab', 30, () => to.client.call('browser.command', { threadId, tabId, action: { kind: 'close' } }));
    await site.stop(true);
  }
}

export async function looks(story: Story, from: End, to: End): Promise<void> {
  const executable = browser();
  if (!executable) return story.say('left', `the window of ${from.name}`, 'this machine has no Chrome');
  await story.check(`the window of ${from.name}`, async () => {
    const { grant } = await from.client.call('pairing.grant', { role: 'owner' });
    const page = await BrowserPage.launch({ executable, url: `${from.server.url}/?grant=${encodeURIComponent(grant)}`, windowSize: { width: 1440, height: 900 }, locale: 'en' });
    try {
      for (const { thread } of [from, to]) await page.waitFor(`document.querySelector('${id('thread-row')}[data-thread-id="${thread}"]')`, WAIT);
      for (const { thread, name } of [from, to]) {
        await turn(page, thread, `By the window, ${name}: ${story.step}`);
        await capture(page, story, `${from.name} on ${name}`);
      }
      await browses(page, story, from, to);
      await page.click(id('nav-settings'));
      await page.click(id('settings-tab-machines'));
      await page.waitFor(`document.querySelectorAll('${id('machine-card')} .status.ready').length === 2`, WAIT);
      await capture(page, story, `${from.name} machines`);
      const cards = await page.evaluate<string[]>(`[...document.querySelectorAll('${id('machine-card')}')].map(card => card.innerText.replace(/\\s+/g, ' '))`);
      return `both are in it, each had a turn by it, a tap came to the browser of ${to.name}, and its cards say:\n${cards.join('\n')}`;
    } catch (error) {
      await capture(page, story, `${from.name} failed`).catch(() => undefined);
      throw new Error(`${(error as Error).message}\nit shows: ${await page.evaluate<string>('document.body.innerText').catch(() => 'nothing')}`);
    } finally { await page.close(); }
  });
}
