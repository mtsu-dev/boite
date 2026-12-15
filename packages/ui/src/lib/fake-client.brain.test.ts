import { expect, test } from 'vitest';
import { FakeClient } from './fake-client';

test('Windows instruction link failures stay actionable until permissions change and the owner retries', async () => {
  const client = new FakeClient({ delayMs: 0, brainLinkPermission: true });
  try {
    await client.connect();
    const config = { path: 'C:/brain', enabled: true, globalInstructions: true };
    const failed = await client.call('brain.configure', config);
    expect(failed.links?.every(link => link.state === 'blocked' && link.remedy === 'windows-developer-mode')).toBe(true);
    expect((await client.call('brain.status', {})).links).toEqual(failed.links);
    client.setBrainLinkPermission(false);
    expect((await client.call('brain.configure', config)).links?.every(link => link.state === 'linked' && !link.remedy)).toBe(true);
  } finally { client.close(); }
});

test('the fake exposes manual skills independently of sharing until the folder is disconnected', async () => {
  const client = new FakeClient({ delayMs: 0 });
  try {
    await client.connect();
    expect(await client.call('brain.commands', {})).toEqual([]);
    await client.call('brain.configure', { path: '/shared/brain', enabled: true });
    expect(await client.call('brain.commands', {})).toEqual([{ name: 'focus', description: 'Work through one task at a time.', hint: null }]);
    await client.call('brain.configure', { path: '/shared/brain', enabled: false });
    expect(await client.call('brain.commands', {})).toEqual([{ name: 'focus', description: 'Work through one task at a time.', hint: null }]);
    await client.call('brain.configure', { path: null, enabled: false });
    expect(await client.call('brain.commands', {})).toEqual([]);
  } finally { client.close(); }
});

test('paired fake clients may read the manual menu without brain configuration access', async () => {
  const client = new FakeClient({ delayMs: 0, principal: 'session' });
  try {
    await client.connect();
    expect(await client.call('brain.commands', {})).toEqual([]);
    await expect(client.call('brain.status', {})).rejects.toThrow('owner');
  } finally { client.close(); }
});

test('the fake lists skill coverage per agent while a folder is connected, and Link fills one agent', async () => {
  const client = new FakeClient({ delayMs: 0 });
  try {
    await client.connect();
    expect((await client.call('brain.status', {})).skills).toBeUndefined();
    const status = await client.call('brain.configure', { path: '/shared/brain', enabled: true });
    expect(status.skills?.map(row => `${row.harness} ${row.present}/${row.total}`)).toEqual(['claude 2/2', 'codex 2/2', 'opencode 1/2', 'pi 0/2']);
    const linked = await client.call('brain.linkSkills', { harness: 'pi' });
    expect(linked.skills?.find(row => row.harness === 'pi')).toMatchObject({ present: 2, missing: [] });
    // Switches keep what was linked.
    expect((await client.call('brain.configure', { path: '/shared/brain', enabled: false })).skills?.find(row => row.harness === 'pi')?.present).toBe(2);
    await expect(client.call('brain.linkSkills', { harness: 'grok' })).rejects.toThrow('not installed');
    expect((await client.call('brain.configure', { path: null, enabled: false })).skills).toBeUndefined();
  } finally { client.close(); }
});
