import { afterEach, expect, test } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { errorText } from './errors';
import { RpcFailure } from './rpc-error';
import { setLocaleSetting } from './i18n.svelte';

afterEach(() => setLocaleSetting('en'));

const gone = () => new RpcFailure({
  code: RpcErrorCode.Refused,
  message: 'the folder /work/.boite/worktrees/wt-1 this thread works in does not exist any more: its worktree was removed or the folder moved',
  data: { threadId: 't-1', cwd: '/work/.boite/worktrees/wt-1', reason: 'cwd-gone', field: 'cwd', expected: 'an existing folder' }
});

test('a thread whose folder is gone reads in the app\'s language, not the core\'s English', async () => {
  expect(errorText(gone())).toBe('This thread\'s folder is gone. Nothing runs here until it works in a folder again.');
  await setLocaleSetting('fr');
  const text = errorText(gone());
  expect(text).not.toContain('does not exist any more');
  expect(text.startsWith('Le dossier de ce fil')).toBe(true);
});

test('any other failure keeps its own message', () => {
  expect(errorText(new RpcFailure({ code: RpcErrorCode.Refused, message: 'nope' }))).toBe('nope');
});
