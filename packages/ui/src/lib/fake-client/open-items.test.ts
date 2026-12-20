import { expect } from 'vitest';
import { test } from '../../test/fake-client';

test('the fake keeps an item\'s due day as the core does: set, changed, cleared, and refused when no calendar day', async ({ createClient }) => {
  const client = await createClient({ delayMs: 0 });
  const bot = await client.call('agents.profile.save', { value: {
    name: 'Scout', domain: '', instructions: '', avatar: '', status: 'active', projectIds: ['p-boite'],
    selection: { providerId: 'echo', accountId: 'a-echo', model: 'echo-1', effort: null, permissionMode: 'default' },
  } });
  const added = await client.call('agents.open.add', { agentId: bot.id, text: 'Renew the domain', due: '2999-12-31' });
  expect(added.item.due).toBe('2999-12-31');
  await expect(client.call('agents.open.add', { agentId: bot.id, text: 'x', due: '2026-02-30' })).rejects.toThrow('due: expected a calendar day YYYY-MM-DD');
  expect((await client.call('agents.open.update', { agentId: bot.id, id: added.item.id, due: '2027-01-02' })).item.due).toBe('2027-01-02');
  const cleared = await client.call('agents.open.update', { agentId: bot.id, id: added.item.id, due: null });
  expect(cleared.item.due).toBeUndefined();
  expect((await client.call('agents.open.list', { agentId: bot.id })).items).toEqual([cleared.item]);
});
