import { expect, test } from 'bun:test';
import { checkSettingsPatch, isSyncKey, SYNC_KEYS, SYNC_OVERRIDES_MAX, SYNCED_SETTINGS } from '@boite/contracts';
import { startTestCore } from './harness.ts';

test('a machine that follows its group keeps what it changed: known keys, and the well-formed ones a later version names', async () => {
  const checked = checkSettingsPatch({ syncOverrides: ['asyncQuestions', 'keybinding:panel', 'asyncQuestions', 'brain:enabled', 'keybinding:a-later-command'] });
  expect(checked).toEqual({ ok: true, patch: { syncOverrides: ['asyncQuestions', 'keybinding:panel', 'brain:enabled', 'keybinding:a-later-command'] } });
  for (const syncOverrides of [['two words'], [3], 'asyncQuestions', ['keybinding:'], Array.from({ length: SYNC_OVERRIDES_MAX + 1 }, (_, index) => `key${index}`)]) {
    expect(checkSettingsPatch({ syncOverrides } as never)).toMatchObject({ ok: false, field: 'syncOverrides' });
  }
  expect(SYNCED_SETTINGS.every(isSyncKey)).toBe(true);
  expect([isSyncKey('keybinding:panel'), isSyncKey('brain:path'), isSyncKey('warmProcessMinutes')]).toEqual([true, false, false]);
  expect(SYNC_KEYS.length).toBeLessThanOrEqual(SYNC_OVERRIDES_MAX);

  const h = await startTestCore();
  try {
    const owner = await h.connect();
    expect((await owner.call('settings.set', { syncOverrides: ['muteAgents', 'muteAgents'] })).syncOverrides).toEqual(['muteAgents']);
    expect(h.core.settings.get().syncOverrides).toEqual(['muteAgents']);
    owner.close();
  } finally { await h.stop(); }
});

test('a machine that kept everything by itself does not erase it because its home does', async () => {
  const h = await startTestCore();
  try {
    const owner = await h.connect();
    const follow = async () => (await owner.call('settings.follow', { patch: { conversationStorage: 'thirty-days' } })).conversationStorage;
    // To keep another setting is no choice: an older app still has a say.
    await owner.call('settings.set', { syncOverrides: ['focusGuard'] });
    expect(await owner.call('settings.set', { threadDoneRetentionDays: 0 })).toMatchObject({ conversationStorage: 'persistent', syncOverrides: ['focusGuard'] });
    await owner.call('settings.set', { syncOverrides: [], threadDoneRetentionDays: 3, transcriptStorage: { mode: 'storage' } });
    expect((await owner.call('settings.get', {})).syncOverrides).toEqual(['conversationStorage']);
    expect(await follow()).toBe('persistent');
    // A choice made here stays here, until the user gives it back.
    expect((await owner.call('settings.set', { conversationStorage: 'persistent' })).syncOverrides).toEqual(['conversationStorage']);
    expect(await follow()).toBe('persistent');
    await owner.call('settings.set', { syncOverrides: [] });
    expect(await follow()).toBe('thirty-days');
    owner.close();
  } finally { await h.stop(); }
});

test('the copy from the home leaves out what the follower keeps at the moment it writes, and only synced settings come this way', async () => {
  const h = await startTestCore();
  try {
    const owner = await h.connect();
    await owner.call('settings.set', { asyncQuestions: false, syncOverrides: ['asyncQuestions'] });
    const after = await owner.call('settings.follow', { patch: { asyncQuestions: true, muteAgents: false, warmProcessMinutes: 9 } as never });
    expect(after).toMatchObject({ asyncQuestions: false, muteAgents: false });
    expect(after.warmProcessMinutes).not.toBe(9);
    expect(await owner.call('settings.follow', { patch: 'all' } as never).catch((error: Error) => error.message)).toContain('patch');
    owner.close();
  } finally { await h.stop(); }
});
