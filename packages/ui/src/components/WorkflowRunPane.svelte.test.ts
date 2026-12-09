import { expect, test } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { WorkflowRun } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { Store } from '../lib/store.svelte';
import { setLocaleSetting } from '../lib/i18n.svelte';
import WorkflowRunPane from './WorkflowRunPane.svelte';

test('pausing a run keeps one button under the pointer, which then names Resume', async () => {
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
    expect(pause.title).toBe('Pause');
    props.run = { ...props.run, status: 'paused' };
    flushSync();
    const resume = target.querySelector<HTMLButtonElement>('[data-testid="workflow-resume"]');
    expect(resume).toBe(pause);
    expect(resume?.title).toBe('Resume');
    expect(resume?.getAttribute('aria-label')).toBe('Resume');
    // In French the button names its action as the other pause buttons do: a bare "Pause" read as English.
    props.run = { ...props.run, status: 'running' };
    await setLocaleSetting('fr');
    flushSync();
    expect(target.querySelector<HTMLButtonElement>('[data-testid="workflow-pause"]')?.title).toBe('Mettre en pause');
  } finally {
    await setLocaleSetting('en');
    await unmount(component); target.remove(); store.detach(); client.close();
  }
});
