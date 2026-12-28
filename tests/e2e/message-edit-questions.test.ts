import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { mkdir, writeFile } from 'node:fs/promises';
import { connect } from '../../packages/core/src/client.ts';
import { BrowserPage } from './lib/cdp.ts';
import { mintPairing, pairingUrlOf, startCore } from './lib/core.ts';
import { ensureProductionUi } from './lib/prod-ui.ts';

const input = '[data-testid=composer-input]';
const send = '[data-testid=composer-send]';
const captures = process.env.BOITE_E2E_CAPTURE_DIR ?? join(import.meta.dir, '.artifacts');

async function capture(page: BrowserPage, name: string): Promise<void> {
  await page.settleAnimations();
  await page.screenshot(join(captures, name));
}

test('desktop and paired phone replace an edited message and silently skip a question', async () => {
  ensureProductionUi();
  const core = await startCore();
  const client = await connect(core.url, core.token);
  let page: BrowserPage | undefined;
  try {
    await client.call('brain.configure', { path: null, enabled: false, boiteGuide: false });
    await client.call('settings.set', { asyncQuestions: false });
    const cwd = join(core.dataDir, 'workspace');
    await mkdir(cwd);
    await writeFile(join(cwd, 'app.ts'), 'keep this code');
    const project = await client.call('projects.add', { path: cwd, name: 'Workspace' });
    const account = (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    for (const mobile of [false, true]) {
      const thread = await client.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Review changes' });
      await client.call('threads.subscribe', { threadId: thread.id });
      const run = async (prompt: string) => {
        const finished = client.next('turn.finished', turn => turn.threadId === thread.id);
        await client.call('turns.start', { threadId: thread.id, prompt });
        await finished;
      };
      await run('Keep this request');
      const kept = (await client.call('threads.get', { threadId: thread.id })).messages.map(message => message.id);
      await run('Original request');
      await run('Later request');
      const old = await client.call('threads.get', { threadId: thread.id });
      page = await BrowserPage.launch({ url: mobile ? await mintPairing(core) : pairingUrlOf(core), windowSize: { width: 1280, height: 900 } });
      await page.waitFor('document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      await page.evaluate("localStorage.setItem('boite.locale', 'fr'); localStorage.setItem('boite.theme', 'dark')");
      await page.send('Page.reload', {});
      await page.waitFor('document.documentElement.lang === "fr" && document.querySelector("[data-testid=status-connection]")?.dataset.state === "ready"');
      await page.click(`[data-thread-id="${thread.id}"]`);
      await page.waitFor('document.querySelectorAll("[data-testid=message-edit]").length === 3');
      if (mobile) {
        await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
        await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
      }
      await page.waitFor(`matchMedia('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)').matches === ${mobile} && [...document.querySelectorAll('[data-testid=message-edit]')].at(-1)?.getBoundingClientRect().height > 0`);
      await capture(page, `message-targets-${mobile ? 'phone' : 'desktop'}.png`);
      if (mobile) {
        const targets = await page.evaluate<{ editWidth: boolean; editHeight: boolean; inputHeight: number }>(`(() => {
          const edit = [...document.querySelectorAll('[data-testid=message-edit]')].at(-1);
          const input = document.querySelector('[data-testid=composer-input]');
          const rect = edit.getBoundingClientRect();
          const x = rect.left + rect.width / 2, y = rect.top + rect.height / 2;
          const hits = (dx, dy) => edit.contains(document.elementFromPoint(x + dx, y + dy));
          return {
            editWidth: hits(-21.5, 0) && hits(21.5, 0),
            editHeight: hits(0, -21.5) && hits(0, 21.5),
            inputHeight: input.getBoundingClientRect().height,
          };
        })()`);
        expect(targets).toEqual({ editWidth: true, editHeight: true, inputHeight: expect.any(Number) });
        expect(targets.inputHeight).toBeGreaterThanOrEqual(44);
      }
      await page.evaluate('Array.from(document.querySelectorAll("[data-role=user]")).find(row => row.querySelector("[data-testid=text-part]")?.textContent === "Original request").querySelector("[data-testid=message-edit]").click()');
      await page.waitFor('document.querySelector("[data-testid=composer-editing]") && document.querySelector("[data-testid=composer-input]").value === "Original request"');
      await page.evaluate('document.querySelector("[data-testid=composer-input]").focus(); document.querySelector("[data-testid=composer-input]").select()');
      await page.send('Input.insertText', { text: 'Changed request' });
      await page.waitFor('document.querySelector("[data-testid=composer-input]").value === "Changed request"');
      await capture(page, `message-edit-${mobile ? 'phone' : 'desktop'}.png`);
      const finished = client.next('turn.finished', turn => turn.threadId === thread.id);
      await page.click(send);
      await finished;
      await page.waitFor('!document.querySelector("[data-testid=composer-editing]") && document.querySelector("[data-testid=composer-input]").value === ""');
      const replaced = await client.call('threads.get', { threadId: thread.id });
      expect(replaced.messages.slice(0, kept.length).map(message => message.id)).toEqual(kept);
      expect(replaced.turns).toHaveLength(2);
      expect(replaced.messages.slice(kept.length).some(message => old.messages.some(previous => previous.id === message.id))).toBe(false);
      // The edit is sent by the page, so it keeps the web app as its origin: a phone or a browser by viewport.
      expect(replaced.messages.filter(message => message.role === 'user').at(-1)?.parts).toEqual([{ type: 'text', text: 'Changed request', sentFrom: { client: 'pwa', device: expect.any(String), language: 'fr' } }]);
      const reply = replaced.messages.filter(message => message.role === 'assistant').at(-1)!.parts.filter(part => part.type === 'text').map(part => part.text).join('');
      expect(reply).toContain('Changed request');
      expect(reply).not.toContain('Original request');
      expect(reply).not.toContain('Later request');
      await capture(page, `message-replaced-${mobile ? 'phone' : 'desktop'}.png`);

      const question = 'Dans le projet de démonstration, souhaitez-vous conserver le menu actuel ou essayer la nouvelle navigation ?';
      const under = 'Si vous choisissez la nouvelle version, quels écrans faut-il vérifier en premier ?';
      await client.call('questions.ask', { threadId: thread.id, text: `${question} ${under}` });
      const replyInput = mobile ? '[data-testid=question-input]' : input;
      const replySend = mobile ? '[data-testid=question-submit]' : send;
      const expand = '[data-testid=activity-question-toggle][aria-expanded=false]';
      if (mobile) await page.click(expand);
      else await page.waitFor('document.querySelector("[data-testid=composer-reply]")');
      expect(await page.text('[data-testid=activity-question] [data-testid=question-text]')).toBe(question);
      expect((await page.text('[data-testid=activity-question] [data-testid=question-body]')).trim()).toBe(under);
      expect(await page.evaluate('document.querySelectorAll("[data-testid=question-text]").length')).toBe(1);
      if (!mobile) expect(await page.evaluate('document.querySelector("[data-testid=activity-question] [data-testid=question-reply-hint], [data-testid=activity-question] [data-testid=question-submit]")')).toBeNull();
      // The model chip stays named while the box answers: the next turn runs on it. Send names the reply.
      expect(await page.evaluate('!!document.querySelector("[data-testid=composer-picker]")')).toBe(true);
      expect((await page.text(replySend)).trim()).toBe('Répondre');
      // The question is attached to the top of the composer card, over the field it is answered in.
      expect(await page.evaluate('(() => { const decision = document.querySelector("[data-testid=thread-decision]"); const card = decision.getBoundingClientRect(); const shell = decision.closest("[data-testid=composer]")?.getBoundingClientRect(); const field = document.querySelector("[data-testid=composer-input]").getBoundingClientRect(); return !!shell && card.top >= shell.top - 0.5 && card.left >= shell.left - 0.5 && card.right <= shell.right + 0.5 && card.bottom <= field.top && document.documentElement.scrollWidth <= innerWidth; })()')).toBe(true);
      await capture(page, `question-answer-${mobile ? 'phone' : 'desktop'}.png`);
      const clip = await page.evaluate<{ x: number; y: number; width: number; height: number; scale: number }>('(() => { const r = document.querySelector("[data-testid=composer]").getBoundingClientRect(); return {x:r.x, y:r.y, width:r.width, height:r.height, scale:1}; })()');
      const detail = await page.send('Page.captureScreenshot', { format: 'png', clip }) as { data: string };
      await writeFile(join(captures, `question-detail-${mobile ? 'phone' : 'desktop'}.png`), Buffer.from(detail.data, 'base64'));
      // Folding the question sets it aside: the box sends ordinary messages again.
      await page.click('[data-testid=activity-question-toggle]');
      await page.waitFor('!document.querySelector("[data-testid=composer-reply]") && document.querySelector("[data-testid=composer-picker]")');
      expect(await client.call('questions.list', { threadId: thread.id })).toHaveLength(1);
      // Folded, the question is its head alone; opened again, it offers to answer in writing.
      await page.click(expand);
      if (!mobile) {
        await page.click('[data-testid=question-write]');
        await page.waitFor('document.querySelector("[data-testid=composer-reply]")');
      }
      await page.type(replyInput, 'Oui, vérifiez les réglages.');
      if (mobile) expect(await page.evaluate('document.querySelector("[data-testid=composer-input]").value')).toBe('');
      const answered = client.next('turn.finished', turn => turn.threadId === thread.id);
      await page.click(replySend);
      await answered;
      await page.waitFor('!document.querySelector("[data-testid=composer-reply]") && document.querySelector("[data-testid=composer-picker]")');
      expect(await client.call('questions.list', { threadId: thread.id })).toEqual([]);
      const afterAnswer = await client.call('threads.get', { threadId: thread.id });
      expect(afterAnswer.messages.filter(message => message.role === 'user').at(-1)?.parts).toEqual([{ type: 'text', text: `> ${question} ${under}\n\nOui, vérifiez les réglages.` }]);

      await client.call('questions.ask', { threadId: thread.id, text: 'Which file should be checked first?', options: ['Parser', 'Renderer'] });
      if (mobile) await page.click(expand);
      await page.waitFor('document.querySelector("[data-testid=question-skip]")');
      expect(await page.evaluate('document.querySelector("[data-testid=question-skip]").disabled')).toBe(false);
      await capture(page, `question-skip-${mobile ? 'phone' : 'desktop'}.png`);
      await page.click('[data-testid=question-skip]');
      await page.waitFor('!document.querySelector("[data-testid=activity-question]")');
      expect(await client.call('questions.list', { threadId: thread.id })).toEqual([]);
      const skipped = await client.call('threads.get', { threadId: thread.id });
      expect(skipped.status).toBe('idle');
      expect(skipped.turns).toEqual(afterAnswer.turns);
      expect(skipped.messages.filter(message => message.role === 'user')).toEqual(afterAnswer.messages.filter(message => message.role === 'user'));
      expect(page.errors()).toEqual([]);
      await page.close(); page = undefined;
    }
  } finally {
    try { await page?.close(); } finally { client.close(); await core.stop(); }
  }
}, 120_000);
