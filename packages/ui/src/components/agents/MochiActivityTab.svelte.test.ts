import { expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../../test/fake-client';
import { AgentsView, statusOf } from '../../lib/agents.svelte';
import { phoneWidth } from '../../test/phone-width';
import MochiActivityTab from './MochiActivityTab.svelte';

// The day line kept the budget of the mochi shown before until the new one's settings were read, so a mochi with no
// budget said for a moment that it had the previous one's.
test("the Activity tab's day never shows the budget of the mochi shown before", async ({ ready }) => {
  let tab: ReturnType<typeof mount> | null = null;
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const by = (name: string) => view.snapshot!.profiles.find(profile => profile.name === name)!;
    const nova = by('Nova'), mira = by('Mira');
    const props = $state({ store, view, agent: nova, status: statusOf(view.snapshot, nova.id), thread: null });
    tab = mount(MochiActivityTab, { target: document.body, props });
    const day = () => document.querySelector('[data-testid=desk-day]')?.textContent ?? '';
    await vi.waitFor(() => { flushSync(); expect(day()).toContain('$2.00'); });
    props.agent = mira;
    props.status = statusOf(view.snapshot, mira.id);
    flushSync();
    expect(day()).not.toContain('$2.00');
  } finally {
    if (tab) await unmount(tab);
    document.body.innerHTML = '';
  }
});

// A phone held upright lost Give it a task: its panel covers the message box. The panel steps aside for the box instead.
test('a phone gives a mochi a task from its Activity tab: the panel goes and the message box takes the keyboard', async ({ ready }) => {
  let tab: ReturnType<typeof mount> | null = null;
  const restore = phoneWidth();
  const box = Object.assign(document.createElement('textarea'), { value: '' });
  box.dataset.testid = 'composer-input';
  document.body.append(box);
  try {
    const { store } = await ready({ delayMs: 0, agentsDemo: true });
    const view = AgentsView.of(store);
    await view.refresh();
    const idle = view.snapshot!.profiles.find(p => !view.snapshot!.watches.some(w => w.agentId === p.id))!;
    store.panel.open('desk');
    tab = mount(MochiActivityTab, { target: document.body, props: { store, view, agent: idle, status: statusOf(view.snapshot, idle.id), thread: null } });
    flushSync();
    document.querySelector<HTMLButtonElement>('[data-testid=desk-work-start]')!.click();
    await vi.waitFor(() => expect(document.activeElement).toBe(box));
    expect(store.panelOpen).toBe(false);
  } finally {
    restore();
    if (tab) await unmount(tab);
    document.body.innerHTML = '';
  }
});
