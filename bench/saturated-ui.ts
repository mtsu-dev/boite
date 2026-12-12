/**
 * bun bench/saturated-ui.ts --throttle=6 --probe-delay=800 --runs=5 [--capture]
 * A temporary core serves the production UI. Only the renderer is throttled.
 * Eight model reads and the following thread open share one real connection.
 */
import assert from 'node:assert/strict';
import { mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import type { CoreClient } from '../packages/core/src/client.ts';
import { startTestCore, type TestCore } from '../packages/core/test/harness.ts';
import { BrowserPage } from '../tests/e2e/lib/cdp.ts';
import { ensureProductionUi } from '../tests/e2e/lib/prod-ui.ts';
import { median, percentile } from './lib/report.ts';

const { values } = parseArgs({ options: {
  throttle: { type: 'string', default: '6' }, 'probe-delay': { type: 'string', default: '800' },
  runs: { type: 'string', default: '5' }, capture: { type: 'boolean' },
} });
const rate = Number(values.throttle), delay = Number(values['probe-delay']), runs = Number(values.runs);
assert(Number.isSafeInteger(rate) && rate >= 1, '--throttle must be a positive integer');
assert(Number.isSafeInteger(delay) && delay >= 0, '--probe-delay must be a nonnegative integer');
assert(Number.isSafeInteger(runs) && runs >= 1, '--runs must be a positive integer');
const captures = join(import.meta.dir, '../tests/e2e/.artifacts/saturated');
const providerId = 'bench-acp';

async function seed(harness: TestCore, client: CoreClient) {
  const { dataDir, core } = harness;
  const wrapper = join(dataDir, 'slow.ts');
  writeFileSync(wrapper, `await Bun.sleep(${delay});\nawait import(${JSON.stringify(resolve(import.meta.dir, '../packages/core/test/fixtures/acp-agent.ts'))});`);
  const profile = { detect: {}, executable: [{ kind: 'path', value: 'bun' }], isolation: {}, launch: { args: [wrapper] } };
  mkdirSync(join(dataDir, 'providers'), { recursive: true });
  writeFileSync(join(dataDir, 'providers', providerId + '.json'), JSON.stringify({
    id: providerId, schemaVersion: 1, name: 'Bench ACP', shortName: 'ACP', protocol: 'acp',
    roots: ['{isolationDir}'], profiles: { windows: profile, linux: profile, macos: profile },
    auth: { kind: 'none' }, models: [{ id: 'default', name: 'Agent default', default: true }],
    capabilities: { approvals: true, hooks: false, checkpoint: false, images: true, planMode: false, resume: true },
  }));
  await client.call('providers.reload', {});
  const accounts = await client.call('accounts.list', {});
  const acp = accounts.find(row => row.providerId === providerId);
  const echo = accounts.find(row => row.providerId === 'echo');
  assert(acp && echo, 'both fixture providers must have an account');
  const projects: { id: string }[] = [];
  for (let n = 0; n < 6; n++) {
    const path = join(dataDir, 'projects', String(n));
    mkdirSync(path, { recursive: true });
    projects.push(await client.call('projects.add', { path, name: `Workspace ${n + 1}` }));
  }
  async function thread(title: string, count: number, project: number, agent = echo!) {
    const { id } = await client.call('threads.create', {
      projectId: projects[project]!.id, accountId: agent.id, providerId: agent.providerId, title,
      ...(agent === acp ? { model: 'fake-fast' } : {}),
    });
    const first = Date.now() - count * 1000;
    for (let n = 0; n < count / 2; n++) {
      const turnId = `${id}-turn-${n}`, at = first + n * 2000;
      core.journal.putTurn({ id: turnId, threadId: id, status: 'done', queuedAt: at, startedAt: at, finishedAt: at + 900, usage: null, error: null });
      core.journal.putMessage({ id: turnId + '-ask', threadId: id, turnId, role: 'user', state: 'complete',
        createdAt: at, parts: [{ type: 'text', text: `Check step ${n + 1} of ${title}.` }] });
      core.journal.putMessage({ id: turnId + '-answer', threadId: id, turnId, role: 'assistant', state: 'complete',
        createdAt: at + 800, parts: [
          { type: 'tool', toolId: turnId + '-tool', name: 'read_file', input: { path: `src/cache-${n}.ts` }, output: 'export const limit = 16;', status: 'done' },
          { type: 'text', text: [
            `### ${title}, step ${n + 1}`,
            'I checked **the queue** and the `dispatch` callback for contention.',
            '- Checked queue depth\n- Inspected [the report](https://example.com/report)\n- Measured the cost of each handler',
            `| Stage | Calls | Duration |\n| --- | ---: | ---: |\n| Read | ${n + 1} | 12 ms |\n| Write | 2 | 4 ms |`,
            '```ts\nfunction sum(items: number[]) {\n  let total = 0;\n  for (const item of items) total += item;\n  return total;\n}\n```',
            `> Verified ${title} (${n + 1}/${count / 2})`,
          ].join('\n\n') },
        ] });
    }
    return { id, marker: `Verified ${title} (${count / 2}/${count / 2})` };
  }
  for (let i = 0; i < 56; i++) await thread(`Background task ${i + 1}`, 6, i % 6);
  await client.call('providers.probe', { providerId, accountId: acp.id });
  return {
    a: await thread('Checkout', 50, 0), b: await thread('Inventory', 50, 1),
    long: await thread('Daily report', 120, 2), agent: await thread('Model choices', 50, 3, acp),
    accountId: acp.id,
  };
}

/** Runs in the renderer. Sample after each frame, never between the click and Svelte's commit. */
function install() {
  const frame = () => new Promise<void>(resolve => requestAnimationFrame(() => setTimeout(resolve, 0)));
  const find = (selector: string) => document.querySelector<HTMLElement>(selector);
  const trigger = '[data-testid=composer-picker]';
  const timeline = '[data-testid=timeline]';
  const panel = '[data-testid=composer-picker-menu]';
  async function click(selector: string, ready: () => boolean) {
    const button = find(selector);
    if (!button || button.matches(':disabled')) throw new Error('Unavailable: ' + selector);
    const start = performance.now();
    button.click();
    do {
      await frame();
      if (ready()) return performance.now() - start;
    } while (performance.now() - start < 15000);
    throw new Error('No result from ' + selector);
  }
  return {
    async visit(id: string, marker: string) {
      const start = performance.now();
      const firstPaintMs = await click('[data-thread-id="' + id + '"]', () => !!find(timeline)?.textContent?.includes(marker));
      const box = find(timeline)!;
      const animatingNodes = Array.from(box.querySelectorAll('.message, .paragraph')).filter(node =>
        node.getAnimations().some(animation => animation.playState === 'running')).length;
      let top = box.scrollTop, height = box.scrollHeight, settledMs = firstPaintMs, scrollJumps = 0;
      for (let stable = 0; stable < 3;) {
        await frame();
        if (!box.isConnected || !box.textContent?.includes(marker)) throw new Error('Lost ' + marker);
        if (performance.now() - start > 15000) throw new Error('Unstable ' + marker);
        if (Math.abs(top - box.scrollTop) > 2 || Math.abs(height - box.scrollHeight) > 2) {
          scrollJumps++;
          settledMs = performance.now() - start;
          stable = 0;
        } else stable++;
        top = box.scrollTop;
        height = box.scrollHeight;
      }
      return { firstPaintMs, settledMs, scrollJumps, animatingNodes };
    },
    open: () => click(trigger, () => !!find(panel + ' [data-model="fake-smart"]:enabled')),
    refresh: () => click('[data-testid=picker-refresh]', () => !!find('[data-testid=picker-probing]')),
    pick: (smart: boolean) => click(panel + (smart ? ' [data-model="fake-smart"]' : ' [data-model="fake-fast"]'),
      () => find(trigger)?.getAttribute('aria-expanded') === 'false' && !!find(trigger)?.textContent?.includes(smart ? 'Smart' : 'Fast')),
    async type() {
      const field = document.querySelector<HTMLTextAreaElement>('[data-testid=composer-input]')!;
      field.focus();
      const text = 'check latest changes';
      const start = performance.now();
      for (const data of text) {
        field.value += data;
        field.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertText', data }));
        await frame();
      }
      const totalMs = performance.now() - start;
      if (field.value !== text) throw new Error('Composer lost input');
      return { totalMs, perKeyMs: totalMs / text.length };
    },
  };
}

type Visit = Awaited<ReturnType<ReturnType<typeof install>['visit']>>;
function summarize(visits: Visit[]) {
  const column = (key: keyof Visit) => visits.map(visit => visit[key]);
  return { firstPaintMs: median(column('firstPaintMs')), settledMs: median(column('settledMs')),
    p95Ms: percentile(column('settledMs'), .95), animatingNodes: Math.max(...column('animatingNodes')),
    scrollJumps: Math.max(...column('scrollJumps')) };
}

async function measure(page: BrowserPage, client: CoreClient, data: Awaited<ReturnType<typeof seed>>) {
  await page.waitFor(`document.querySelector('[data-thread-id="${data.agent.id}"]')`, 30000);
  await page.send('Emulation.setCPUThrottlingRate', { rate });
  await page.evaluate(`window.bench = (${install.toString()})(); void 0`);
  const visit = ({ id, marker }: typeof data.a) => page.evaluate<Visit>(`bench.visit(${JSON.stringify(id)}, ${JSON.stringify(marker)})`);
  const open = async () => {
    await page.waitFor('!document.querySelector("[data-testid=composer-picker-menu]")');
    return page.evaluate<number>('bench.open()');
  };
  const pick = async (smart: boolean) => {
    const model = smart ? 'fake-smart' : 'fake-fast';
    const [ms] = await Promise.all([
      page.evaluate<number>(`bench.pick(${smart})`),
      client.next('thread.updated', row => row.id === data.agent.id && row.model === model, 15000),
    ]);
    return ms;
  };
  const coldAcp50 = await visit(data.agent);
  const openColdMs = await open();
  const pickOnThreadFirstMs = await pick(true);
  await open();
  await page.evaluate('bench.refresh()');
  const pickWhileProbingMs = await pick(false);
  const opens = [], picks = [];
  for (let i = 0; i < runs; i++) {
    opens.push(await open());
    picks.push(await pick(i % 2 === 0));
  }
  const cold50 = await visit(data.a), cold120 = await visit(data.long), cold50b = await visit(data.b);
  const a = [], long = [];
  for (let i = 0; i < runs; i++) {
    a.push(await visit(data.a));
    long.push(await visit(data.long));
  }
  const typing20Chars = await page.evaluate('bench.type()');
  if (values.capture) {
    mkdirSync(captures, { recursive: true });
    await page.settleAnimations();
    await page.screenshot(join(captures, 'desktop.png'));
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, mobile: true, deviceScaleFactor: 1 });
    await page.waitFor('document.querySelector("[data-testid=timeline]")?.clientWidth <= 390');
    await page.settleAnimations();
    await page.screenshot(join(captures, 'phone.png'));
  }
  assert.deepEqual(page.errors(), []);
  return {
    openColdMs, pickOnThreadFirstMs, pickWhileProbingMs, openWarmMedianMs: median(opens),
    switchWarmMedianMs: median(picks), switchWarmP95Ms: percentile(picks, .95),
    coldAcp50, cold50, cold120, cold50b, cached50: summarize(a), cached120: summarize(long), typing20Chars,
  };
}

ensureProductionUi();
const harness = await startTestCore();
try {
  const client = await harness.connect();
  const data = await seed(harness, client);
  const probes = Array.from({ length: 8 }, () => client.call('providers.probe', { providerId, accountId: data.accountId, refresh: true }));
  const start = performance.now();
  const thread = await client.call('threads.get', { threadId: data.a.id });
  const threadBehindProbesMs = performance.now() - start;
  assert.equal(thread.messages.at(-1)?.id, data.a.id + '-turn-24-answer');
  for (const result of await Promise.all(probes)) assert(result.models.some(row => row.id === 'fake-smart'));
  const page = await BrowserPage.launch({ url: `${harness.url}/?token=${harness.token}`, windowSize: { width: 1440, height: 900 } });
  try {
    const metrics = await measure(page, client, data);
    console.log(JSON.stringify({ date: new Date().toISOString(), rate, delay, runs, threadBehindProbesMs, ...metrics }));
  } finally { await page.close(); }
} finally { await harness.stop(); }
