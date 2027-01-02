import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startUi } from './lib/ui';

let server: { close(): Promise<void> };
let page: BrowserPage;
let url: string;
const timeline = '[data-testid=timeline]';
const jump = '[data-testid=jump-to-latest]';
const artifacts = process.env.BOITE_SCROLL_CAPTURES ?? join(import.meta.dir, '.artifacts');

async function settled() {
  await page.settleAnimations();
}

const atEnd = `(() => {
  const box = document.querySelector('${timeline}');
  return !!box && box.scrollHeight - box.clientHeight - box.scrollTop < 2;
})()`;
const noRoom = `!document.querySelector('[data-testid=prompt-room]')`;

test('reopening a changed thread reveals the first unread reply without scrolling', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 844, deviceScaleFactor: 1, mobile: false });
  await page.navigate(url);
  await page.waitFor(`document.querySelector('${timeline}')`);
  await settled();
  await page.evaluate(`window.__boiteTest.workspace.active.send('Review the layout')`);
  await page.waitFor(`window.__boiteTest.workspace.active.openThread.status === 'idle'`);
  await settled();
  await page.evaluate(`(async () => {
    const store = window.__boiteTest.workspace.active;
    await store.open('t-trace');
    store.threads = store.threads.map(t => t.id === 't-long' ? { ...t, unread: true, firstUnreadMessageId: 'update-0' } : t);
    const call = store.client.call.bind(store.client);
    store.client.call = async (method, params, options) => {
      if (method !== 'threads.get' || params.threadId !== 't-long' || !params.open) return call(method, params, options);
      const fresh = await call(method, { threadId: 't-long', open: params.open, limit: 80 }, options);
      const last = fresh.messages.at(-1);
      fresh.messages.push(...Array.from({ length: 100 }, (_, i) => ({
        ...last, id: 'update-' + i, createdAt: last.createdAt + i + 1,
        parts: [{ type: 'text', text: 'Progress report ' + i }]
      })));
      return fresh;
    };
  })()`);
  await page.click('[data-thread-id="t-long"][data-preload-thread]');
  await page.waitFor(`window.__boiteTest.workspace.active.openThread.messages.at(-1)?.id === 'update-99'`);
  await settled();
  await page.screenshot(join(artifacts, 'changed-thread.png'));
  const offset = await page.evaluate<number>(`(() => {
    const box = document.querySelector('${timeline}');
    const row = box.querySelector('[data-mid="update-0"]');
    return row ? row.getBoundingClientRect().top - box.getBoundingClientRect().top : -1;
  })()`);
  expect(Math.abs(offset - 20)).toBeLessThan(2);
  expect(page.errors()).toEqual([]);
}, 30_000);

test('sending from history follows the reply across navigation with reduced motion', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
  await page.navigate(url);
  await page.waitFor(`document.querySelector('${timeline}')`);
  await settled();
  await page.evaluate(`document.querySelector('${timeline}').scrollTop -= 1500`);
  await page.waitFor(`document.querySelector('${jump}')`);
  await page.evaluate(`window.__boiteTest.workspace.active.send('A prompt sent while reading history')`);
  await page.waitFor(`window.__boiteTest.workspace.active.openThread.status === 'idle'`);
  await settled();
  await page.screenshot(join(artifacts, 'prompt-reduced-phone.png'));
  expect(await page.evaluate(`${atEnd} && ${noRoom}`)).toBe(true);
  await page.evaluate(`window.__boiteTest.workspace.active.open('t-trace')`);
  await page.evaluate(`window.__boiteTest.workspace.active.open('t-long')`);
  await page.waitFor(atEnd);
  expect(await page.evaluate(`document.querySelector('${jump}') === null`)).toBe(true);
  await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
}, 30_000);

test('reader input stops following and input from another client preserves the reading position', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 844, deviceScaleFactor: 1, mobile: false });
  await page.navigate(url);
  await page.waitFor(`document.querySelector('${timeline}')`);
  await settled();
  // What the reader sees goes down with the wheel and by no more, whatever the rows that come in above weigh.
  const position = 300 + await page.evaluate<number>(`(async () => {
    const box = document.querySelector('${timeline}');
    const store = window.__boiteTest.workspace.active;
    box.scrollTop -= 1000;
    await store.send('A long answer [permission]');
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    globalThis.__read = [...box.querySelectorAll('[data-mid]')].find(row => row.getBoundingClientRect().top > box.getBoundingClientRect().top);
    const from = __read.getBoundingClientRect().top;
    box.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true }));
    box.scrollTop -= 300;
    return from;
  })()`);
  const away = async () => Math.abs(await page.evaluate<number>(`__read.isConnected ? __read.getBoundingClientRect().top : NaN`) - position);
  await page.waitFor(`document.querySelector('${jump}')`);
  // Wait several frames past the CSS motion duration to detect a surviving tween.
  await page.evaluate(`new Promise(resolve => { const start = performance.now(); const frame = () => performance.now() - start > 350 ? resolve() : requestAnimationFrame(frame); requestAnimationFrame(frame); })`);
  expect(await away()).toBeLessThan(2);
  await page.evaluate(`(async () => {
    const store = window.__boiteTest.workspace.active;
    await store.stop();
    await store.client.call('turns.start', { threadId: store.openThread.id, prompt: 'Input from another client [permission]' });
  })()`);
  await page.waitFor(`window.__boiteTest.workspace.active.openThread.messages.some(message => message.role === 'user' && message.parts[0].text.includes('another client'))`);
  await settled();
  expect(await away()).toBeLessThan(2);
}, 30_000);

beforeAll(async () => {
  const port = await freePort();
  server = await startUi(port);
  url = `http://127.0.0.1:${port}/?fake=1&open=recent&long=1&contactNotice=0`;
  page = await BrowserPage.launch({ url });
}, 60_000);
afterAll(async () => { await page?.close(); await server?.close(); }, 30_000);

for (const phone of [false, true]) {
  const name = phone ? 'phone' : 'desktop';
  test(`conversation, activity and composer share one horizontal center on ${name}`, async () => {
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: phone });
    try {
      for (const width of phone ? [390] : [1280, 1800]) {
        await page.send('Emulation.setDeviceMetricsOverride', { width, height: 844, deviceScaleFactor: 1, mobile: phone });
        await page.navigate(url);
        await page.waitFor(`document.querySelector('${timeline}')`);
        await page.evaluate(`window.__boiteTest.workspace.active.openThread.activity = { goal: null, loop: null, tasks: [{ id: 'layout', text: 'Verify conversation alignment', status: 'completed' }] }`);
        await page.waitFor(`document.querySelector('[data-testid=thread-activity]')`);
        for (const collapsed of phone ? [false] : [false, true]) {
          await page.evaluate(`window.__boiteTest.workspace.active.sidebarCollapsed = ${collapsed}`);
          for (const mode of ['comfortable', 'wide', 'full']) {
            await page.evaluate(`document.documentElement.dataset.chatWidth = '${mode}'`);
            await settled();
            const offsets = await page.evaluate<number[]>(`(() => {
              const chat = document.querySelector('[data-testid=chat]').getBoundingClientRect();
              const center = chat.left + chat.width / 2;
              return ['${timeline} .column', '[data-testid=thread-activity]', '[data-testid=composer]'].map(selector => {
                const box = document.querySelector(selector).getBoundingClientRect();
                return Math.abs(box.left + box.width / 2 - center);
              });
            })()`);
            if (width === (phone ? 390 : 1280) && !collapsed && mode === 'comfortable') {
              await page.screenshot(join(artifacts, `chat-centering-${name}.png`));
              console.log(`CHAT_CENTER ${name} offsets=${offsets.join(',')}`);
            }
            expect(Math.max(...offsets)).toBeLessThan(1);
            expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
          }
        }
      }
      expect(page.errors()).toEqual([]);
    } finally {
      await page.send('Emulation.setTouchEmulationEnabled', { enabled: false });
      await page.evaluate(`document.documentElement.removeAttribute('data-chat-width')`);
    }
  }, 30_000);

  test(`a follow-up during a running turn stays at the live end on ${name}`, async () => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
    await page.navigate(url);
    await page.waitFor(`document.querySelector('${timeline}')`);
    await settled();
    await page.evaluate(`window.__boiteTest.workspace.active.send('Review the layout [sleep:15000]')`);
    await page.waitFor(`window.__boiteTest.workspace.active.openThread.messages.at(-1).parts.some(p => p.type === 'thinking')`);
    await settled();
    const accepted = await page.evaluate<boolean>(`(() => {
      const store = window.__boiteTest.workspace.active, thread = store.openThread;
      return store.steer('Also check the header', thread.id, thread.turns.at(-1).id, [], []);
    })()`);
    expect(accepted).toBe(true);
    await page.waitFor(`document.querySelector('${timeline}').textContent.includes('Also check the header')`);
    await settled();
    await page.screenshot(join(artifacts, `follow-up-${name}.png`));
    const followed = await page.evaluate(`${atEnd} && ${noRoom} && !document.querySelector('${jump}')`);
    await page.evaluate('window.__boiteTest.workspace.active.stop()');
    expect(followed).toBe(true);
  }, 30_000);

  test(`a second send moves straight to the new prompt before delivery on ${name}`, async () => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
    await page.navigate(url);
    await page.waitFor(`document.querySelector('${timeline}')`);
    await settled();
    const geometry = `(() => {
      const box = document.querySelector('${timeline}');
      const row = [...box.querySelectorAll('article.user')].at(-1);
      const top = box.getBoundingClientRect().top;
      return [row.getBoundingClientRect().top - top, row.previousElementSibling.getBoundingClientRect().bottom - top];
    })()`;
    await page.evaluate(`window.__boiteTest.workspace.active.send('Review the layout')`);
    await page.waitFor(`${atEnd} && ${noRoom} && window.__boiteTest.workspace.active.openThread.status === 'idle'`);
    await settled();
    await page.type('[data-testid=composer-input]', 'Show the next change');
    const positions = await page.evaluate<number[]>(`new Promise(resolve => {
      const box = document.querySelector('${timeline}');
      const client = window.__boiteTest.workspace.active.client;
      const call = client.call.bind(client);
      const delivery = new Promise(release => window.deliver = release);
      client.call = async (method, params) => {
        if (method === 'turns.start') await delivery;
        return call(method, params);
      };
      // Rebuilding the window can move the text even when scrollTop stays still.
      const previous = [...box.querySelectorAll('article.user')].at(-1).dataset.mid;
      const offset = () => {
        const row = box.querySelector('[data-mid="' + previous + '"]');
        return row ? row.getBoundingClientRect().top - box.getBoundingClientRect().top : box.clientHeight;
      };
      const positions = [offset()], start = performance.now();
      document.querySelector('[data-testid=composer-input]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
      const frame = () => {
        positions.push(offset());
        if (performance.now() - start < 600) requestAnimationFrame(frame);
        else resolve(positions);
      };
      requestAnimationFrame(frame);
    })`);
    const pending = await page.evaluate<number[]>(geometry);
    await page.screenshot(join(artifacts, `second-send-${name}.png`));
    await page.evaluate('window.deliver()');
    await page.waitFor(`!document.querySelector('[data-mid^="local:"]') && window.__boiteTest.workspace.active.openThread.status === 'idle'`);
    await settled();
    const delivered = await page.evaluate<number[]>(geometry);
    expect(await page.evaluate(`${atEnd} && ${noRoom}`)).toBe(true);
    expect(positions.every((top, i) => !i || top <= positions[i - 1]! + 1)).toBe(true);
    expect(Math.abs(pending[0]! - 20)).toBeLessThan(2);
    // The browser snaps scrolling to whole pixels.
    expect(pending[1]).toBeLessThan(1);
    // Once work starts the previous exchange can share the screen again.
    expect(delivered[0]).toBeGreaterThan(20);
  }, 30_000);

  for (const history of ['empty', 'short', 'windowed']) {
    test(`a response follows the live end through card and viewport changes on ${name}, ${history} history`, async () => {
      await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
      await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
      await page.navigate(history === 'windowed' ? url : url.replace('&long=1', ''));
      await page.waitFor(`document.querySelector('${timeline}')`);
      if (history === 'empty') await page.evaluate(`(async () => {
        const store = window.__boiteTest.workspace.active;
        const account = store.accountsOf('echo')[0];
        await store.createThread({ projectId: store.projects[0].id, providerId: 'echo', accountId: account.id, title: 'A fresh conversation' });
      })()`);
      await settled();
      await page.type('[data-testid=composer-input]', 'Start a fresh view [permission]');
      await page.click('[data-testid=composer-send]');
      await page.waitFor(`document.querySelector('[data-testid=permission-card]') && ${atEnd} && ${noRoom}`);
      await settled();
      const lastVisible = `(() => {
        const box = document.querySelector('${timeline}');
        const row = [...box.querySelectorAll('article.message')].at(-1);
        const area = box.getBoundingClientRect();
        return row && row.getBoundingClientRect().bottom > area.top && row.getBoundingClientRect().top < area.bottom;
      })()`;
      expect(await page.evaluate(lastVisible)).toBe(true);
      // A phone has no room for the message rail.
      if (phone) expect(await page.evaluate(`document.querySelector('[data-testid=message-marker]') === null`)).toBe(true);
      else if (history !== 'empty') expect(await page.evaluate(`document.querySelector('[data-testid=message-outline]')?.dataset.activeMessage === window.__boiteTest.workspace.active.openThread.messages.findLast(message => message.role === 'user').id`)).toBe(true);
      expect(await page.evaluate(`document.querySelector('${jump}') === null`)).toBe(true);
      await page.screenshot(join(artifacts, `prompt-card-${name}-${history}.png`));

      await page.evaluate(`(() => {
        const message = window.__boiteTest.workspace.active.openThread.messages.findLast(message => message.role === 'assistant');
        message.parts = [{ type: 'text', text: 'Here is the first part of the answer.\\n\\n' }];
      })()`);
      await page.waitFor(`${atEnd} && ${lastVisible} && ${noRoom}`);
      // Resizing and collapsing the answer must leave real content above the composer.
      await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: phone ? 600 : 1300, deviceScaleFactor: 1, mobile: phone });
      await page.waitFor(`${atEnd} && ${lastVisible} && ${noRoom}`);
      await page.screenshot(join(artifacts, `prompt-resized-${name}-${history}.png`));
      await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
      await page.waitFor(`${atEnd} && ${lastVisible} && ${noRoom}`);
      await page.evaluate(`(() => {
        const message = window.__boiteTest.workspace.active.openThread.messages.findLast(message => message.role === 'assistant');
        message.parts[0].text = Array.from({length: 60}, (_, i) => 'Response paragraph ' + i + ': the answer fills the available screen.').join('\\n\\n') + '\\n\\n';
      })()`);
      await page.waitFor(`!document.querySelector('[data-testid=prompt-room]') && (() => { const box = document.querySelector('${timeline}'); return box.scrollHeight - box.clientHeight - box.scrollTop < 2; })()`).catch(async error => {
        console.error(await page.evaluate(`(() => { const box = document.querySelector('${timeline}'); return { top: box.scrollTop, height: box.clientHeight, total: box.scrollHeight, room: document.querySelector('[data-testid=prompt-room]')?.getBoundingClientRect().height, rows: [...box.querySelectorAll('[data-mid]')].map(row => ({id: row.dataset.mid, height: row.getBoundingClientRect().height})), jump: !!document.querySelector('${jump}') }; })()`));
        await page.screenshot(join(artifacts, `prompt-failure-${name}.png`));
        throw error;
      });

      // Wheel input releases following; further response growth must preserve reading.
      await page.evaluate(`(() => {
        const box = document.querySelector('${timeline}');
        box.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true }));
        box.scrollTop -= 300;
      })()`);
      await page.waitFor(`document.querySelector('${jump}')`);
      const reading = await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`);
      await page.evaluate(`window.__boiteTest.workspace.active.openThread.messages.findLast(message => message.role === 'assistant').parts[0].text += 'More response content.\\n\\n'.repeat(10)`);
      await settled();
      expect(Math.abs(await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`) - reading)).toBeLessThan(2);
      await page.click(jump);
      await page.waitFor(`!document.querySelector('${jump}') && (() => { const box = document.querySelector('${timeline}'); return box.scrollHeight - box.clientHeight - box.scrollTop < 2; })()`);
      await page.screenshot(join(artifacts, `prompt-response-${name}-${history}.png`));
      expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
      expect(page.errors()).toEqual([]);
    }, 30_000);
  }

  // The way back rests at the right of the strip above the composer (`JumpLatest.svelte`): its entrance only rises, it never slides sideways.
  test(`the return button keeps its place throughout its entrance on ${name}`, async () => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
    await page.navigate(url);
    await page.waitFor(`document.querySelector('${timeline}')`);
    await settled();
    await page.evaluate(`document.querySelector('${timeline}').scrollTop = 0`);
    await page.waitFor(`document.querySelector('${jump}')`);
    const offsets = await page.evaluate<number[]>(`(() => {
      const button = document.querySelector('${jump}');
      // Restart the real CSS entrance even if it finished during the CDP round trip; with it off, the button is where it rests.
      button.style.animation = 'none';
      const rest = button.getBoundingClientRect();
      const resting = rest.left + rest.width / 2;
      button.style.removeProperty('animation');
      const animations = button.getAnimations();
      if (animations.length === 0) throw new Error('The return button entrance animation is missing');
      animations.forEach(a => a.pause());
      return [0, 0.5, 1].map(progress => {
        animations.forEach(a => a.currentTime = Number(a.effect.getTiming().duration) * progress);
        const r = button.getBoundingClientRect();
        return Math.abs(r.left + r.width / 2 - resting);
      });
    })()`);
    await page.evaluate(`document.querySelector('${jump}').getAnimations().forEach(a => a.currentTime = Number(a.effect.getTiming().duration) / 2)`);
    await page.screenshot(join(artifacts, `jump-entrance-${name}.png`));
    expect(Math.max(...offsets)).toBeLessThan(1);
    await page.evaluate(`document.querySelector('${jump}').getAnimations().forEach(a => a.finish())`);
    await settled();
    await page.click(jump);
    await page.waitFor(`!document.querySelector('${jump}') && (() => { const t = document.querySelector('${timeline}'); return t.scrollHeight - t.clientHeight - t.scrollTop < 2; })()`);
  }, 30_000);

  test(`the return button stays above expanded activity and accepts a pointer on ${name}`, async () => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
    await page.navigate(url);
    await page.waitFor(`document.querySelector('${timeline}')`);
    await settled();
    // The activity is the composer card's head, in the flow: the timeline gives it room. It lands before the reader
    // scrolls up, since a scroll while the timeline's height still moves reads as the layout clamping a pinned list
    // (`MessageList` onscroll, `BottomEdge.relaid`).
    await page.evaluate(`(() => {
      const store = window.__boiteTest.workspace.active;
      store.openThread.activity = { goal: null, loop: null, tasks: Array.from({length: 8}, (_, i) => ({id: 'task-' + i, text: 'Inspect conversation interaction ' + i, status: i === 0 ? 'in_progress' : 'pending'})) };
    })()`);
    await page.waitFor(`document.querySelector('[data-testid=activity-tasks-toggle]')`);
    await settled();
    await page.evaluate(`new Promise((done) => {
      const box = document.querySelector('${timeline}');
      let height = -1, still = 0;
      const frame = () => { still = box.clientHeight === height ? still + 1 : 0; height = box.clientHeight; if (still >= 10) done(); else requestAnimationFrame(frame); };
      frame();
    })`);
    await page.evaluate(`document.querySelector('${timeline}').scrollTop = 0`);
    await page.waitFor(`document.querySelector('${jump}') && document.querySelector('[data-testid=activity-tasks-toggle]')`);
    await page.click('[data-testid=activity-tasks-toggle]');
    await settled();
    await page.screenshot(join(artifacts, `jump-activity-${name}.png`));
    const position = await page.evaluate<{ clear: boolean; reachable: boolean; x: number; y: number }>(`(() => {
      const button = document.querySelector('${jump}');
      const r = button.getBoundingClientRect();
      const dock = document.querySelector('[data-testid=thread-activity]').getBoundingClientRect();
      const x = r.left + r.width / 2, y = r.top + r.height / 2;
      return { clear: r.bottom <= dock.top, reachable: button.contains(document.elementFromPoint(x, y)), x, y };
    })()`);
    expect(position.clear).toBe(true);
    expect(position.reachable).toBe(true);
    // A phone draws a 40 px disc whose touch area is the platform's 44 px around it (`JumpLatest.svelte`): a finger 21.5 px
    // off its center in any direction still lands on it.
    if (phone) expect(await page.evaluate<boolean[]>(`(() => {
      const button = document.querySelector('${jump}');
      return [[0, -21.5], [0, 21.5], [-21.5, 0], [21.5, 0]].map(([dx, dy]) => button.contains(document.elementFromPoint(${position.x} + dx, ${position.y} + dy)));
    })()`)).toEqual([true, true, true, true]);
    await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', button: 'left', clickCount: 1, x: position.x, y: position.y });
    await page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', button: 'left', clickCount: 1, x: position.x, y: position.y });
    await page.waitFor(`!document.querySelector('${jump}')`);
    await settled();
    await page.screenshot(join(artifacts, `jump-latest-${name}.png`));
    expect(await page.evaluate('document.documentElement.scrollWidth <= innerWidth')).toBe(true);
  }, 30_000);
}

test('a pinned conversation follows its answer on every frame, and a wheel turned up leaves it', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 844, deviceScaleFactor: 1, mobile: false });
  await page.navigate(url.replace('&long=1', '&stream=tokens'));
  await page.waitFor('window.__boiteTest?.workspace.active.booted');
  // The recent thread already runs a turn; the trace thread is at rest and answers at once.
  await page.evaluate(`window.__boiteTest.workspace.active.open('t-trace')`);
  await page.waitFor(`document.querySelector('[data-testid=composer-input]') && document.querySelector('${timeline}') && !window.__boiteTest.workspace.active.busy`);
  await settled();
  // The fake agent reasons over the prompt, then echoes it back sixteen characters a delta.
  // A streaming answer shows whole paragraphs, so the echo is made of short ones.
  await page.evaluate(`(() => {
    const input = document.querySelector('[data-testid=composer-input]');
    input.value = 'A paragraph long enough to wrap across the conversation column, sent back word for word.\\n\\n'.repeat(96);
    input.dispatchEvent(new Event('input', { bubbles: true }));
  })()`);
  await page.click('[data-testid=composer-send]');
  await page.waitFor(`document.querySelectorAll('${timeline} .prose.live .paragraph').length >= 2`, 30_000);
  // Read after each layout, once the list's own observer has run: the distance from the bottom the frame paints.
  const gaps = await page.evaluate<number[]>(`new Promise((done) => {
    const box = document.querySelector('${timeline}');
    const gaps = [];
    const watch = new ResizeObserver(() => gaps.push(box.scrollHeight - box.clientHeight - box.scrollTop));
    watch.observe(document.querySelector('${timeline} .prose.live'));
    setTimeout(() => { watch.disconnect(); done(gaps); }, 1000);
  })`);
  expect(gaps.length).toBeGreaterThan(5);
  // Before, the list caught up ten times a second and painted the new lines below the fold in between.
  expect(Math.max(...gaps)).toBeLessThanOrEqual(1);

  // A small keyboard step leaves following too, before reaching its 80 px tolerance.
  await page.evaluate(`(() => { const box = document.querySelector('${timeline}'); box.tabIndex = -1; box.focus({ preventScroll: true }); })()`);
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'ArrowUp', code: 'ArrowUp', windowsVirtualKeyCode: 38 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'ArrowUp', code: 'ArrowUp', windowsVirtualKeyCode: 38 });
  await page.waitFor(`document.querySelector('${jump}')`);
  await page.evaluate('new Promise((done) => setTimeout(done, 300))');
  const keyed = await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`);
  await page.evaluate('new Promise((done) => setTimeout(done, 400))');
  await page.screenshot(join(import.meta.dir, '.artifacts', 'chat-scroll-keyboard.png'));
  expect(Math.abs((await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`)) - keyed)).toBeLessThanOrEqual(1);
  await page.click(jump);
  await page.waitFor(`!document.querySelector('${jump}') && (() => { const t = document.querySelector('${timeline}'); return t.scrollHeight - t.clientHeight - t.scrollTop < 2; })()`);

  const box = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${timeline}').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: -120 });
  await page.waitFor(`document.querySelector('${jump}')`);
  await page.evaluate('new Promise((done) => setTimeout(done, 300))');
  expect(await page.evaluate<boolean>(`!!document.querySelector('${timeline} .prose.live')`)).toBe(true);
  const left = await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`);
  await page.evaluate('new Promise((done) => setTimeout(done, 400))');
  // The answer keeps growing below; the text being read stays where the wheel put it.
  expect(Math.abs((await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`)) - left)).toBeLessThanOrEqual(1);

  // Wheeled back down to the bottom while the answer grows, the list takes it back without the button:
  // the stream moves the bottom between the wheel's last step and its scroll event.
  // Before, the list stayed loose a few px above a bottom that each streamed line moved, until a notch hit it exactly.
  const missed: number[] = [];
  for (let notch = 0; notch < 40 && await page.evaluate<boolean>(`!!document.querySelector('${jump}')`); notch += 1) {
    await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: 120 });
    await page.evaluate('new Promise((done) => setTimeout(done, 100))');
    const loose = await page.evaluate<number | null>(`(() => { const t = document.querySelector('${timeline}'); const gap = t.scrollHeight - t.clientHeight - t.scrollTop; return document.querySelector('${jump}') && gap < 80 ? gap : null; })()`);
    if (loose !== null) missed.push(loose);
  }
  expect(missed).toEqual([]);
  await page.waitFor(`!document.querySelector('${jump}')`, 2_000);
  expect(await page.evaluate<boolean>(`!!document.querySelector('${timeline} .prose.live')`)).toBe(true);
  const rejoined = await page.evaluate<number[]>(`new Promise((done) => {
    const box = document.querySelector('${timeline}');
    const gaps = [];
    const watch = new ResizeObserver(() => gaps.push(box.scrollHeight - box.clientHeight - box.scrollTop));
    watch.observe(document.querySelector('${timeline} .prose.live'));
    setTimeout(() => { watch.disconnect(); done(gaps); }, 500);
  })`);
  expect(rejoined.length).toBeGreaterThan(2);
  expect(Math.max(...rejoined)).toBeLessThanOrEqual(1);

  // A key that scrolls nothing, such as a copy, leaves the bottom where it is.
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Control', code: 'ControlLeft', windowsVirtualKeyCode: 17, modifiers: 2 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'c', code: 'KeyC', windowsVirtualKeyCode: 67, modifiers: 2 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'c', code: 'KeyC', windowsVirtualKeyCode: 67, modifiers: 2 });
  await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Control', code: 'ControlLeft', windowsVirtualKeyCode: 17 });
  const copied = await page.evaluate<number[]>(`new Promise((done) => {
    const box = document.querySelector('${timeline}');
    const gaps = [];
    const watch = new ResizeObserver(() => gaps.push(box.scrollHeight - box.clientHeight - box.scrollTop));
    watch.observe(document.querySelector('${timeline} .prose.live'));
    setTimeout(() => { watch.disconnect(); done(gaps); }, 400);
  })`);
  expect(copied.length).toBeGreaterThan(2);
  expect(Math.max(...copied)).toBeLessThanOrEqual(1);
  expect(await page.evaluate<boolean>(`!document.querySelector('${jump}')`)).toBe(true);

  // A busy phone delivers the passive touchstart after the scroll it started: a rise with no
  // input event yet, inside the 80 px tolerance, leaves following all the same. The finger moves
  // the painted position, and its scroll event comes in the frame that syncs the delta, before
  // any task of the stream can follow again: one task does both here. The glide down from the
  // jump above ends first; the finger arriving during it stops it through its touchstart.
  await page.evaluate('new Promise((done) => setTimeout(done, 500))');
  expect(await page.evaluate<boolean>(`!!document.querySelector('${timeline} .prose.live')`)).toBe(true);
  await page.evaluate(`(() => { const t = document.querySelector('${timeline}'); t.scrollTop -= 20; t.dispatchEvent(new Event('scroll')); })()`);
  await page.waitFor(`document.querySelector('${jump}')`);
  await page.evaluate('new Promise((done) => setTimeout(done, 300))');
  expect(await page.evaluate<boolean>(`!!document.querySelector('${timeline} .prose.live')`)).toBe(true);
  const rose = await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`);
  await page.evaluate('new Promise((done) => setTimeout(done, 400))');
  expect(Math.abs((await page.evaluate<number>(`document.querySelector('${timeline}').scrollTop`)) - rose)).toBeLessThanOrEqual(1);
  await page.click(jump);
  await page.waitFor(`!document.querySelector('${jump}') && (() => { const t = document.querySelector('${timeline}'); return t.scrollHeight - t.clientHeight - t.scrollTop < 2; })()`);
}, 45_000);

test('cancelling Find keeps the first unread reply in view as the conversation narrows', async () => {
  const resize = (width: number) => page.send('Emulation.setDeviceMetricsOverride', { width, height: 780, deviceScaleFactor: 1, mobile: false });
  await resize(1280);
  await page.navigate(url.replace('&open=recent', ''));
  await page.waitFor('window.__boiteTest?.workspace.active.booted');
  await page.evaluate(`(async () => {
    const store = window.__boiteTest.workspace.active;
    store.threads = store.threads.map(t => t.id === 't-long' ? { ...t, unread: true, firstUnreadMessageId: 'm-long-101' } : t);
    await store.open('t-long');
  })()`);
  const marker = `document.querySelector('[data-mid="m-long-101"] [data-testid=unread-divider]')`;
  const offset = `${marker}?.getBoundingClientRect().top - document.querySelector('${timeline}').getBoundingClientRect().top`;
  const aligned = `Math.abs(${offset} - 20) < 2`;
  await page.waitFor(aligned);
  await page.evaluate('window.__boiteTest.workspace.active.findOpen = true');
  await page.waitFor("document.querySelector('[data-testid=find-input]')");
  await page.type('[data-testid=find-input]', 'scheduler.ts');
  await page.waitFor(`!${marker} || ${offset} < 0`);
  await page.click('[data-testid=find-close]');
  await page.waitFor(aligned);
  await settled();
  await resize(390);
  await page.waitFor(aligned);
  await settled();
  expect(Math.abs(await page.evaluate<number>(offset) - 20)).toBeLessThan(2);
}, 30_000);

test('Escape puts a reader back where a search in another page took them from', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 780, deviceScaleFactor: 1, mobile: false });
  await page.navigate(url.replace('&open=recent', ''));
  await page.waitFor('window.__boiteTest?.workspace.active.booted');
  await page.evaluate(`(async () => {
    const store = window.__boiteTest.workspace.active;
    store.readingPositions.set('t-long', { top: 0, pinned: false, heights: new Map(), anchor: { id: 'm-long-100', offset: 0 } });
    await store.open('t-long');
  })()`);
  const held = (id: string) => `window.__boiteTest.workspace.active.openThread.messages.some(message => message.id === '${id}')`;
  const top = `(document.querySelector('[data-mid="m-long-100"]')?.getBoundingClientRect().top ?? NaN) - document.querySelector('${timeline}').getBoundingClientRect().top`;
  await page.waitFor(`Math.abs(${top}) < 200`);
  await settled();
  const before = await page.evaluate<number>(top);
  expect(await page.evaluate<boolean>(held('m-long-390'))).toBe(false);
  await page.evaluate('window.__boiteTest.workspace.active.findOpen = true');
  await page.waitFor("document.querySelector('[data-testid=find-input]')");
  await page.type('[data-testid=find-input]', '(390)');
  await page.waitFor(`document.querySelector('[data-mid="m-long-390"]') && !${held('m-long-100')}`);
  await settled();
  await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await page.waitFor(`!document.querySelector('[data-testid=find-input]') && Math.abs(${top} - ${before}) < 2`);
  // The pages around it land one after the other, and their rows take their height.
  await settled();
  await page.evaluate('new Promise((done) => setTimeout(done, 600))');
  expect(Math.abs(await page.evaluate<number>(top) - before)).toBeLessThan(2);
}, 30_000);

// A text-only turn still has room for replies. The fake driver's normal
// thinking block would release it before the reader could scroll up.
async function startTextReply() {
  await page.evaluate(`(() => {
    const thread = window.__boiteTest.workspace.active.openThread;
    const turnId = 'turn-text';
    thread.turns.push({ ...thread.turns.at(-1), id: turnId, status: 'running', finishedAt: null });
    thread.messages.push({ id: 'local:review', role: 'user', threadId: thread.id, turnId,
      state: 'complete', createdAt: Date.now(), parts: [{ type: 'text', text: 'Review the layout' }] });
  })()`);
  await page.waitFor(`document.querySelector('[data-testid=prompt-room]')`);
  await page.evaluate(`(() => {
    const thread = window.__boiteTest.workspace.active.openThread;
    thread.messages.push({ id: 'm-text', role: 'assistant', threadId: thread.id, turnId: 'turn-text',
      state: 'complete', createdAt: Date.now(), parts: [{ type: 'text', text: 'First line.' }] });
  })()`);
  await page.waitFor(`document.querySelector('[data-mid="m-text"]')`);
  await settled();
}

test('a reply that arrives in view is read, one that arrives below the fold is new', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1024, deviceScaleFactor: 1, mobile: false });
  await page.navigate(url);
  await page.waitFor(`document.querySelector('${timeline}')`);
  await settled();
  await startTextReply();
  const arrive = (id: string) => page.evaluate(`(() => {
    const messages = window.__boiteTest.workspace.active.openThread.messages;
    const last = messages.findLast(message => message.role === 'assistant');
    messages.push({ ...JSON.parse(JSON.stringify(last)), id: '${id}', parts: [{ type: 'text', text: 'One more line.' }] });
  })()`);
  const divider = `(document.querySelector('[data-testid=unread-divider]')?.closest('article')?.dataset.mid ?? null)`;
  // A notch up leaves the live end, the room under the prompt still on screen: the reply lands in it, before the reader's eyes.
  await page.evaluate(`(() => {
    const box = document.querySelector('${timeline}');
    box.dispatchEvent(new WheelEvent('wheel', { deltaY: -40, bubbles: true }));
    box.scrollTop -= 40;
  })()`);
  await page.waitFor(`document.querySelector('${jump}')`);
  await arrive('m-in-view');
  await page.waitFor(`document.querySelector('[data-mid="m-in-view"]')`);
  await settled();
  expect(await page.evaluate(divider)).toBeNull();
  expect(await page.evaluate(`document.querySelector('${jump}')?.textContent.trim()`)).toBe('Jump to newest');
  // Far up the history, the next one comes in out of sight: it is new, and its line waits for the reader below.
  await page.evaluate(`(() => { const box = document.querySelector('${timeline}'); box.dispatchEvent(new WheelEvent('wheel', { deltaY: -3000, bubbles: true })); box.scrollTop -= 3000; })()`);
  await page.waitFor(`!document.querySelector('[data-mid="local:review"]')`);
  await settled();
  // Unmounting the prompt must not shorten the scroll range and turn a
  // partial scroll back down into a jump all the way to the live end.
  expect(await page.evaluate<number>(`document.querySelector('[data-testid=prompt-room]').clientHeight`)).toBeGreaterThan(0);
  await arrive('m-below');
  await page.waitFor(`document.querySelector('${jump}')?.textContent.trim() === '1 new message'`);
  // Pages loaded above the reader can change the total height while away.
  await settled();
  await page.evaluate(`(() => {
    const box = document.querySelector('${timeline}');
    box.scrollTop = box.scrollHeight - box.clientHeight - 140;
  })()`);
  await page.waitFor(`${divider} === 'm-below'`);
  // Once something is unread, a later reply landing in view adds to the count and leaves the line at the first one.
  await settled();
  await arrive('m-next');
  await page.waitFor(`document.querySelector('[data-mid="m-next"]')`);
  await settled();
  expect(await page.evaluate(`document.querySelector('[data-mid="m-next"]').getBoundingClientRect().top < document.querySelector('${timeline}').getBoundingClientRect().bottom`)).toBe(true);
  expect(await page.evaluate(divider)).toBe('m-below');
  expect(await page.evaluate(`document.querySelector('${jump}')?.textContent.trim()`)).toBe('2 new messages');
}, 30_000);

for (const phone of [false, true]) test(`two replies arriving together in view are both read (${phone ? 'phone' : 'desktop'})`, async () => {
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: phone });
  await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
  try {
    await page.navigate(url);
    await page.waitFor(`document.querySelector('${timeline}')`);
    await settled();
    await startTextReply();
    // Far enough up that the second reply starts a few pixels above the end room: the divider drawn on the first one must not push it out.
    await page.evaluate(`(() => {
      const box = document.querySelector('${timeline}');
      box.dispatchEvent(new WheelEvent('wheel', { deltaY: -40, bubbles: true }));
      const room = document.querySelector('[data-testid=prompt-room]').clientHeight;
      const line = document.querySelector('[data-mid="m-text"]').clientHeight;
      const gap = parseFloat(getComputedStyle(box.querySelector('.column')).rowGap);
      box.scrollTop -= room - line - 2 * gap - 10;
    })()`);
    await page.waitFor(`document.querySelector('${jump}')`);
    await settled();
    await page.evaluate(`(() => {
      const messages = window.__boiteTest.workspace.active.openThread.messages;
      const last = messages.findLast(message => message.role === 'assistant');
      messages.push(...[0, 1].map(i => ({ ...JSON.parse(JSON.stringify(last)), id: 'm-pair' + i, parts: [{ type: 'text', text: 'Row ' + i }] })));
    })()`);
    await page.waitFor(`document.querySelector('[data-mid="m-pair1"]')`);
    await settled();
    const second = await page.evaluate<number>(`(() => { const box = document.querySelector('${timeline}'); return document.querySelector('[data-mid="m-pair1"]').getBoundingClientRect().top - box.getBoundingClientRect().bottom; })()`);
    expect(second).toBeLessThan(0);
    expect(await page.evaluate(`document.querySelector('[data-testid=unread-divider]')`)).toBeNull();
    expect(await page.evaluate(`document.querySelector('${jump}')?.textContent.trim()`)).toBe('Jump to newest');
  } finally {
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: false });
  }
}, 30_000);

test('a row growing above a reader just off the bottom leaves the reader there', async () => {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1280, height: 844, deviceScaleFactor: 1, mobile: false });
  await page.navigate(url);
  await page.waitFor('window.__boiteTest?.workspace.active.booted');
  await page.evaluate(`window.__boiteTest.workspace.active.open('t-long')`);
  await page.waitFor(`document.querySelectorAll('${timeline} [data-mid]').length > 3`);
  await settled();
  const box = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${timeline}').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: -30 });
  await page.waitFor(`document.querySelector('${jump}')`);
  await page.evaluate('new Promise((done) => setTimeout(done, 300))');
  const gap = `(() => { const t = document.querySelector('${timeline}'); return t.scrollHeight - t.clientHeight - t.scrollTop; })()`;
  const before = await page.evaluate<number>(gap);
  // At rest the browser keeps the text in place as a row above grows, a picture loading or a block
  // highlighted, and that moves the list down. Before, the descent took the bottom back inside its 80 px.
  const gaps = await page.evaluate<number[]>(`new Promise((done) => {
    const box = document.querySelector('${timeline}');
    const top = box.getBoundingClientRect().top;
    const row = [...box.querySelectorAll('[data-mid]')].filter(node => node.getBoundingClientRect().bottom < top).at(-1);
    const grown = document.createElement('div');
    grown.style.height = '40px';
    row.firstElementChild.append(grown);
    const gaps = [];
    const start = performance.now();
    const frame = () => { gaps.push(box.scrollHeight - box.clientHeight - box.scrollTop); if (performance.now() - start < 500) requestAnimationFrame(frame); else done(gaps); };
    frame();
  })`);
  expect(Math.min(...gaps)).toBeGreaterThanOrEqual(before - 2);
  expect(Math.max(...gaps)).toBeLessThanOrEqual(before + 2);
  expect(await page.evaluate<boolean>(`!!document.querySelector('${jump}')`)).toBe(true);

  // The last row growing below moves no scroll position; a notch down into the 80 px still takes the bottom back.
  await page.evaluate(`(() => { const grown = document.createElement('div'); grown.style.height = '100px'; [...document.querySelectorAll('${timeline} [data-mid]')].at(-1).firstElementChild.append(grown); })()`);
  await page.waitFor(`${gap} > 120`);
  // Grown below the fold with no scrollbar to redraw (edge scrollbars), headless Chrome on Windows can leave the
  // compositor its old scroll range, and the notch stopped at the old bottom. A drawn frame hands it the new one.
  await page.send('Page.captureScreenshot', { format: 'jpeg', quality: 1 });
  // The notch is sized from the gap as measured, to land 40 px from the bottom, inside the 80 px.
  const notch = await page.evaluate<number>(gap) - 40;
  expect(notch).toBeGreaterThan(80);
  await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: notch });
  await page.waitFor(`!document.querySelector('${jump}')`, 2_000);
}, 30_000);

test('the way back to the latest message stands under the timeline, never over its last lines, desktop and phone', async () => {
  for (const [name, width, mobile] of [['desktop', 1280, false], ['phone', 390, true]] as const) {
    await page.send('Emulation.setDeviceMetricsOverride', { width, height: 844, deviceScaleFactor: 1, mobile });
    await page.navigate(url);
    await page.waitFor('window.__boiteTest?.workspace.active.booted');
    await page.evaluate(`window.__boiteTest.workspace.active.open('t-long')`);
    await page.waitFor(`document.querySelectorAll('${timeline} [data-mid]').length > 3`);
    await settled();
    // At rest the strip above the composer takes no room: the last message sits on the composer.
    expect(await page.evaluate<number>(`document.querySelector('[data-testid=composer-strip]').getBoundingClientRect().height`)).toBe(0);
    const box = await page.evaluate<{ x: number; y: number }>(`(() => { const r = document.querySelector('${timeline}').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    // One notch up: the reader leaves the bottom with the last lines still in view.
    await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: box.x, y: box.y, deltaX: 0, deltaY: -30 });
    await page.waitFor(`document.querySelector('${jump}')`);
    await settled();
    const read = `(() => {
      const list = document.querySelector('${timeline}').getBoundingClientRect();
      const pill = document.querySelector('${jump}').getBoundingClientRect();
      return { listBottom: list.bottom, pillTop: pill.top };
    })()`;
    const off = await page.evaluate<{ listBottom: number; pillTop: number }>(read);
    await page.screenshot(join(artifacts, `jump-latest-${name}.png`));
    expect(off.pillTop).toBeGreaterThanOrEqual(off.listBottom);
    await page.click(jump);
    await page.waitFor(`!document.querySelector('${jump}')`, 2_000);
    await settled();
    expect(await page.evaluate<number>(`document.querySelector('[data-testid=composer-strip]').getBoundingClientRect().height`)).toBe(0);
  }
}, 60_000);

// A touchpad stroke is never perfectly vertical and its sideways events reach the list: lists that only
// scroll down must not drift sideways, even when a child is wider than the list.
for (const phone of [false, true]) {
  const name = phone ? 'phone' : 'desktop';
  test(`a diagonal wheel never scrolls the conversation or the project list sideways on ${name}`, async () => {
    await page.send('Emulation.setDeviceMetricsOverride', { width: phone ? 390 : 1280, height: 844, deviceScaleFactor: 1, mobile: phone });
    await page.navigate(url);
    await page.waitFor(`document.querySelector('${timeline}')`);
    await settled();
    const lists = phone ? [timeline] : [timeline, '[data-testid=sidebar] .scroll'];
    for (const list of lists) {
      const point = await page.evaluate<{ x: number; y: number }>(`(() => {
        const list = document.querySelector('${list}');
        const wide = document.createElement('div');
        wide.dataset.wide = '';
        wide.style.cssText = 'width: 3000px; height: 3000px; flex: none';
        (list.querySelector('.column') ?? list).append(wide);
        // The conversation follows its latest message when the content grows.
        list.scrollTop = list.scrollHeight;
        const r = list.getBoundingClientRect();
        return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      })()`);
      // Draw the new scroll range before sending input, as in the Windows wheel test above.
      await page.send('Page.captureScreenshot', { format: 'jpeg', quality: 1 });
      const top = await page.evaluate<number>(`document.querySelector('${list}').scrollTop`);
      // Scrolling up confirms the same diagonal stroke reached the list.
      await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', ...point, deltaX: 120, deltaY: -240 });
      await page.waitFor(`document.querySelector('${list}').scrollTop < ${top}`);
      const left = await page.evaluate<number>(`(() => {
        const list = document.querySelector('${list}');
        const left = list.scrollLeft;
        // Read before removing: a narrower list clamps its offset back to zero.
        list.querySelector('[data-wide]').remove();
        return left;
      })()`);
      expect({ list, left }).toEqual({ list, left: 0 });
    }
  }, 30_000);
}
