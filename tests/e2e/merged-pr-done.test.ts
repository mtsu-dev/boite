import { afterAll, beforeAll, expect, test } from 'bun:test';
import { join } from 'node:path';
import { BrowserPage, freePort } from './lib/cdp.ts';
import { mobileAction } from './lib/mobile.ts';
import { startUi } from './lib/ui.ts';
import { closeDisplayOptions, openDisplayOptions, showThreadView } from './lib/views.ts';

let server: { close(): Promise<void> };
let port: number;
beforeAll(async () => { port = await freePort(); server = await startUi(port); }, 60_000);
afterAll(async () => { await server?.close(); }, 30_000);

for (const width of [1280, 390]) {
  test(`a merge detected during a prompt leaves it working, asks its agent once it ends, and its answer puts it in Done at ${width}px`, async () => {
    const page = await BrowserPage.launch({ url: `http://127.0.0.1:${port}/?fake=1&open=recent&stream=tokens`, windowSize: { width, height: width < 720 ? 844 : 900 },
      args:['--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4', '--renderer-process-limit=1', '--js-flags=--max-old-space-size=128'] });
    try {
      await page.waitFor('globalThis.__boiteTest?.workspace.active?.connection === "ready"');
      expect(await page.evaluate(`matchMedia('(hover: hover) and (pointer: fine)').matches`)).toBe(true);
      if (width < 720) await mobileAction(page, 'mobile-conversations');
      const prefix = width < 720 ? 'mobile-' : '';
      await showThreadView(page, 'projects', prefix);
      // Done is a filter of the display menu: on, each project card lists its done threads after the others.
      await openDisplayOptions(page, prefix);
      const doneSwitch = `[data-testid=${prefix}grouping-options-menu] [role=switch][data-value=done]`;
      if (await page.evaluate(`document.querySelector('${doneSwitch}').getAttribute('aria-checked') !== 'true'`)) await page.click(doneSwitch);
      await page.waitFor(`document.querySelector('${doneSwitch}')?.getAttribute('aria-checked') === 'true'`);
      await closeDisplayOptions(page, prefix);
      const threadId = await page.evaluate<string>(`(async () => {
        const store = globalThis.__boiteTest.workspace.active;
        const thread = await store.client.call('threads.create', {projectId:'p-boite', providerId:'echo', accountId:'a-echo', title:'Finish the merge report', worktree:{branch:'boite/merge-report'}});
        // The seed clock is fixed; show elapsed time against the browser's wall clock.
        const started = Date.now();
        store.client.on('thread.updated', summary => {
          if (summary.id !== thread.id || summary.status !== 'running') return;
          const row = store.threads.find(row => row.id === thread.id);
          if (row) { row.runningSince = started; row.requestSince = started; }
        });
        // The prompt is long only to stream for a while: it must not become an automatic goal, whose review turns would hold the ask back.
        await store.client.call('settings.set', {autoGoals:false});
        await store.client.call('turns.start', {threadId:thread.id, prompt:'The change is merged. '.repeat(200) + 'Final merge report retained.'});
        return thread.id;
      })()`);
      const root = `[data-testid="${width < 720 ? 'mobile-list' : 'sidebar'}"]`;
      const project = `${root} [data-project-id="p-boite"]`;
      await page.waitFor(`document.querySelector('${root} [data-thread-id="${threadId}"] [data-testid="thread-state"][data-state="working"]')`);
      await page.evaluate(`(async () => {
        const store = globalThis.__boiteTest.workspace.active;
        const thread = await store.client.call('threads.get', {threadId:${JSON.stringify(threadId)}});
        store.client.setMergedPrFixture(thread.id, {repository:'github.com/example/repo', branch:thread.branch, tip:'a'.repeat(40), clean:true,
          candidates:[{repository:'github.com/example/repo', branch:thread.branch, sha:'a'.repeat(40), number:407, url:'https://github.com/example/repo/pull/407', mergedAt:'2026-10-23T12:00:00Z'}]});
        await store.client.call('threads.pullRequest', {threadId:thread.id});
      })()`);
      // Nothing goes to Done by itself: the prompt finishes in its live row, then Boite asks the agent.
      const live = `${root} [data-thread-id="${threadId}"]:not([data-testid="done-thread"])`;
      await page.waitFor(`globalThis.__boiteTest.workspace.active.client.call('threads.get', {threadId:${JSON.stringify(threadId)}}).then(t => t.turns.some(turn => turn.execution?.operation === 'pull-request'))`, 20_000);
      const asked = await page.evaluate<{ archived: boolean; final: boolean; asked: number }>(`globalThis.__boiteTest.workspace.active.client.call('threads.get', {threadId:${JSON.stringify(threadId)}}).then(t => ({archived:t.archived, asked:t.turns.filter(turn => turn.execution?.operation === 'pull-request').length, final:t.messages.some(m => m.role === 'assistant' && m.parts.some(p => p.type === 'text' && p.text.endsWith('Final merge report retained.')))}))`);
      expect(asked).toEqual({ archived: false, asked: 1, final: true });
      expect(await page.evaluate(`document.querySelector('${project} [data-testid="group-label-done"] .count')?.textContent.trim() ?? '0'`)).toBe('0');
      await page.waitFor(`document.querySelector('${live}')`);
      await page.screenshot(join(import.meta.dir, '.artifacts', `merged-pr-asked-${width}.png`));
      // The agent answers with `boite thread done`. Echo reads "question" in the prompt as its cue for a card; skipping it ends the turn.
      // Its answer is unread when the turn ends, so the Done waits for the user's read.
      expect(await page.evaluate<boolean>(`(async () => {
        const client = globalThis.__boiteTest.workspace.active.client, threadId = ${JSON.stringify(threadId)};
        await client.call('agent.done', {threadId});
        let held = false;
        for (let t; !(t = await client.call('threads.get', {threadId})).archived;) {
          if (t.agentDoneAt != null && !held) { held = true; await client.call('threads.markRead', {threadId}); }
          const [question] = await client.call('questions.list', {threadId});
          if (question) await client.call('questions.skip', {threadId, questionId: question.id});
          await new Promise(r => setTimeout(r, 20));
        }
        return held;
      })()`)).toBe(true);
      await page.waitFor(`document.querySelector('${project} [data-testid="group-label-done"] .count')?.textContent.trim() === '1'`);
      const done = `${root} [data-testid="done-thread"][data-thread-id="${threadId}"]`;
      await page.waitFor(`document.querySelector('${done} time') && !document.querySelector('${done} [data-testid="thread-state"]')`);
      await page.waitFor(`document.querySelector('${done} [data-testid="done-thread-pr"]')?.dataset.state === 'MERGED'`);
      await page.settleAnimations();
      await page.screenshot(join(import.meta.dir, '.artifacts', `merged-pr-agent-done-${width}.png`));
      const actionsVisible = `(() => {
        const row = document.querySelector('${done}');
        const time = row.querySelector('time');
        const restore = row.querySelector('[data-testid="done-thread-restore"]');
        const actions = restore.parentElement;
        // A pointer's row trades its time for the buttons where it stands, as a live row does; a touch row keeps both, the time before them.
        const touch = matchMedia('(hover: none), (pointer: coarse)').matches || innerWidth <= 720;
        return getComputedStyle(actions).opacity === '1' && restore.getBoundingClientRect().width > 0
          && (touch ? getComputedStyle(time).opacity === '1' && time.getBoundingClientRect().right <= restore.getBoundingClientRect().left : getComputedStyle(time).opacity === '0');
      })()`;
      await page.evaluate(`document.querySelector('${done} [data-testid="done-thread-open"]').focus()`);
      await page.waitFor(`document.querySelector('${done}').matches(':focus-within') && ${actionsVisible}`);
      if (width >= 720) {
        const point = await page.evaluate<{x:number; y:number}>(`(() => {
          document.activeElement.blur();
          const box = document.querySelector('${done} [data-testid="done-thread-open"]').getBoundingClientRect();
          return {x:box.x + box.width / 2, y:box.y + 12};
        })()`);
        await page.send('Input.dispatchMouseEvent', {type:'mouseMoved', ...point});
        await page.waitFor(`document.querySelector('${done}').matches(':hover') && ${actionsVisible}`);
        await page.screenshot(join(import.meta.dir, '.artifacts', `merged-pr-restore-hover-${width}.png`));
        await page.send('Input.dispatchMouseEvent', {type:'mouseMoved', x:width - 1, y:1});
      } else {
        await page.evaluate('document.activeElement.blur()');
        await page.send('Emulation.setTouchEmulationEnabled', {enabled:true, maxTouchPoints:1});
        await page.waitFor(`matchMedia('(hover: none)').matches && matchMedia('(pointer: coarse)').matches && ${actionsVisible}`);
        await page.screenshot(join(import.meta.dir, '.artifacts', `merged-pr-running-touch-${width}.png`));
      }
      await page.evaluate('document.activeElement.blur()');
      expect(await page.evaluate(`globalThis.__boiteTest.workspace.active.client.call('threads.get', {threadId:${JSON.stringify(threadId)}}).then(t => t.messages.some(m => m.role === 'system' && m.parts.some(p => p.type === 'text' && p.text === 'Put in Done by its agent.')))`)).toBe(true);
    } finally { await page.close(); }
  }, 40_000);
}
