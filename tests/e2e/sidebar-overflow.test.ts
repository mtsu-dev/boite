import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp';
import { startUi } from './lib/ui';

/**
 * A project card's rows sit in a disclosure fold (app.css), a grid. Its column
 * once sized to the widest line that does not wrap, such as a done thread's
 * title, cut with an ellipsis, so one long title scrolled the whole thread list
 * sideways under a horizontal scrollbar. The line here stands for that title.
 */
test('a long line that does not wrap inside a project card leaves the thread list without a sideways scroll', async () => {
  const port = await freePort();
  const server = await startUi(port);
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1`, windowSize: { width: 1300, height: 850 } });
    await page.waitFor(`document.querySelector('[data-testid=project] .disclosure-fold > div')`);
    await page.evaluate(`(() => {
      const line = document.createElement('div');
      line.style.cssText = 'display: flex';
      line.innerHTML = '<span style="min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap">' + 'Automatiser la recherche '.repeat(20) + '</span>';
      document.querySelector('[data-testid=project] .disclosure-fold > div').prepend(line);
    })()`);
    const list = await page.evaluate<{ client: number; scroll: number }>(`(() => {
      const scroll = document.querySelector('[data-testid=sidebar] .scroll');
      return { client: scroll.clientWidth, scroll: scroll.scrollWidth };
    })()`);
    await page.screenshot(join(import.meta.dir, '.artifacts', 'sidebar-overflow.png'));
    expect(list.scroll).toBe(list.client);
  } finally {
    await page?.close();
    await server.close();
  }
});

test('the mochis scroll with the threads under them, and the scroll leaves the list header clear', async () => {
  const port = await freePort();
  const server = await startUi(port);
  let page: BrowserPage | undefined;
  try {
    page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&agents=1&working=20`, windowSize: { width: 1100, height: 520 } });
    const mochis = `document.querySelector('[data-testid=sidebar] [data-testid=sidebar-mochis]')`;
    const threads = `document.querySelector('[data-testid=sidebar] .scroll')`;
    const header = `document.querySelector('[data-testid=sidebar] .views')`;
    await page.waitFor(`${mochis}?.querySelector('[data-testid=sidebar-mochi]') && ${threads}?.scrollHeight > ${threads}?.clientHeight`);
    // The list's head, For you and the mochis, sits in the threads' one scroll: no box of its own squeezes them.
    expect(await page.evaluate(`${threads}.contains(${mochis})`)).toBe(true);
    // A busy mochi's live line keeps its elapsed time beside the step it names, on one line.
    const lines = await page.evaluate<{ height: number; line: number }[]>(`[...${mochis}.querySelectorAll('[data-testid=sidebar-mochi-live]')].filter(line => line.querySelector('.live-time [data-testid=agent-elapsed]'))
      .map(line => ({ height: line.getBoundingClientRect().height, line: parseFloat(getComputedStyle(line).lineHeight) }))`);
    expect(lines.length).toBeGreaterThan(0);
    for (const { height, line } of lines) expect(height).toBeLessThan(line * 1.25);
    await page.evaluate(`globalThis.__boiteTest.setTheme('dark')`);
    await page.evaluate(`${threads}.scrollTop = 140`);
    await page.waitFor(`${threads}.classList.contains('scrolled')`);
    await page.settleAnimations();
    await page.screenshot(join(import.meta.dir, '.artifacts', 'sidebar-scroll-top.png'));
    expect(await page.evaluate(`({ line: getComputedStyle(${header}).borderBottomColor, sideways: ${threads}.scrollWidth > ${threads}.clientWidth })`)).toEqual({
      line: 'rgba(0, 0, 0, 0)', sideways: false,
    });
  } finally {
    await page?.close();
    await server.close();
  }
}, 60_000);