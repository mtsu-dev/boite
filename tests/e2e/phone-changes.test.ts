import { expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { connect } from '../../packages/core/src/client.ts';
import { BrowserPage } from './lib/cdp.ts';
import { mintPairing, pairingUrlOf, startCore } from './lib/core.ts';
import { mobileAction, openMobilePanel, screensSettled } from './lib/mobile.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

const id = (name: string) => `[data-testid="${name}"]`;

test('Changes lists the files the conversation changed after a repository disappears on desktop and a paired phone', async () => {
  ensureProductionUi();
  const core = await startCore();
  // Not in the data folder of the core: that one holds its keys, which a paired phone may not read.
  const path = mkdtempSync(join(tmpdir(), 'boite-e2e-plain-folder-'));
  try {
    const owner = await connect(core.url, core.token);
    const thread = await (async () => {
      try {
        const project = await owner.call('projects.add', { path });
        const account = (await owner.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
        return await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Plain folder' });
      } finally { owner.close(); }
    })();

    for (const mobile of [false, true]) {
      const git = Bun.spawnSync(['git', 'init'], { cwd: path });
      expect(git.exitCode).toBe(0);
      writeFileSync(join(path, 'note.txt'), 'Review this change\n');
      const page = await BrowserPage.launch({ url: 'about:blank', locale: mobile ? 'fr' : 'en', windowSize: { width: 1440, height: 900 } });
      try {
        if (mobile) {
          await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile });
          await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
        }
        await page.navigate(mobile ? await mintPairing(core) : pairingUrlOf(core));
        await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`);
        if (mobile) await mobileAction(page, 'mobile-conversations');
        await page.waitFor(screensSettled);
        await page.click(mobile ? id(`mobile-thread-${thread.id}`) : `${id('thread-row')}[data-thread-id="${thread.id}"]`);
        await page.waitFor(screensSettled);
        await openMobilePanel(page);
        await page.click(id('launch-changes'));

        const row = `${id('changes-row')}[data-path="note.txt"]`;
        await page.waitFor(`document.querySelector('${row}')?.parentElement.querySelector('${id('diff-view')}')`);
        // Keep this path selected when reopening the panel, even after status fails.
        await page.click(row);
        rmSync(join(path, '.git'), { recursive: true });
        await page.click(id('changes-refresh'));

        // Refresh becomes available when the status request has settled.
        await page.waitFor(`document.querySelector('${id('changes-refresh')}')?.disabled === false`);
        // Outside Git the list is the files this conversation's calls changed, and no raw git error.
        expect(await page.text(id('changes-own'))).toBe(mobile ? 'Pas de dépôt Git ici : voici les fichiers que cette conversation a modifiés.' : 'No Git repository here: these are the files this conversation changed.');
        expect(await page.evaluate(`!!document.querySelector('${row}')`)).toBe(true);
        const captures = process.env['BOITE_E2E_CAPTURES'];
        if (captures) await page.screenshot(join(captures, `changes-${mobile ? 'phone' : 'desktop'}.png`));
        await page.click(id('panel-close'));
        await page.waitFor(`!document.querySelector('${id('changes-panel')}')`);
        expect(await page.evaluate('!document.body.textContent.includes("is not inside a git repository")')).toBe(true);
        await openMobilePanel(page);
        await page.waitFor(`document.querySelector('${id('changes-own')}')`);
        expect(await page.evaluate('!document.body.textContent.includes("is not inside a git repository")')).toBe(true);
      } finally { await page.close(); }
    }
  } finally {
    await core.stop();
    rmSync(path, { recursive: true, force: true });
  }
}, 60_000);

test('the line being read in Changes stays where it is when a file comes above it', async () => {
  ensureProductionUi();
  const core = await startCore();
  const path = mkdtempSync(join(tmpdir(), 'boite-e2e-reading-'));
  const git = (...args: string[]) => expect(Bun.spawnSync(['git', '-c', 'user.name=test', '-c', 'user.email=test@example.com', ...args], { cwd: path }).exitCode).toBe(0);
  const lines = (from: number, to: number) => Array.from({ length: to - from }, (_, index) => `line ${from + index}\n`).join('');
  let page: BrowserPage | undefined;
  try {
    git('init');
    const owner = await connect(core.url, core.token);
    const thread = await (async () => {
      try {
        const project = await owner.call('projects.add', { path });
        const account = (await owner.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
        return await owner.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Reading' });
      } finally { owner.close(); }
    })();
    page = await BrowserPage.launch({ url: pairingUrlOf(core), locale: 'en', windowSize: { width: 1440, height: 900 } });
    await page.waitFor(`document.querySelector('${id('status-connection')}')?.dataset.state === 'ready'`);
    // A short list is drawn whole, a long one a window at a time.
    for (const files of [3, 40]) {
      for (let index = 0; index < files; index += 1) writeFileSync(join(path, `m${String(index).padStart(2, '0')}.txt`), 'one line\n');
      writeFileSync(join(path, 'm01.txt'), lines(0, 200));
      await page.click(`${id('thread-row')}[data-thread-id="${thread.id}"]`);
      if (!await page.evaluate<boolean>(`!!document.querySelector('${id('changes-panel')}')`)) {
        await openMobilePanel(page);
        await page.click(id('launch-changes'));
      } else await page.click(id('changes-refresh'));
      const at = `(() => { const line = [...document.querySelectorAll('${id('changes-panel')} ${id('diff-row')}')].find((row) => row.textContent.trim().endsWith('line 120')); return line ? Math.round(line.getBoundingClientRect().top) : null; })()`;
      await page.waitFor(`${at} !== null`);
      await page.evaluate(`[...document.querySelectorAll('${id('changes-panel')} ${id('diff-row')}')].find((row) => row.textContent.trim().endsWith('line 120')).scrollIntoView({ block: 'center' })`);
      await page.evaluate('new Promise((done) => setTimeout(done, 400))');
      const before = await page.evaluate<number>(at);
      writeFileSync(join(path, 'm00.txt'), 'added above\n'.repeat(7));
      writeFileSync(join(path, `a${files}.txt`), 'a new file, first of the list\n'.repeat(5));
      await page.click(id('changes-refresh'));
      await page.waitFor(`document.querySelector('${id('changes-pager')}').textContent.includes('${files + (files === 3 ? 1 : 2)}')`);
      await page.evaluate('new Promise((done) => setTimeout(done, 600))');
      expect(Math.abs(await page.evaluate<number>(at) - before)).toBeLessThanOrEqual(1);
    }
  } finally {
    await page?.close();
    await core.stop();
    rmSync(path, { recursive: true, force: true });
  }
}, 120_000);
