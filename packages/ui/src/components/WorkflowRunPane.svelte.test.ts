import { expect, test } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { vi } from 'vitest';
import { confirm } from '../lib/confirm.svelte';
import type { WorkflowRun } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { fakeCore } from '../lib/fake-client/coordination';
import { Store } from '../lib/store.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import WorkflowRunPane from './WorkflowRunPane.svelte';

test('pausing a run keeps one button under the pointer, which then names Resume in words, with no tooltip to go stale', async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [listed] = await client.call('workflows.list', { threadId: 't-trace' });
  const props = $state({ store, run: { ...structuredClone(listed!), status: 'running' as WorkflowRun['status'] }, onback() {} });
  const target = document.createElement('div'); document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props });
  try {
    flushSync();
    const pause = target.querySelector<HTMLButtonElement>('[data-testid="workflow-pause"]')!;
    // Its words are on it, for a phone with no hover; a tooltip shown before the swap kept naming the old action.
    expect(pause.textContent?.trim()).toBe('Pause');
    expect(pause.hasAttribute('title')).toBe(false);
    expect(target.querySelector('[data-testid="workflow-stop"]')?.textContent?.trim()).toBe('Stop');
    props.run = { ...props.run, status: 'paused' };
    flushSync();
    const resume = target.querySelector<HTMLButtonElement>('[data-testid="workflow-resume"]');
    expect(resume).toBe(pause);
    expect(resume?.textContent?.trim()).toBe('Resume');
    expect(resume?.hasAttribute('title')).toBe(false);
    // In French the button names its action as the other pause buttons do: a bare "Pause" read as English.
    props.run = { ...props.run, status: 'running' };
    await setLocaleSetting('fr');
    flushSync();
    expect(target.querySelector<HTMLButtonElement>('[data-testid="workflow-pause"]')?.textContent?.trim()).toBe('Mettre en pause');
  } finally {
    await setLocaleSetting('en');
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});

test("Stop keeps the focus for its confirmation, which closes by itself once the run ended under it", async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [listed] = await client.call('workflows.list', { threadId: 't-trace' });
  const props = $state({ store, run: { ...structuredClone(listed!), status: 'running' as WorkflowRun['status'] }, onback() {} });
  const target = document.createElement('div'); document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props });
  const control = vi.spyOn(store, 'controlWorkflow').mockResolvedValue(true);
  try {
    flushSync();
    const stop = target.querySelector<HTMLButtonElement>('[data-testid="workflow-stop"]')!;
    stop.click();
    // Focused by the click, the dialog hands the focus back to Stop and not to the composer, whose Escape stops the turn.
    expect(document.activeElement).toBe(stop);
    expect(confirm.current?.title).toContain(listed!.name);
    props.run = { ...props.run, status: 'done' };
    flushSync();
    await tick();
    expect(confirm.current).toBeNull();
    expect(control).not.toHaveBeenCalled();
  } finally {
    confirm.answer(false);
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});

test("a paused run's header keeps its worked time, its full name and what tells it apart", async () => {
  const client = new FakeClient({ delayMs: 0, delegationDemo: true });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const [listed] = await client.call('workflows.list', { threadId: 't-trace' });
  const run = structuredClone(listed!);
  const t = Date.now() - 600_000;
  for (const [index, node] of run.nodes.entries()) {
    node.instances = node.instances.slice(0, 1).map(inst => ({ ...inst, status: 'done', startedAt: t + index * 100_000, finishedAt: t + index * 100_000 + 4000 }));
    node.status = node.instances.length ? 'done' : 'waiting';
  }
  const worked = run.nodes.filter(node => node.instances.length).length * 4;
  const name = 'שלום 🚀 ' + 'x'.repeat(120);
  const target = document.createElement('div'); document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props: { store, run: { ...run, name, status: 'paused', createdAt: t - 60_000, finishedAt: null }, onback() {} } });
  try {
    flushSync();
    const meta = target.querySelector('[data-testid="workflow-meta"]')!.textContent!.replace(/\s+/g, ' ');
    expect(meta).toMatch(new RegExp(`·\\s*${worked}s\\s*·`));
    expect(meta).not.toMatch(/·\s*·/);
    const title = target.querySelector<HTMLElement>('[data-testid="workflow-run-name"]')!;
    expect(title.getAttribute('dir')).toBe('auto');
    expect(title.title).toBe(name);
    expect(target.querySelector('[data-testid="workflow-run-id"]')?.textContent).toBe(run.id);
    expect(target.querySelector('[data-testid="workflow-started"]')?.textContent).toMatch(/^started /);
  } finally {
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});

test('a checkpoint that holds says so above the graph with Continue and on its card, and a step that has not started offers Skip', async () => {
  const client = new FakeClient({ delayMs: 0, coreId: 'checkpoint-pane' });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const started = await client.call('workflows.start', { threadId: 't-trace', requestId: 'pane', plan: { name: 'Checkpoint', steps: [
    { id: 'scan', title: 'Scan the lexer', task: 'Scan.', checkpoint: true },
    { id: 'fix', title: 'Fix the lexer', after: ['scan'], task: 'Fix.', checkpoint: true },
  ] } });
  fakeCore('checkpoint-pane')!.workflows.finish(started.id, 'scan');
  const run = await client.call('workflows.get', { threadId: 't-trace', runId: started.id });
  const props = $state({ store, run, onback() {} });
  const target = document.createElement('div'); document.body.append(target);
  const component = mount(WorkflowRunPane, { target, props });
  const control = vi.spyOn(store, 'controlWorkflow').mockResolvedValue(true);
  const card = (id: string) => target.querySelector<HTMLButtonElement>(`[data-testid="workflow-node"][data-node-id="${id}"]`)!;
  try {
    flushSync();
    expect(target.querySelector('[data-testid="workflow-held"]')?.textContent).toContain('Waiting after Scan the lexer. The steps that follow start when the run continues.');
    const header = target.querySelector<HTMLButtonElement>('[data-testid="workflow-held"] [data-testid="workflow-continue"]')!;
    expect(header.textContent?.trim()).toBe('Continue');
    expect(card('scan').querySelector('.outcome')?.textContent).toBe('Waiting to continue');
    header.click();
    expect(control).toHaveBeenLastCalledWith(run, 'continue');

    card('scan').click();
    flushSync();
    expect(target.querySelector('[data-testid="workflow-detail-checkpoint"]')?.textContent).toBe('Checkpoint: the steps after it wait until the run continues');
    expect(target.querySelector('[data-testid="workflow-skip-step"]')).toBeNull();
    target.querySelector<HTMLButtonElement>('[data-testid="workflow-continue-step"]')!.click();
    expect(control).toHaveBeenLastCalledWith(run, 'continue', 'scan');

    target.querySelector<HTMLButtonElement>('[data-testid="workflow-back"]')!.click();
    flushSync();
    card('fix').click();
    store.principal = 'session';
    flushSync();
    expect(target.querySelector('[data-testid="workflow-skip-step"]')).toBeNull();
    store.principal = 'owner';
    flushSync();
    expect(target.querySelector('[data-testid="workflow-continue-step"]')).toBeNull();
    target.querySelector<HTMLButtonElement>('[data-testid="workflow-skip-step"]')!.click();
    expect(control).toHaveBeenLastCalledWith(run, 'skip', 'fix');

    // Skipped on request, the step says so in muted words, not as a failure.
    control.mockRestore();
    await store.controlWorkflow(run, 'skip', 'fix');
    props.run = await client.call('workflows.get', { threadId: 't-trace', runId: run.id });
    flushSync();
    expect(target.querySelector('[data-testid="workflow-skipped"]')?.textContent).toBe('Skipped on request.');
    expect(target.querySelector('[data-testid="workflow-detail"] .error')).toBeNull();
    // Nothing waits any more, but the checkpoint still holds the run's end.
    expect(target.querySelector('[data-testid="workflow-continue"]')).not.toBeNull();
  } finally {
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});
