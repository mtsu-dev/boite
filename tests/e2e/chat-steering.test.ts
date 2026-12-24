import { expect, test } from 'bun:test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { connect } from '../../packages/core/src/client.ts';
import { BrowserPage } from './lib/cdp.ts';
import { RUST_CORE, mintPairing, pairingUrlOf, startCore } from './lib/core.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

const input = '[data-testid=composer-input]';
const send = '[data-testid=composer-send]';
const gate = join(import.meta.dir, 'fixtures', 'wait-for-file.ts');

test('desktop and paired phone steer automatic follow-ups and interrupt a long tool with Send now', async () => {
  ensureProductionUi();
  const core = await startCore();
  const client = await connect(core.url, core.token);
  let page: BrowserPage | undefined;
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    await client.call('settings.set', { asyncQuestions: false });
    const project = await client.call('projects.add', { path: core.dataDir, name: 'Workspace' });
    const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    for (const mobile of [false, true]) {
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Review changes' });
      page = await BrowserPage.launch({ url: 'about:blank', windowSize: { width: 1280, height: 900 } });
      await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `
        const send = WebSocket.prototype.send;
        WebSocket.prototype.send = function (data) {
          if (!window.__steeringHelloDropped && typeof data === 'string' && JSON.parse(data).method === 'hello') {
            window.__steeringHelloDropped = true;
            this.close();
            return;
          }
          return send.call(this, data);
        };
      ` });
      await page.navigate(mobile ? await mintPairing(core) : pairingUrlOf(core));
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      expect(await page.evaluate('window.__steeringHelloDropped')).toBe(true);
      await page.click(`[data-thread-id="${thread.id}"]`);
      await page.waitFor('document.querySelector("[data-testid=thread-header][data-status]")');
      if (mobile) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
      const release = join(core.dataDir, `steering-${mobile ? 'phone' : 'desktop'}.release`);
      // The first tool waits for the prompt below to be queued: however slow the page, it is queued before that tool's boundary.
      // The Rust core's agent needs a moment to hear it before the long tool.
      const pause = RUST_CORE ? '[sleep:1500]' : '';
      const turn = await client.call('turns.start', { threadId: thread.id, prompt: `Read the files [spawn:bun ${gate} ${release}][tool] Keep working ${pause}[tool:60000] Finish` });
      await page.waitFor('document.querySelector("[data-testid=thread-header]")?.dataset.status === "running"');
      await page.type(input, 'Check the parser first');
      // Send waits while the thread's first page is on its way: a click before then does nothing.
      await page.waitFor(`document.querySelector(${JSON.stringify(send)})?.disabled === false`);
      await page.click(send);
      await page.waitFor('document.querySelector("[data-testid=composer-queued]")');
      await page.screenshot(join(import.meta.dir, '.artifacts', `steering-${mobile ? 'phone' : 'desktop'}-queued.png`));
      writeFileSync(release, '');
      await page.waitFor('!document.querySelector("[data-testid=composer-queued]") && Array.from(document.querySelectorAll("[data-testid=message]")).some(el => el.textContent.includes("Check the parser first"))');
      let updated = await client.call('threads.get', { threadId: thread.id });
      expect(updated.status).toBe('running');
      expect(updated.turns).toHaveLength(1);
      expect(updated.messages.filter(message => message.role === 'user').at(-1)).toMatchObject({ turnId: turn.id });
      // The second tool cannot finish on its own before this test's assertions.
      await page.type(input, 'Then check the error message [sleep:1400]');
      await page.click(send);
      await page.waitFor('document.querySelector("[data-testid=composer-send-now]")');
      if (mobile) await page.click('[data-testid=composer-send-now]');
      else {
        await page.evaluate('document.querySelector("[data-testid=composer-input]").focus()');
        await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
        await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Enter', code: 'Enter', windowsVirtualKeyCode: 13 });
      }
      await page.waitFor('!document.querySelector("[data-testid=composer-queued]") && Array.from(document.querySelectorAll("[data-testid=message]")).some(el => el.textContent.includes("Then check the error message"))');
      updated = await client.call('threads.get', { threadId: thread.id });
      expect(updated.status).toBe('running');
      expect(updated.turns).toHaveLength(2);
      expect(updated.turns.find(row => row.id === turn.id)?.status).toBe('stopped');
      expect(updated.messages.filter(message => message.role === 'user').at(-1)?.turnId).not.toBe(turn.id);
      expect(updated.messages.filter(message => message.role === 'user')).toHaveLength(3);
      await page.screenshot(join(import.meta.dir, '.artifacts', `steering-${mobile ? 'phone' : 'desktop'}-sent.png`));
      await page.waitFor('document.querySelector("[data-testid=thread-header]")?.dataset.status === "idle"');
      updated = await client.call('threads.get', { threadId: thread.id });
      const reply = updated.messages.filter(message => message.role === 'assistant').flatMap(message => message.parts.flatMap(part => part.type === 'text' ? [part.text] : [])).join('');
      expect(reply).toContain('Check the parser first');
      expect(reply).toContain('Then check the error message');
      expect(updated.turns.map(row => row.status)).toEqual(['stopped', 'done']);
      expect(page.errors()).toEqual([]);
      await page.close(); page = undefined;
    }
  } finally {
    try { await page?.close(); } finally { client.close(); await core.stop(); }
  }
}, 120_000);
