import { expect, test, vi } from 'vitest';
import type { AgentProfile } from '@boite/contracts';
import { botsHost, botsHostAway, builtinSpare, ensureOperator, operatorHost, operatorOnOpen } from './operator';
import type { Store } from './store.svelte';

/** A machine as `operatorHost` reads it: its owner, its link, its client and its place in the group. */
function machine(self: string, group: { id?: string; settingsHome?: string; botsHome?: string } = {}, connected = true, call: (method: string) => unknown = () => ({})): Store {
  const cores = ['core-a', 'core-b', 'core-c'].map(coreId => ({ coreId, name: coreId.toUpperCase() }));
  return { owner: true, core: { version: '2.0.0-test.0' }, settings: { contacts: true }, connection: connected ? 'ready' : 'closed', groupKnown: true, client: { call: vi.fn(async (method: string) => call(method)) }, group: { id: 'grp', self, cores, ...group } } as unknown as Store;
}

test('the Operator goes to the Mochis machine and only there, else the Settings machine, else this window', () => {
  const roles = { settingsHome: 'core-b', botsHome: 'core-c' };
  const [a, b, c] = [machine('core-a', roles), machine('core-b', roles), machine('core-c', roles)];
  expect(operatorHost(a, [b, c])).toBe(c);
  expect(botsHost(a, [b, c])).toBe(c);
  expect(botsHostAway(a, [b, c])).toBeNull();
  // The Bots machine out of reach: it may hold the Operator out of sight, so no other machine gets one.
  const away = machine('core-c', roles, false);
  expect(operatorHost(a, [b, away])).toBeNull();
  expect(botsHost(a, [b, away])).toBeNull();
  expect(botsHostAway(a, [b, away])).toBe('CORE-C');
  // No Bots role: the Settings machine while connected, else this window's machine.
  const plain = { settingsHome: 'core-b' };
  const settings = machine('core-b', plain);
  expect(operatorHost(machine('core-a', plain), [machine('core-c', plain), settings])).toBe(settings);
  const here = machine('core-a', plain);
  expect(operatorHost(here, [machine('core-b', plain, false)])).toBe(here);
  expect(botsHostAway(here, [])).toBeNull();
});

test('a Contacts mochi the group does not use may be archived; the group\'s own and its last one keep Reset only', () => {
  const bot = (status: AgentProfile['status'] = 'active') => ({ builtin: 'contacts', status }) as AgentProfile;
  const roles = { botsHome: 'core-b' };
  const none = () => undefined;
  // With a Mochis machine: any copy elsewhere goes, the one there stays.
  expect(builtinSpare(machine('core-a', roles), bot(), [], none)).toBe(true);
  expect(builtinSpare(machine('core-b', roles), bot(), [], none)).toBe(false);
  // With none: a copy goes while another reachable member lists a live one, not when that one is archived or out of reach.
  const [a, b] = [machine('core-a'), machine('core-b')];
  expect(builtinSpare(a, bot(), [a, b], store => store === b ? [bot()] : undefined)).toBe(true);
  expect(builtinSpare(a, bot(), [a, b], store => store === b ? [bot('archived')] : undefined)).toBe(false);
  expect(builtinSpare(a, bot(), [a, machine('core-b', {}, false)], () => [bot()])).toBe(false);
  expect(builtinSpare(a, bot(), [a, machine('core-b', { id: 'other' })], () => [bot()])).toBe(false);
  // Alone, or already archived: nothing to archive.
  expect(builtinSpare({ ...a, group: null } as unknown as Store, bot(), [], none)).toBe(false);
  expect(builtinSpare(machine('core-a', roles), bot('archived'), [], none)).toBe(false);
});

test('turning Contacts on while the Mochis machine is offline makes no Operator anywhere', async () => {
  const roles = { settingsHome: 'core-b', botsHome: 'core-c' };
  const none = (method: string) => method === 'contacts.get' ? { bot: null } : {};
  const [a, b] = [machine('core-a', roles, true, none), machine('core-b', roles, true, none)];
  await ensureOperator(a, [b, machine('core-c', roles, false, none)]);
  for (const store of [a, b]) expect(store.client!.call).not.toHaveBeenCalledWith('agents.builtin.ensure', expect.anything());
  // Back online: made there, and only there.
  const c = machine('core-c', roles, true, none);
  await ensureOperator(a, [b, c]);
  expect(c.client!.call).toHaveBeenCalledWith('agents.builtin.ensure', expect.objectContaining({ kind: 'contacts' }));
  for (const store of [a, b]) expect(store.client!.call).not.toHaveBeenCalledWith('agents.builtin.ensure', expect.anything());
});

test('Contacts opened gives the group its Operator once a session, and a failure lets the next opening try again', async () => {
  const ensures = (store: Store) => vi.mocked(store.client!.call).mock.calls.filter(([method]) => method === 'agents.builtin.ensure').length;
  let refuse = true;
  const none = (method: string) => {
    if (method === 'contacts.get') return { bot: null };
    if (method === 'agents.builtin.ensure' && refuse) throw new Error('selection: no signed-in account on this machine to run the mochi');
    return {};
  };
  const home = machine('core-a', {}, true, none);
  operatorOnOpen(home, []);
  await vi.waitFor(() => expect(home.error).toContain('no signed-in account'));
  expect(ensures(home)).toBe(1);
  refuse = false;
  operatorOnOpen(home, []);
  await vi.waitFor(() => expect(ensures(home)).toBe(2));
  // Made: opening Contacts again asks nothing more in this session.
  operatorOnOpen(home, []);
  await new Promise(resolve => setTimeout(resolve, 10));
  expect(vi.mocked(home.client!.call).mock.calls.length).toBe(4);
  // The group got its Operator: another of its machines opening Contacts asks nothing either.
  const sibling = machine('core-b', {}, true, none);
  operatorOnOpen(sibling, [home]);
  await new Promise(resolve => setTimeout(resolve, 10));
  expect(sibling.client!.call).not.toHaveBeenCalled();
  // A machine of the group already has one: this one makes none.
  const other = machine('core-b', {}, true, () => ({ bot: { id: 'operator' } }));
  const fresh = machine('core-a', {}, true, none);
  expect(await ensureOperator(fresh, [other])).toBe(true);
  expect(vi.mocked(other.client!.call)).toHaveBeenCalledWith('contacts.get', {});
  expect(ensures(fresh) + ensures(other)).toBe(0);
});

test('another group\'s Operator does not stand in for this group\'s', async () => {
  const has = (method: string) => method === 'contacts.get' ? { bot: { id: 'theirs' } } : {};
  const none = (method: string) => method === 'contacts.get' ? { bot: null } : {};
  const home = machine('core-a', { id: 'ours' }, true, none);
  const other = machine('core-x', { id: 'other-grp' }, true, has);
  operatorOnOpen(home, [other]);
  await vi.waitFor(() => expect(home.client!.call).toHaveBeenCalledWith('agents.builtin.ensure', expect.objectContaining({ kind: 'contacts' })));
  expect(other.client!.call).not.toHaveBeenCalled();
});

test('a machine whose group is still loading may hold the Operator: none is made until it answers', async () => {
  const none = (method: string) => method === 'contacts.get' ? { bot: null } : {};
  const home = machine('core-a', { id: 'loading' }, true, none);
  const peer = { ...machine('core-b', { id: 'loading' }, true, () => ({ bot: { id: 'operator' } })), groupKnown: false, group: null } as unknown as Store;
  expect(await ensureOperator(home, [peer])).toBe(false);
  expect(home.client!.call).not.toHaveBeenCalled();
  // Its group known, it is asked and its Operator is the group's.
  const known = machine('core-b', { id: 'loading' }, true, () => ({ bot: { id: 'operator' } }));
  expect(await ensureOperator(home, [known])).toBe(true);
  expect(vi.mocked(home.client!.call).mock.calls.filter(([method]) => method === 'agents.builtin.ensure')).toHaveLength(0);
});
