import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { AgentProfile, AgentRights as Rights } from '@boite/contracts';
import type { AgentsView } from '../../lib/agents.svelte';
import { strings } from '../../lib/strings';
import AgentRights from './AgentRights.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});
const settle = async () => { for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); } };
const profile: AgentProfile = {
  id: 'a-mira', name: 'Mira', domain: '', instructions: '', avatar: '', status: 'active',
  selection: { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' },
  revision: 3, createdAt: 1, updatedAt: 1,
};

/** A view whose saves go through `call`; `owner` false is a paired phone, which reads the lists and writes none. */
function viewOf(record: AgentProfile, owner = true) {
  const call = vi.fn(async (_method: string, params: { value: Partial<AgentProfile> }) => ({ ...record, ...params.value }));
  const view = { snapshot: { profiles: [record] }, store: { owner }, error: '', save: (method: string, params: () => { value: Partial<AgentProfile> }) => call(method, params()) };
  return { call, view: view as unknown as AgentsView };
}
const field = (list: string) => document.querySelector<HTMLTextAreaElement>(`[data-testid="agent-rights-${list}-lines"]`)!;
async function write(list: string, value: string) {
  const area = field(list);
  area.value = value;
  area.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
}

test('a creation starts from the proposed lists, Never set apart last, and edits stay in the form until Create', async () => {
  const { call, view } = viewOf(profile);
  const form = { draft: undefined as Rights | undefined };
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: null, get draft() { return form.draft; }, set draft(value) { form.draft = value; } } });
  await settle();
  const proposed = strings.agentRights.proposed;
  expect(form.draft).toEqual({ alone: [...proposed.alone], ask: [...proposed.ask], never: [...proposed.never] });
  expect(field('alone').value).toBe(proposed.alone.join('\n'));
  expect(field('never').value).toBe(proposed.never.join('\n'));
  const boxes = [...document.querySelectorAll('.rulebox')];
  expect(boxes.map(box => box.getAttribute('data-testid'))).toEqual(['agent-rights-alone', 'agent-rights-ask', 'agent-rights-never']);
  expect(boxes[2]!.classList.contains('never')).toBe(true);
  expect(document.querySelector('[data-testid="agent-rights-propose"]')).toBeNull();

  await write('alone', ' read \n\n search   the web ');
  expect(form.draft?.alone).toEqual(['read', 'search the web']);
  expect(form.draft?.never).toEqual([...proposed.never]);
  expect(call).not.toHaveBeenCalled();
});

test('a mochi made before the lists shows none and starts from the proposed ones only when the owner asks', async () => {
  const { call, view } = viewOf(profile);
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: profile } });
  await settle();
  expect(document.querySelector('[data-testid="agent-rights-empty"]')).not.toBeNull();
  expect(field('alone').value).toBe('');
  expect(call).not.toHaveBeenCalled();
  document.querySelector<HTMLButtonElement>('[data-testid="agent-rights-propose"]')!.click();
  await settle();
  expect(call).toHaveBeenCalledOnce();
  const proposed = strings.agentRights.proposed;
  expect(call.mock.calls[0]![0]).toBe('agents.profile.save');
  expect(call.mock.calls[0]![1]).toMatchObject({ id: profile.id, expectedRevision: 3, value: { name: 'Mira', rights: { alone: [...proposed.alone], ask: [...proposed.ask], never: [...proposed.never] } } });
});

test('a paired phone reads the lists and cannot write them', async () => {
  const { call, view } = viewOf(profile, false);
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: { ...profile, rights: { alone: ['read'], ask: ['push'], never: ['force-push'] } } } });
  await settle();
  expect(document.querySelector('[data-testid="agent-rights-propose"]')).toBeNull();
  expect(field('never').readOnly).toBe(true);
  expect(call).not.toHaveBeenCalled();
});

test('a list saves on its own, keeps the other two, and a ninth line is refused with the field put back', async () => {
  const record: AgentProfile = { ...profile, rights: { alone: ['read'], ask: ['push'], never: ['force-push'] } };
  const { call, view } = viewOf(record);
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: record } });
  await settle();
  await write('never', Array.from({ length: 9 }, (_, i) => `rule ${i}`).join('\n'));
  expect(call).not.toHaveBeenCalled();
  expect(view.error).toContain('at most 8 lines');
  expect(field('never').value).toBe('force-push');
  await write('never', 'force-push\ndelete a thread');
  expect(call).toHaveBeenCalledOnce();
  expect(call.mock.calls[0]![1].value.rights).toEqual({ alone: ['read'], ask: ['push'], never: ['force-push', 'delete a thread'] });
});
