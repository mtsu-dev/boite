import { expect, test } from 'bun:test';
import { writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { startTestCore } from '../../packages/core/test/harness.ts';
import { BrowserPage } from './lib/cdp.ts';
import { pairingUrlOf, mintPairing } from './lib/core.ts';
import { ensureProductionUi, UI_DIST } from './lib/prod-ui.ts';
import { openSteps } from './lib/steps.ts';

test('OpenCode 2 tools stay folded across automatic delivery and Send now interruption on desktop and phone', async () => {
  ensureProductionUi();
  const inheritedUi = process.env['BOITE_UI_DIR'];
  process.env['BOITE_UI_DIR'] = UI_DIST;
  const core = await startTestCore();
  const client = await core.connect();
  let page: BrowserPage | undefined;
  try {
    const profile = { executable: [{ kind: 'file' as const, value: process.execPath }], detect: {}, isolation: {},
      launch: { args: [resolve('packages/core/test/fixtures/opencode2-server.ts'), 'acp'] }, env: { OPENCODE_FIXTURE_TOOL_GATE: join(core.dataDir, 'tool-ready') } };
    Object.assign(core.core.providers.require('opencode-v2'), { auth: { kind: 'none' }, env: {}, profiles: { windows: profile, linux: profile, macos: profile } });
    const account = await client.call('accounts.add', { providerId: 'opencode-v2', label: 'Fixture' });
    const project = await client.call('projects.add', { path: core.dataDir, name: 'Workspace' });
    for (const mobile of [false, true]) {
      const gate = join(core.dataDir, `tool-ready-${mobile}`);
      profile.env.OPENCODE_FIXTURE_TOOL_GATE = gate;
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'opencode-v2', accountId: account.id, title: 'Review changes' });
      page = await BrowserPage.launch({ url: mobile ? await mintPairing(core) : pairingUrlOf(core), windowSize: { width: 1440, height: 900 } });
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      await page.click(`[data-thread-id="${thread.id}"]`);
      await page.waitFor('document.querySelector("[data-testid=thread-header][data-status]")');
      if (mobile) await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
      const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'Review the workspace [slow]' });
      await page.waitFor('document.querySelector("[data-testid=thread-header]")?.dataset.status === "running"');
      await page.type('[data-testid=composer-input]', 'Check the parser first');
      await page.click('[data-testid=composer-send]');
      await page.waitFor('document.querySelector("[data-testid=composer-queued]")');
      await page.screenshot(join(import.meta.dir, '.artifacts', `opencode2-${mobile ? 'phone' : 'desktop'}-queued.png`));
      writeFileSync(gate, 'ready');
      await page.waitFor('!document.querySelector("[data-testid=composer-queued]") && document.body.textContent.includes("Received: Check the parser first")');
      const automatic = await client.call('threads.get', { threadId: thread.id });
      expect(automatic.turns).toHaveLength(1);
      expect(automatic.messages.filter(message => message.role === 'user').at(-1)?.turnId).toBe(turn.id);
      await page.type('[data-testid=composer-input]', 'Then check the error message');
      await page.click('[data-testid=composer-send]');
      await page.waitFor('document.querySelector("[data-testid=composer-send-now]")');
      await page.click('[data-testid=composer-send-now]');
      await page.waitFor('!document.querySelector("[data-testid=composer-queued]") && Array.from(document.querySelectorAll("[data-testid=message][data-role=assistant]")).some(message => message.textContent.includes("Then check the error message"))');
      const current = await client.call('threads.get', { threadId: thread.id });
      expect(current.status).toBe('running');
      expect(current.turns).toHaveLength(2);
      expect(current.turns[0]).toMatchObject({ id: turn.id, status: 'stopped' });
      expect(current.messages.filter(message => message.role === 'user')).toHaveLength(3);
      expect(current.messages.filter(message => message.role === 'user').slice(0, 2).every(message => message.turnId === turn.id)).toBe(true);
      expect(current.messages.filter(message => message.role === 'user').at(-1)?.turnId).toBe(current.turns[1]?.id);
      const tool = '[data-testid=tool-card]';
      await openSteps(page);
      await page.waitFor(`document.querySelector('${tool}[data-family=command][data-status=done]')`);
      expect(await page.evaluate(`document.querySelector('${tool} [data-testid=tool-toggle]')?.getAttribute('aria-expanded')`)).toBe('false');
      expect(await page.evaluate('document.documentElement.scrollWidth <= window.innerWidth')).toBe(true);
      await page.send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: mobile ? 200 : 850, y: 400, deltaX: 0, deltaY: -650 });
      await page.evaluate(`document.querySelector('${tool}')?.scrollIntoView({ block: 'center', behavior: 'instant' })`);
      await page.waitFor(`(() => { const rect = document.querySelector('${tool}').getBoundingClientRect(); return rect.top > 50 && rect.bottom < innerHeight - 180; })()`);
      await page.evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
      await page.waitFor(`document.querySelector('${tool}').getBoundingClientRect().top > 50`);
      await page.screenshot(join(import.meta.dir, '.artifacts', `opencode2-${mobile ? 'phone' : 'desktop'}-sent.png`));
      await page.click(`${tool} [data-testid=tool-toggle]`);
      await page.waitFor('document.body.textContent.includes("working tree clean")');
      expect(page.errors()).toEqual([]);
      await client.call('turns.stop', { threadId: thread.id });
      if (!mobile) {
        await page.click('[data-testid=nav-settings]');
        await page.click('[data-testid=settings-tab-accounts]');
        const row = '[data-testid=provider-settings][data-provider-id=opencode]';
        const old = `${row} [data-testid=provider-member][data-provider-id=opencode]`;
        await page.click(`${row} [data-testid=provider-details-toggle]`);
        expect(await page.text(`${old} [data-testid=provider-obsolete]`)).toBe('Obsolete');
        await page.click(`${old} [data-testid=provider-replacement]`);
        expect(await page.text(`${old} [data-testid=provider-replacement-text]`)).toContain('Replaced by OpenCode 2');
      }
      await page.close(); page = undefined;
    }
  } finally {
    await page?.close();
    await core.stop();
    if (inheritedUi === undefined) delete process.env['BOITE_UI_DIR']; else process.env['BOITE_UI_DIR'] = inheritedUi;
  }
}, 120_000);
