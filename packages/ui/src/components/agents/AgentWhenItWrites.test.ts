import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { agentMorningRoutine, type AgentProfile } from '@boite/contracts';
import { AgentsView } from '../../lib/agents.svelte';
import { FakeClient } from '../../lib/fake-client';
import { Store } from '../../lib/store.svelte';
import { strings } from '../../lib/strings';
import AgentEditor from './AgentEditor.svelte';

let component: ReturnType<typeof mount> | undefined;
const opened: { store: Store; client: FakeClient }[] = [];
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);
const settle = async () => { for (let index = 0; index < 30; index += 1) { await Promise.resolve(); flushSync(); } };

afterEach(async () => {
  if (component) await unmount(component);
  component = undefined;
  for (const { store, client } of opened) { client.close(); store.detach(); }
  opened.length = 0;
  document.body.innerHTML = '';
});

/** A mochi's settings as its sheet shows them, on the in-memory client. */
async function setup() {
  const store = new Store();
  const client = new FakeClient({ delayMs: 0 });
  store.attach(client);
  await store.connect();
  opened.push({ store, client });
  const agent = await client.call('agents.profile.save', { value: { name: 'Mira', domain: '', instructions: '', avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' } } });
  await client.settled();
  const view = AgentsView.of(store);
  await view.refresh();
  component = mount(AgentEditor, { target: document.body, props: { view, record: agent, embedded: true, ondone: () => {}, oncancel: () => {} } });
  await settle();
  const stored = () => view.snapshot!.profiles.find(p => p.id === agent.id) as AgentProfile;
  const brief = () => agentMorningRoutine(view.snapshot!.routines, agent.id);
  return { client, view, agent, stored, brief };
}

async function pick(testid: string, value: string) {
  one<HTMLButtonElement>(testid)!.click();
  flushSync();
  document.querySelector<HTMLButtonElement>(`[data-testid="${testid}-menu"] [data-value="${value}"]`)!.click();
  await settle();
}

test('When it writes to you saves Notify me, Watch and the morning brief at once, and the identity form saves nothing for them', async () => {
  const { client, stored, brief } = await setup();
  const labels = strings.agents.writes;
  expect(one('agent-writes')!.textContent).toContain(labels.title);
  expect(one('agent-notify')!.textContent).toContain(labels.notifyModes['when-needed']);
  expect(one('agent-watch')!.textContent).toContain(labels.watchOwn);
  // A new mochi starts with its brief on at 9:00.
  expect(one<HTMLInputElement>('agent-morning')!.checked).toBe(true);
  expect(one<HTMLInputElement>('agent-morning-time')!.value).toBe('09:00');
  const call = vi.spyOn(client, 'call');
  const saves = (method: string) => call.mock.calls.filter(([name]) => name === method);

  await pick('agent-notify', 'each-step');
  await vi.waitFor(() => expect(stored().notify).toBe('each-step'));
  await pick('agent-watch', '30');
  await vi.waitFor(() => expect(stored().watchMinutes).toBe(30));
  await settle();
  expect(one('agent-notify')!.textContent).toContain(labels.notifyModes['each-step']);
  expect(one('agent-watch')!.textContent).toContain('30');
  expect(saves('agents.profile.save')).toHaveLength(2);

  // Off keeps the routine and its time; the identity form's autosave does not run for the switch.
  const made = brief()!;
  one<HTMLInputElement>('agent-morning')!.click();
  await vi.waitFor(() => expect(brief()).toMatchObject({ id: made.id, enabled: false }));
  await settle();
  expect(one<HTMLInputElement>('agent-morning-time')!.disabled).toBe(true);
  one<HTMLInputElement>('agent-morning')!.click();
  await vi.waitFor(() => expect(brief()!.enabled).toBe(true));
  await settle();
  const time = one<HTMLInputElement>('agent-morning-time')!;
  time.value = '07:15';
  time.dispatchEvent(new Event('change', { bubbles: true }));
  await vi.waitFor(() => expect(brief()).toMatchObject({ id: made.id, enabled: true, schedule: { kind: 'daily', time: '07:15' } }));
  await settle();
  expect(saves('agents.routine.save')).toHaveLength(3);
  expect(saves('agents.profile.save')).toHaveLength(2);
  expect(stored()).toMatchObject({ name: 'Mira', notify: 'each-step', watchMinutes: 30 });
});
