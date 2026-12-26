import { afterEach, beforeAll, expect, test } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { errorText } from './errors';
import { loadLocale, setLocaleSetting } from './i18n.svelte';
import { droppedFailure, RpcFailure, unansweredFailure } from './rpc-error';

beforeAll(() => loadLocale('fr'));
afterEach(() => setLocaleSetting('system'));

const gone = () => new RpcFailure({
  code: RpcErrorCode.Refused,
  message: 'the folder /work/.boite/worktrees/wt-1 this thread works in does not exist any more: its worktree was removed or the folder moved',
  data: { threadId: 't-1', cwd: '/work/.boite/worktrees/wt-1', reason: 'cwd-gone', field: 'cwd', expected: 'an existing folder' }
});

test('a thread whose folder is gone reads in the app\'s language, not the core\'s English', async () => {
  expect(errorText(gone())).toBe('This conversation\'s folder is gone. Nothing runs here until it works in a folder again.');
  await setLocaleSetting('fr');
  const text = errorText(gone());
  expect(text).not.toContain('does not exist any more');
  expect(text.startsWith('Le dossier de cette conversation')).toBe(true);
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

const signedOut = () => new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'the account Default is not logged in', data: { accountId: 'a-opencode', providerId: 'opencode', providerName: 'OpenCode' } });

test('an account not signed in names its agent, not the account, in the screen language', () => {
  setLocaleSetting('en');
  expect(errorText(signedOut())).toBe('OpenCode is not signed in on this machine. Sign in to it in Settings, Providers to use it.');
  setLocaleSetting('fr');
  expect(errorText(signedOut())).toBe("OpenCode n'est pas connecté sur cette machine. Connectez-le dans Réglages, Fournisseurs pour l'utiliser.");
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

test('a call the machine did not answer in time reads in the app language, without the method name', async () => {
  const failure = unansweredFailure('todos.update');
  expect(errorText(failure, 'studio')).toBe('studio did not answer in time. Check the conversation before trying again: it may have been done.');
  expect(errorText(failure)).not.toContain('todos.update');
  await setLocaleSetting('fr');
  expect(errorText(failure, 'studio')).toBe("studio n'a pas répondu à temps. Vérifiez la conversation avant de réessayer : c'est peut-être déjà fait.");
  // The failure itself still names the method, for the logs.
  expect(failure.message).toContain('todos.update timed out');
});

test('a read the machine did not answer in time says to try again, not to check what was done', async () => {
  const failure = unansweredFailure('git.status');
  expect(errorText(failure, 'studio')).toBe('studio did not answer in time, so this could not be read. Try again in a moment.');
  expect(errorText(failure)).not.toContain('may have been done');
  await setLocaleSetting('fr');
  expect(errorText(failure)).toBe("Cette machine n'a pas répondu à temps : la lecture n'a pas abouti. Réessayez dans un instant.");
  await setLocaleSetting('en');
});

test('a call the connection lost reads as plain words in the app language, not as a chat note', async () => {
  const failure = droppedFailure('connection lost; check the conversation before resending');
  expect(errorText(failure)).toBe('The connection to this machine was lost before it answered. Check whether it was done before trying again.');
  expect(errorText(failure, 'studio')).not.toContain('conversation');
  await setLocaleSetting('fr');
  expect(errorText(failure, 'studio')).toBe("La connexion à studio a été perdue avant sa réponse. Vérifiez si c'est fait avant de réessayer.");
});

test('a local command the machine cannot start reads in the screen language', () => {
  const missing = new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'Boite cannot find not-a-binary on this machine', data: { field: 'command', expected: 'a program this machine can start' } });
  setLocaleSetting('en');
  expect(errorText(missing)).toBe('Boite cannot find not-a-binary on this machine.');
  setLocaleSetting('fr');
  expect(errorText(missing)).toBe('Boite ne trouve pas not-a-binary sur cette machine.');
  const launcher = new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'agent on PATH is the launcher script /usr/bin/agent: enter the program it starts', data: { field: 'command', expected: 'a program this machine can start' } });
  expect(errorText(launcher)).toBe("agent dans le PATH est le script de lancement /usr/bin/agent : indiquez le programme qu'il démarre.");
  setLocaleSetting('en');
});

test('an archived thread and a spent pairing link read in the screen language, without the thread id', async () => {
  const archived = new RpcFailure({ code: RpcErrorCode.Refused, message: 'the thread thr_vz5csyey3wcwdmtas7kg is archived', data: { threadId: 'thr_vz5csyey3wcwdmtas7kg', field: 'archived', expected: false } });
  const spent = new RpcFailure({ code: RpcErrorCode.Unauthorized, message: 'the pairing link was already used, expired, or never issued' });
  await setLocaleSetting('fr');
  expect(errorText(archived)).toBe('Cette conversation est archivée. Restaurez-la pour vous en servir à nouveau.');
  expect(errorText(spent)).toMatch(/^Ce lien pour ajouter un appareil a déjà servi/);
  await setLocaleSetting('en');
  expect(errorText(archived)).toBe('This conversation is archived. Restore it to use it again.');
  expect(errorText(spent)).toMatch(/^This link to add a device was already used/);
});

test('a paired device\'s refused project and a spent pairing link read as sentences in the screen language', () => {
  setLocaleSetting('en');
  const home = new RpcFailure({ code: RpcErrorCode.Refused, message: 'a paired device does not add the home folder, a folder that contains it or a disk root as a project, since it holds every login on this machine; add a folder inside it, or add /home/me on the owner\'s machine', data: { field: 'path', path: '/home/me' } });
  const keys = new RpcFailure({ code: RpcErrorCode.Refused, message: 'a paired device does not add a folder that holds keys or tokens as a project: the home folder\'s .ssh holds logins; add /home/me/.ssh on the owner\'s machine', data: { field: 'path', path: '/home/me/.ssh' } });
  const spent = new RpcFailure({ code: RpcErrorCode.Unauthorized, message: 'the pairing link was already used, expired, or never issued' });
  expect(errorText(home)).toBe('A paired device cannot add the home folder, a folder that holds it or a disk root as a project: they hold every login on the machine. Pick a folder inside it, or add this one on the machine itself.');
  expect(errorText(keys)).toBe('A paired device cannot add a folder that holds keys or tokens as a project. Pick another folder, or add this one on the machine itself.');
  expect(errorText(spent)).toBe('This link to add a device was already used or has expired. Make a new one with Add a device on the other machine.');
  setLocaleSetting('fr');
  expect(errorText(spent)).toBe("Ce lien pour ajouter un appareil a déjà servi ou a expiré. Créez-en un nouveau avec Ajouter un appareil sur l'autre machine.");
});

// Saving a system file read "files.write path changed while it was opened": the core now names its permissions, the screen says it plainly.
test('a file this account may not save or read says so without the method name', async () => {
  const denied = (message: string) => new RpcFailure({ code: RpcErrorCode.Refused, message, data: { what: 'files.write path', path: 'apt/copyright' } });
  expect(errorText(denied('files.write path cannot be written by this user: apt/copyright'))).toBe('Your account is not allowed to change it.');
  expect(errorText(denied('files.read path cannot be read by this user: apt/copyright'))).toBe('Your account is not allowed to read it.');
  expect(errorText(denied("files.read path leaves the thread's working directory: ../../notes.md"))).toBe('It is outside the folder of this conversation.');
  expect(errorText(denied('files.write path directory changed while it was opened: apt'))).toBe('It changed while it was opened. Try again.');
  await setLocaleSetting('fr');
  expect(errorText(denied('files.write path cannot be written by this user: apt/copyright'))).toBe('Votre compte n\'a pas le droit de le modifier.');
});
