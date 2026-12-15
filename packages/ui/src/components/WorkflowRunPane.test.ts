import { expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { FakeClient } from '../lib/fake-client';
import { fakeCore } from '../lib/fake-client/coordination';
import { Store } from '../lib/store.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import WorkflowRunPane from './WorkflowRunPane.svelte';

test('the workflow distinguishes partial, unknown and measured zero usage', async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [run] = await client.call('workflows.list', { threadId: 't-trace' });
  const review = run!.nodes.find(node => node.id === 'review')!;
  Object.assign(review.instances[0]!, { effort: 'high', usage: { inputTokens: 100, outputTokens: 20, cacheReadTokens: 200, cacheWriteTokens: 30, costUsdEquivalent: null } });
  Object.assign(review.instances[1]!, { effort: 'high', usage: { inputTokens: 10, outputTokens: 5, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null } });
  run!.usage = { inputTokens: 110, outputTokens: 25, cacheReadTokens: 200, cacheWriteTokens: 30, costUsdEquivalent: null };
  const target = document.createElement('div'); document.body.append(target);
  let component = mount(WorkflowRunPane, { target, props: { store, run: run!, onback() {} } });
  try {
    flushSync();
    expect(target.querySelector('[data-node-id="review"]')?.textContent).toContain('Sonnet 5.5');
    expect(target.querySelector('[data-node-id="review"] [data-testid="workflow-context"]')?.textContent?.trim()).toBe('Light');
    expect(target.querySelector('[data-node-id="review"] [data-testid="workflow-effort"]')?.textContent).toBe('High');
    expect(target.querySelector('[data-node-id="review"] [data-testid="workflow-node-tokens"]')?.textContent).toBe('365 tokens (partial)');
    expect(target.querySelector('[data-testid="workflow-meta"]')?.textContent).toContain('365 tokens (partial)');
    target.querySelector<HTMLButtonElement>('[data-node-id="review"]')!.click();
    flushSync();
    expect(target.querySelector('[data-testid="workflow-instance"]:last-child')?.textContent).toContain('Tokens unknown');
    await unmount(component);
    const empty = structuredClone(run!); empty.usage = { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null };
    for (const node of empty.nodes) for (const instance of node.instances) instance.usage = null;
    component = mount(WorkflowRunPane, { target, props: { store, run: empty, onback() {} } });
    flushSync();
    expect(target.querySelector('[data-testid="workflow-meta"]')?.textContent).toContain('Tokens unknown');
    await unmount(component);
    for (const node of empty.nodes) for (const instance of node.instances) instance.usage = empty.usage;
    component = mount(WorkflowRunPane, { target, props: { store, run: empty, onback() {} } });
    flushSync();
    expect(target.querySelector('[data-testid="workflow-meta"]')?.textContent).toContain('0 tokens');
  } finally {
    await unmount(component); target.remove(); store.detach(); client.close();
  }

});

test.each([false, true])('the waiting reviewer keeps prior usage (partial: %s) and shows the requested model and effort', async partial => {
  const coreId = 'workflow-run-pane';
  const client = new FakeClient({ coreId, delayMs: 0, delegationDemo: true, loopDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  await store.probeModels('claude', 'a-claude-main');
  let [run] = await client.call('workflows.list', { threadId: 't-trace' });
  if (partial) {
    const review = run!.nodes.find(node => node.id === 'review')!;
    const child = fakeCore(coreId)!.thread(review.previous![0]!.threadId!);
    child.turns.push({ ...child.turns[0]!, id: 'unmeasured-review', usage: null });
    run = await client.call('workflows.get', { threadId: 't-trace', runId: run!.id });
  }
  Object.assign(run!.plan.steps.find(step => step.id === 'review')!, { model: 'claude/claude-sonnet-5-5', effort: 'high' });
  const target = document.createElement('div');
  document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props: { store, run: run!, onback() {} } });
  try {
    flushSync();
    const reviewer = target.querySelector('[data-node-id="review"]');
    expect(reviewer?.querySelector('[role="img"]')?.getAttribute('aria-label')).toBe('Claude');
    expect(reviewer?.textContent).toContain('Sonnet 5.5');
    expect(reviewer?.querySelector('[data-testid="workflow-effort"]')?.textContent).toBe('High');
    expect(reviewer?.textContent).toContain('Requested');
    const suffix = partial ? ' (partial)' : '';
    expect(reviewer?.querySelector('[data-testid="workflow-node-tokens"]')?.textContent).toBe(`4.3K tokens${suffix}`);
    expect(target.querySelector('[data-testid="workflow-meta"]')?.textContent).toContain(`17.3K tokens${suffix}`);
  } finally {
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});

test("a stopped or failed run reads its core reason in the app's language, and its failure offers Retry in words", async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [listed] = await client.call('workflows.list', { threadId: 't-trace' });
  const step = listed!.nodes[0]!;
  const stopped = { ...structuredClone(listed!), status: 'stopped' as const, error: 'Stopped' };
  const failed = { ...structuredClone(listed!), status: 'failed' as const, error: `${step.title}: output: the answer has no \`\`\`json block` };
  failed.nodes[0]!.status = 'failed';
  const target = document.createElement('div'); document.body.append(target);
  await setLocaleSetting('fr');
  let component = mount(WorkflowRunPane, { target, props: { store, run: stopped, onback() {} } });
  try {
    flushSync();
    expect(target.querySelector('[data-testid="workflow-error"]')?.textContent).toContain('Arrêté à votre demande.');
    expect(target.querySelector('[data-testid="workflow-error"]')?.textContent).not.toContain('Stopped');
    // The banner scrolls with the graph's cards rather than standing pinned over them.
    expect(target.querySelector('[data-testid="workflow-graph"] [data-testid="workflow-error"]')).not.toBeNull();
    await unmount(component);
    component = mount(WorkflowRunPane, { target, props: { store, run: failed, onback() {} } });
    flushSync();
    const banner = target.querySelector('[data-testid="workflow-error"]')?.textContent ?? '';
    // The sentence names the fields the step's output shape expects, so the user knows what was missing.
    expect(banner).toContain(`${step.title} : Sa réponse ne contenait pas de résultat au format attendu, avec files.`);
    expect(banner).not.toContain('```');
    expect(target.querySelector('[data-testid="workflow-error-retry"]')?.textContent?.trim()).toBe('Relancer');
  } finally {
    await setLocaleSetting('en');
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});

test("a loop's step opens its detail, with the condition and the last round's execution beside this one's", async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true, loopDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [run] = await client.call('workflows.list', { threadId: 't-trace' });
  const review = run!.nodes.find(node => node.id === 'review')!;
  review.round = 2;
  review.instances = [{ ...review.previous![0]!, status: 'failed', output: null, error: 'output: the answer has no ```json block' }];
  review.previous = [{ ...review.previous![0]!, status: 'done', output: null, result: 'Two changes are needed.' }];
  const target = document.createElement('div'); document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props: { store, run: run!, onback() {} } });
  try {
    flushSync();
    target.querySelector<HTMLButtonElement>('[data-node-id="review"]')!.click();
    flushSync();
    const detail = target.querySelector('[data-testid="workflow-detail"]');
    expect(detail?.textContent).toContain('until review.verdict = "APPROVE"');
    const rows = [...target.querySelectorAll<HTMLButtonElement>('[data-testid="workflow-instance"]')];
    expect(rows.map(row => row.dataset.round)).toEqual(['2', '1']);
    expect(rows[1]!.textContent).toContain('Round 1 of 3');
    // Named as the header names the step, not by its raw id.
    expect(rows[0]!.textContent).toContain(review.title);
    expect(detail?.textContent).toContain('Its answer did not include a result in the expected format, with verdict, notes.');
    rows[1]!.click();
    flushSync();
    // An answer with no structured output still shows, as its text.
    expect(target.querySelector('[data-testid="workflow-result"]')?.textContent).toContain('Two changes are needed.');
    // One Tab stop, the chosen execution; the arrows, Home and End pick and move the keyboard with the pick.
    const options = () => [...target.querySelectorAll<HTMLButtonElement>('[data-testid="workflow-instance"]')];
    expect(options().map(row => row.tabIndex)).toEqual([-1, 0]);
    const key = async (name: string) => { document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true })); flushSync(); await Promise.resolve(); };
    options()[1]!.focus();
    await key('Home');
    expect(options()[0]!.getAttribute('aria-selected')).toBe('true');
    expect(document.activeElement).toBe(options()[0]);
    await key('ArrowDown');
    expect(document.activeElement).toBe(options()[1]);
    await key('ArrowUp');
    await key('End');
    expect(options()[1]!.getAttribute('aria-selected')).toBe('true');
    // Escape goes back to the plan, as the arrow at the top does.
    await key('Escape');
    expect(target.querySelector('[data-testid="workflow-detail"]')).toBeNull();
  } finally {
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});

test('a step stopped before it ran reads as not started, its card saying so without a tap', async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [listed] = await client.call('workflows.list', { threadId: 't-trace' });
  const run = { ...structuredClone(listed!), status: 'stopped' as const, error: 'Stopped' };
  const last = run.nodes.at(-1)!;
  const waiting = run.nodes.at(-2)!;
  const t = Date.now() - 30_000;
  Object.assign(last, { status: 'stopped', error: 'Stopped', startedAt: t, finishedAt: t + 21_000,
    instances: [{ ...(run.nodes.flatMap(node => node.instances)[0]!), key: last.id, label: '', threadId: null, status: 'stopped', error: 'Stopped', startedAt: null, finishedAt: t + 21_000 }] });
  Object.assign(waiting, { status: 'waiting', error: null, instances: [], startedAt: null, finishedAt: null });
  const target = document.createElement('div'); document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props: { store, run, onback() {} } });
  try {
    flushSync();
    expect(target.querySelector(`[data-node-id="${waiting.id}"]`)?.textContent).toContain('Waiting');
    const card = target.querySelector<HTMLButtonElement>(`[data-node-id="${last.id}"]`)!;
    expect(card.textContent).toContain('Stopped on request.');
    expect(card.querySelector('[data-testid="agent-elapsed"]')).toBeNull();
    card.click();
    flushSync();
    const detail = target.querySelector('[data-testid="workflow-detail"]')!;
    expect(detail.querySelector('.error')).toBeNull();
    expect(detail.querySelector('[data-testid="agent-elapsed"]')).toBeNull();
    expect(detail.textContent).toContain('Not started yet.');
  } finally {
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});
