import { afterEach, beforeAll, expect, test } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { errorText } from './errors';
import { loadLocale, setLocaleSetting } from './i18n.svelte';
import { RpcFailure } from './rpc-error';

beforeAll(() => loadLocale('fr'));
afterEach(() => setLocaleSetting('system'));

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

test('a folder the Add a project form cannot list reads as plain words, without the core\'s method or error code', async () => {
  const refusal = (reason: string) => new RpcFailure({
    code: RpcErrorCode.Refused,
    message: 'projects.browse.path: cannot read directory "/home/me/nope": ENOENT: no such file or directory, scandir \'/home/me/nope\'',
    data: { field: 'path', path: '/home/me/nope', reason, expected: 'a readable folder' }
  });
  expect(errorText(refusal('missing'))).toBe('That folder does not exist.');
  expect(errorText(refusal('not-a-folder'))).toBe('That is a file, not a folder.');
  expect(errorText(refusal('unreadable'))).toBe('Boite cannot open that folder.');
  await setLocaleSetting('fr');
  expect(errorText(refusal('missing'))).toBe('Ce dossier n\'existe pas.');
});

const providerOff = () => new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'Echo is turned off on this machine. Turn it on in Settings > Providers to use it', data: { providerId: 'echo', disabled: true } });

test('a provider the user turned off reads in the screen language, naming the page by its name', () => {
  setLocaleSetting('en');
  expect(errorText(providerOff())).toBe('Echo is turned off on this machine. Turn it on in Settings, Providers to use it.');
  setLocaleSetting('fr');
  expect(errorText(providerOff())).toBe("Echo est désactivé sur cette machine. Activez-le dans Réglages, Fournisseurs pour l'utiliser.");
});

test('an admin policy refusal, from the core or the desktop shell, names its key and file in the screen language', () => {
  setLocaleSetting('fr');
  const shell = "Desktop app updates: blocked by your organization's policy, key updates.app in /etc/boite/policy.json";
  expect(errorText(shell)).toBe('Géré par votre organisation. La clé updates.app de /etc/boite/policy.json fixe ce réglage, seul un administrateur peut la changer.');
  expect(errorText(shell)).not.toContain('blocked');
});

test('any other failure keeps its own words', () => {
  expect(errorText(new Error('disk full'))).toBe('disk full');
});
