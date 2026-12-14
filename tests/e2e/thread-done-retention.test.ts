import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { startUi } from './lib/ui.ts';
import { mobileAction } from './lib/mobile.ts';

let server: { close(): Promise<void> }, port: number;
beforeAll(async () => { port = await freePort(); server = await startUi(port); }, 60_000);
afterAll(async () => { await server?.close(); }, 30_000);

for (const width of [1280, 390]) {
  test(`done retention defaults to three days and saves validated settings at ${width}px`, async () => {
    const page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent`, windowSize: { width, height: 900 } });
    try {
      await page.waitFor(`globalThis.__boiteTest?.workspace.active.openThread`);
      await page.evaluate(`globalThis.__boiteTest.setTheme('dark')`);
      const threadId = await page.evaluate<string>(`(async () => {
        const client = globalThis.__boiteTest.workspace.active.client;
        const source = await client.call('threads.get', {threadId: 't-parser'});
        const thread = await client.call('threads.create', {projectId: source.projectId, providerId: source.providerId, accountId: source.accountId, model: source.model, title: 'A finished conversation'});
        await client.call('threads.archive', {threadId: thread.id, onlyIfIdle: true});
        return thread.id;
      })()`);
      const phone = width < 720;
      const enterGeneral = async () => {
        if (phone) await mobileAction(page, 'mobile-settings');
        else if (!await page.evaluate(`!!document.querySelector('[data-testid=settings-tab-general]')`)) await page.click('[data-testid=nav-settings]');
        await page.click(`${phone ? '[data-testid=mobile-settings-home] ' : ''}[data-testid=settings-tab-general]`);
      };
      const openArchive = async () => {
        if (!await page.evaluate(`!!document.querySelector('[data-testid=archived-list]')`)) {
          await page.click(phone ? '[data-testid=mobile-settings-archived]' : '[data-testid=archived-show]');
        }
        await page.waitFor(`document.querySelector('[data-testid=archived-list]')`);
      };
      await enterGeneral();
      if (phone) await openArchive();
      await page.waitFor(`document.querySelector('[data-testid=done-retention-days]')`);
      expect(await page.evaluate(`document.querySelector('[data-testid=done-retention-days]').value`)).toBe('3');
      await page.evaluate(`document.querySelector('[data-testid=done-retention-days]').scrollIntoView({block:'center'})`);
      await page.settleAnimations();
      await page.screenshot(join(import.meta.dir, '.artifacts', `done-retention-${width}.png`));
      expect(await page.evaluate(`document.documentElement.scrollWidth <= innerWidth`)).toBe(true);
      await page.choose('[data-testid=done-retention-days]', '0.5');
      // A value out of range is refused where it stands: the field says so and nothing is sent.
      expect(await page.evaluate(`document.querySelector('[data-testid=done-retention-days]').getAttribute('aria-invalid')`)).toBe('true');
      expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.settings.threadDoneRetentionDays ?? 3`)).toBe(3);
      // A valid value saves when the field changes, with no Save button.
      await page.choose('[data-testid=done-retention-days]', '7');
      await page.waitFor(`globalThis.__boiteTest.workspace.active.settings.threadDoneRetentionDays === 7`);
      if (!phone) await openArchive();
      const doneAt = await page.evaluate<number>(`globalThis.__boiteTest.workspace.active.client.call('threads.get', {threadId: ${JSON.stringify(threadId)}}).then(t => t.doneAt)`);
      // The day in plain words, the exact time in its tooltip (ArchivedThreads).
      expect(await page.evaluate(`document.querySelector('[data-testid=done-expires]').textContent.includes(new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' }).format(${doneAt + 7 * 86_400_000}))`)).toBe(true);
      if (!phone) await enterGeneral();
      await page.choose('[data-testid=done-retention-days]', '0');
      await page.waitFor(`globalThis.__boiteTest.workspace.active.settings.threadDoneRetentionDays === 0`);
      if (!phone) await openArchive();
      expect(await page.evaluate(`document.querySelector('[data-testid=done-expires]')`)).toBeNull();
      await page.click(`[data-thread-id="${threadId}"] [data-testid=archived-restore]`);
      await page.waitFor(`!document.querySelector('[data-thread-id="${threadId}"] [data-testid=archived-restore]')`);
      expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.client.call('threads.get', {threadId: ${JSON.stringify(threadId)}}).then(t => t.doneAt)`)).toBeNull();
    } finally { await page.close(); }
  }, 60_000);
}
