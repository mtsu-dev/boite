import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { AGENT_RIGHTS_PROPOSED, type AgentProfile, type AgentRights as Rights } from '@boite/contracts';
import type { AgentsView } from '../../lib/agents.svelte';
import { setLocaleSetting } from '../../lib/i18n.svelte';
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
  // Stored as the core writes them; English shows `delete a thread` as `delete a conversation`.
  expect(form.draft).toEqual(AGENT_RIGHTS_PROPOSED);
  expect(field('alone').value).toBe(proposed.alone.join('\n'));
  expect(field('never').value).toBe(proposed.never.join('\n'));
  const boxes = [...document.querySelectorAll('.rulebox')];
  expect(boxes.map(box => box.getAttribute('data-testid'))).toEqual(['agent-rights-alone', 'agent-rights-ask', 'agent-rights-never']);
  expect(boxes[2]!.classList.contains('never')).toBe(true);
  expect(document.querySelector('[data-testid="agent-rights-propose"]')).toBeNull();

  await write('alone', ' read \n\n search   the web ');
  expect(form.draft?.alone).toEqual(['read', 'search the web']);
  expect(form.draft?.never).toEqual(AGENT_RIGHTS_PROPOSED.never);
  expect(call).not.toHaveBeenCalled();
});

test('a mochi made before the lists shows none and starts from the proposed ones only when the owner asks', async () => {
  const { call, view } = viewOf(profile);
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: profile } });
  await settle();
  expect(document.querySelector('[data-testid="agent-rights-empty"]')).not.toBeNull();
  expect(field('alone').value).toBe('');
  expect(call).not.toHaveBeenCalled();
  // A list refused before the owner asks: the proposed lists replace it, and its reason goes with it.
  await write('never', Array.from({ length: 9 }, (_, i) => `rule ${i}`).join('\n'));
  expect(document.querySelector('[data-testid="agent-rights-never-problem"]')).not.toBeNull();
  document.querySelector<HTMLButtonElement>('[data-testid="agent-rights-propose"]')!.click();
  await settle();
  expect(document.querySelector('[data-testid="agent-rights-never-problem"]')).toBeNull();
  expect(call).toHaveBeenCalledOnce();
  expect(call.mock.calls[0]![0]).toBe('agents.profile.save');
  expect(call.mock.calls[0]![1]).toMatchObject({ id: profile.id, expectedRevision: 3, value: { name: 'Mira', rights: AGENT_RIGHTS_PROPOSED } });
});

test('a paired phone reads the lists and cannot write them', async () => {
  const { call, view } = viewOf(profile, false);
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: { ...profile, rights: { alone: ['read'], ask: ['push'], never: ['force-push'] } } } });
  await settle();
  expect(document.querySelector('[data-testid="agent-rights-propose"]')).toBeNull();
  expect(field('never').readOnly).toBe(true);
  expect(call).not.toHaveBeenCalled();
});

test('a list saves on its own, keeps the other two, and a ninth line stays in the field with the reason under it', async () => {
  const record: AgentProfile = { ...profile, rights: { alone: ['read'], ask: ['push'], never: ['force-push'] } };
  const { call, view } = viewOf(record);
  mounted = mount(AgentRights, { target: document.body, props: { view, agent: record } });
  await settle();
  const nine = Array.from({ length: 9 }, (_, i) => `rule ${i}`).join('\n');
  await write('never', nine);
  expect(call).not.toHaveBeenCalled();
  expect(view.error).toBe('');
  expect(field('never').value).toBe(nine);
  expect(field('never').getAttribute('aria-invalid')).toBe('true');
  expect(document.querySelector('[data-testid="agent-rights-never-problem"]')?.textContent).toBe('9 rules here: keep 8 at most, one per line.');
  await write('alone', 'read\ncheck the logs\nCheck  the logs');
  expect(document.querySelector('[data-testid="agent-rights-alone-problem"]')?.textContent).toBe('"Check the logs" is listed twice: keep it once.');
  await write('alone', 'read');
  expect(document.querySelector('[data-testid="agent-rights-alone-problem"]')).toBeNull();
  await write('never', 'force-push\ndelete a conversation');
  expect(document.querySelector('[data-testid="agent-rights-never-problem"]')).toBeNull();
  expect(call).toHaveBeenCalledOnce();
  expect(call.mock.calls[0]![1].value.rights).toEqual({ alone: ['read'], ask: ['push'], never: ['force-push', 'delete a thread'] });
});

test('the proposed lines are stored as the core writes them and shown in the language the app speaks', async () => {
  try {
    await setLocaleSetting('fr');
    const form = { draft: undefined as Rights | undefined };
    const { call, view } = viewOf(profile);
    mounted = mount(AgentRights, { target: document.body, props: { view, agent: null, get draft() { return form.draft; }, set draft(value) { form.draft = value; } } });
    await settle();
    const proposed = strings.agentRights.proposed;
    expect(proposed.alone[0]).toBe('lire');
    // A mochi made in French holds the same lines as one made in English: merging them adds none.
    expect(form.draft).toEqual(AGENT_RIGHTS_PROPOSED);
    expect(field('ask').value).toBe(proposed.ask.join('\n'));
    await write('alone', 'lire\nchercher\nrelire les tests');
    expect(form.draft?.alone).toEqual(['read', 'search', 'relire les tests']);
    expect(field('alone').value).toBe('lire\nchercher\nrelire les tests');
    await unmount(mounted);

    const record: AgentProfile = { ...profile, rights: { alone: ['read', 'relire les tests'], ask: ['push'], never: ['force-push'] } };
    mounted = mount(AgentRights, { target: document.body, props: { view, agent: record } });
    await settle();
    expect(field('alone').value).toBe('lire\nrelire les tests');
    await setLocaleSetting('en');
    await settle();
    expect(field('alone').value).toBe('read\nrelire les tests');
    expect(field('ask').value).toBe('push');
    expect(call).not.toHaveBeenCalled();
  } finally { await setLocaleSetting('system'); }
});
