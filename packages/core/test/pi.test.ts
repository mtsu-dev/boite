import { existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, expect, spyOn, test } from 'bun:test';
import type { ContextPreset, ContextRequest, FileAttachment, ImageAttachment, ModelInfo, RpcParams } from '@boite/contracts';
import type { SharedAccess } from '../src/contacts/access-policy.ts';
import { forgetProbes, getDriver, holdModels, probedModelsOf } from '../src/drivers/index.ts';
import { unavailable } from '../src/errors.ts';
import { removeDir } from '../src/fs-retry.ts';
import { piArgs } from '../src/drivers/pi/args.ts';
import { piPathFollowsCwd } from '../src/drivers/pi/mapping.ts';
import { piProfileArgs, piProfilePins } from '../src/drivers/pi/models.ts';
import { folderExtends, folderStartModel, piLaunchChoices } from '../src/drivers/pi/start-model.ts';
import { diskView } from '../src/threads/checkpoint-files.ts';
import { readSavedCatalog } from '../src/providers/saved-catalogs.ts';
import { USER_ORIGIN } from '../src/threads/turn-origin.ts';
import { startTurn, waitFor } from './harness.ts';
import { rejection, thrown } from './settle.ts';
import { expectBackgroundRecovery, expectLossAfterFinalResult, expectLossInNextPrompt } from './scripted-provider.ts';
import { harness, startCore, stopCore, fakeLog, argvLines, countLines, settle, piAccount, startThread, piSessionFile, closePiCore } from './pi-fixture.ts';

afterEach(closePiCore);

test('a Windows Pi catalog can only be shared for paths that name their drive or share', () => {
  for (const path of ['config', 'C:config', '\\config', '/config']) {
    expect(piPathFollowsCwd(path, 'win32')).toBe(true);
  }
  for (const path of ['C:\\config', 'C:/config', '\\\\server\\share\\config']) {
    expect(piPathFollowsCwd(path, 'win32')).toBe(false);
  }
});

test('pi subagent extension calls reach the native team through the real protocol', async () => {
  const { client, threadId } = await startThread();
  const { finished } = await startTurn(client, threadId, '[agents]');
  expect((await finished).status).toBe('done');
  expect((await client.call('delegation.get', { threadId })).nativeAgents).toEqual([
    expect.objectContaining({ toolId: 'native-pi', name: 'reviewer', task: 'Review parser boundaries', status: 'done', result: 'Parser checked' }),
  ]);
  const { finished: second } = await startTurn(client, threadId, '[agents]');
  expect((await second).status).toBe('done');
  const agents = (await client.call('delegation.get', { threadId })).nativeAgents;
  expect(agents).toHaveLength(2);
  expect(new Set(agents.map(agent => agent.id)).size).toBe(2);
  expect(agents.every(agent => agent.toolId === 'native-pi' && agent.status === 'done')).toBe(true);
});

test('coordination steers a running pi turn over its RPC connection', async () => {
  const { client, threadId } = await startThread(undefined, 'fake-a/smart');
  await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
  await waitFor(() => fakeLog().includes('waiting for abort'));
  await waitFor(() => harness!.core.journal.listMessages(threadId).some(m => m.role === 'assistant'));
  expect(await harness!.core.threads.steer(threadId, 'Boite agent coordination. Wait for the VM.')).toBe(true);
  expect(fakeLog()).toContain('steering Boite agent coordination');
  const turn = harness!.core.journal.listTurns(threadId)[0]!;
  const correction: RpcParams<'turns.steer'> = { threadId, turnId: turn.id, prompt: 'User correction [steer-delta]',
    attachments: [{ kind: 'image', mimeType: 'image/png', data: 'aGVsbG8=', name: 'sample.png' }], clientRequestId: 'pi_steer_01' };
  expect(await client.call('turns.steer', correction)).toEqual({ accepted: true });
  expect(fakeLog()).toContain('steering User correction');
  expect(fakeLog()).toContain('steer-image image/png 8');
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
  const replied = () => harness!.core.journal.listMessages(threadId).findIndex(m => m.parts.some(part => part.type === 'text' && part.text.includes('Steer answered')));
  await waitFor(() => replied() >= 0);
  expect(replied()).toBeGreaterThan(harness!.core.journal.listMessages(threadId).findLastIndex(m => m.role === 'user'));
  await client.call('turns.stop', { threadId });
  await waitFor(() => fakeLog().includes('clear_queue\nabort'));
  expect(fakeLog()).toContain('clear_queue\nabort');
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
  await client.call('threads.update', { threadId, model: 'fake-b/plain' });
  expect(await client.call('turns.steer', correction)).toEqual({ accepted: true });
  // Nor once the thread moved to a provider that takes no images and the turn's was removed.
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as object;
  writeFileSync(join(harness!.dataDir, 'providers', 'pi-other.json'), JSON.stringify({ ...descriptor, id: 'pi-other', name: 'Other pi', shortName: 'PiOther',
    capabilities: { ...(descriptor as { capabilities: object }).capabilities, images: false } }));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  const other = await client.call('accounts.add', { providerId: 'pi-other', label: 'Other', useDefaultLocation: true });
  await client.call('threads.update', { threadId, accountId: other.id });
  rmSync(descriptorFile);
  expect((await client.call('providers.reload', {})).loaded.some(provider => provider.id === 'pi-fake')).toBe(false);
  expect(await client.call('turns.steer', correction)).toEqual({ accepted: true });
});

test('pi default refuses images while pi itself runs a text-only model', async () => {
  process.env['PI_FAKE_CURRENT'] = 'plain';
  const { client, threadId } = await startThread();
  const { accountId, model } = harness!.core.threads.require(threadId);
  expect(model).toBe('default');
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
  expect((await rejection(client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] }))).reason)
    .toMatchObject({ rpc: { message: 'pi default takes no images: send the prompt without them' } });
  // pi reads the folder's own settings over the account's only once it trusts the folder, which RPC mode never asks.
  const { cwd, projectId } = harness!.core.threads.require(threadId);
  const agentDir = join(harness!.dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(join(cwd, '.pi'), { recursive: true });
  mkdirSync(agentDir, { recursive: true });
  const folder = (settings: object, bom = '') => writeFileSync(join(cwd, '.pi', 'settings.json'), bom + JSON.stringify(settings));
  const images = async () => (await client.call('threads.capabilities', { threadId })).images.supported;
  const draft = async () => (await client.call('drafts.images', { projectId: projectId!, providerId: 'pi-fake', accountId, model: null })).supported;
  folder({ defaultProvider: 'fake-a', defaultModel: 'smart' });
  expect(await images()).toBe(false);
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(join(cwd, '..'))]: true }));
  expect([await images(), await draft()]).toEqual([true, true]);
  // As pi does, a BOM and a scope of the folder's own count, and a pattern only pi resolves leaves the images to it.
  folder({ defaultProvider: 'fake-a', defaultModel: 'smart' }, '\uFEFF');
  expect(await images()).toBe(true);
  writeFileSync(join(agentDir, 'settings.json'), JSON.stringify({ enabledModels: ['fake-b/plain'] }));
  expect(await images()).toBe(false);
  folder({ enabledModels: [], defaultProvider: 'fake-a', defaultModel: 'smart' });
  expect(await images()).toBe(true);
  // An empty scope over none changes nothing: the account's own model answers.
  rmSync(join(agentDir, 'settings.json'));
  folder({ enabledModels: [] });
  expect(await images()).toBe(false);
  writeFileSync(join(agentDir, 'settings.json'), JSON.stringify({ enabledModels: ['fake-b/plain'] }));
  folder({ enabledModels: ['fake-b/plain:high'] });
  expect(await images()).toBe(false);
  // Within a scope, pi starts on the saved default when the scope holds it.
  folder({ enabledModels: ['fake-b/plain', 'fake-a/smart'], defaultProvider: 'fake-a', defaultModel: 'smart' });
  expect(await images()).toBe(true);
  folder({ enabledModels: ['fake-*'] });
  expect(await images()).toBe(true);
  // A folder that picks a text-only model refuses what the account's model would read.
  rmSync(join(agentDir, 'settings.json'));
  delete process.env['PI_FAKE_CURRENT'];
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  folder({ defaultProvider: 'fake-b', defaultModel: 'plain' });
  expect((await rejection(client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] }))).reason)
    .toMatchObject({ rpc: { message: 'Fake-b / Fake Plain takes no images: send the prompt without them' } });
  expect(await draft()).toBe(false);
  // A goal sent on another account of the same pi starts in the same folder.
  const other = await client.call('accounts.add', { providerId: 'pi-fake', label: 'Other', useDefaultLocation: true });
  await client.call('providers.probe', { providerId: 'pi-fake', accountId: other.id });
  expect(() => harness!.core.activity.set({ threadId, goal: { objective: 'Read this' }, attachments: [image] }, undefined,
    { providerId: 'pi-fake', accountId: other.id, permissionMode: 'default', model: 'default', effort: null })).toThrow('Fake-b / Fake Plain takes no images');
  // The account's trust stays its own.
  rmSync(join(agentDir, 'trust.json'));
  expect(await images()).toBe(true);
});

test('a worktree draft reads pi settings in the worktree its preparation reserved, not the project folder', async () => {
  const client = await startCore();
  const { dataDir, accountId } = await piAccount(client);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  const repo = join(dataDir, 'repo');
  mkdirSync(join(repo, '.pi'), { recursive: true });
  const env = { ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid' };
  for (const args of [['init', '-q'], ['commit', '-q', '--allow-empty', '-m', 'fixture']]) expect(Bun.spawnSync({ cmd: ['git', ...args], cwd: repo, env }).success).toBe(true);
  // Untracked, so the project folder starts pi on a text-only model and a new worktree of it on the account's.
  const textOnly = JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' });
  writeFileSync(join(repo, '.pi', 'settings.json'), textOnly);
  const agentDir = join(dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(repo)]: true }));
  const project = await client.call('projects.add', { path: repo, name: 'repo' });
  const choice = { projectId: project.id, providerId: 'pi-fake', accountId };
  const images = async (worktree?: boolean) => (await client.call('drafts.images', { ...choice, model: null, ...(worktree ? { worktree } : {}) })).supported;
  expect(await images()).toBe(false);
  // Before the worktree exists only the first turn's admission there can tell.
  expect(await images(true)).toBe(true);
  const { threadId } = await client.call('drafts.prepare', { ...choice, worktree: {}, preparationId: 'draft_pi_worktree' });
  const reserved = harness!.core.drafts.threads().find(thread => thread.id === threadId)!.cwd;
  expect(reserved.startsWith(repo)).toBe(true);
  expect(existsSync(join(reserved, '.pi', 'settings.json'))).toBe(false);
  expect(await images(true)).toBe(true);
  mkdirSync(join(reserved, '.pi'), { recursive: true });
  writeFileSync(join(reserved, '.pi', 'settings.json'), textOnly);
  expect(await images(true)).toBe(false);
  await client.call('drafts.release', { preparationId: 'draft_pi_worktree' });
  expect(await images(true)).toBe(true);
});

test('a draft of the drafts reads pi settings in the folder its preparation made, ordinary or incognito, not the drafts root', async () => {
  const client = await startCore();
  const { dataDir, accountId } = await piAccount(client);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  const drafts = await client.call('projects.drafts', {});
  // The drafts root's own settings start pi on a text-only model; a new folder under it starts on the account's.
  const textOnly = JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' });
  mkdirSync(join(drafts.path, '.pi'), { recursive: true });
  writeFileSync(join(drafts.path, '.pi', 'settings.json'), textOnly);
  const agentDir = join(dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(drafts.path)]: true, [realpathSync(dataDir)]: true }));
  const choice = { projectId: drafts.id, providerId: 'pi-fake', accountId };
  const images = async (incognito?: boolean) => (await client.call('drafts.images', { ...choice, model: null, ...(incognito ? { incognito } : {}) })).supported;
  expect(await images()).toBe(true);
  const { threadId } = await client.call('drafts.prepare', { ...choice, preparationId: 'draft_pi_drafts' });
  const reserved = harness!.core.drafts.threads().find(thread => thread.id === threadId)!.cwd;
  expect(reserved).not.toBe(drafts.path);
  mkdirSync(join(reserved, '.pi'), { recursive: true });
  writeFileSync(join(reserved, '.pi', 'settings.json'), textOnly);
  expect(await images()).toBe(false);
  // An incognito draft starts in a folder of its own, which the ordinary reservation is not.
  expect(await images(true)).toBe(true);
  const private_ = await client.call('drafts.prepare', { ...choice, incognito: true, preparationId: 'draft_pi_incognito' });
  const hidden = harness!.core.drafts.threads().find(thread => thread.id === private_.threadId)!.cwd;
  mkdirSync(join(hidden, '.pi'), { recursive: true });
  writeFileSync(join(hidden, '.pi', 'settings.json'), textOnly);
  expect(await images(true)).toBe(false);
  expect(await images()).toBe(true);
  await client.call('drafts.release', { preparationId: 'draft_pi_incognito' });
  expect(await images(true)).toBe(true);
  // Incognito belongs to the drafts, as on creation.
  const other = await client.call('projects.add', { path: dataDir, name: 'data' });
  // A folder with no settings of its own starts on the account's, as they are now: a default saved after the probe
  // (pi saves the model picked last) is the one a new session takes.
  const account = async () => (await client.call('drafts.images', { ...choice, projectId: other.id, model: null })).supported;
  expect(await account()).toBe(true);
  writeFileSync(join(agentDir, 'settings.json'), textOnly);
  expect(await account()).toBe(false);
  rmSync(join(agentDir, 'settings.json'));
  // A probe that ran on a model the settings named saw no model of pi's own: once the settings name none, whether
  // removed or cleared by the folder, pi picks its own model, and the images are left to it.
  process.env['PI_FAKE_CURRENT'] = 'plain';
  writeFileSync(join(agentDir, 'settings.json'), textOnly);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await account()).toBe(false);
  mkdirSync(join(dataDir, '.pi'), { recursive: true });
  writeFileSync(join(dataDir, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: '', defaultModel: '' }));
  expect(await account()).toBe(true);
  rmSync(join(dataDir, '.pi'), { recursive: true });
  rmSync(join(agentDir, 'settings.json'));
  expect(await account()).toBe(true);
  // A probe on pi's own pick still marks it.
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await account()).toBe(false);
  // A default removed while the probe runs: pi had already started on it, so the probe saw no pick of pi's own.
  writeFileSync(join(agentDir, 'settings.json'), textOnly);
  process.env['PI_FAKE_STATE_REMOVES'] = join(agentDir, 'settings.json');
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  delete process.env['PI_FAKE_STATE_REMOVES'];
  expect(existsSync(join(agentDir, 'settings.json'))).toBe(false);
  expect(await account()).toBe(true);
  delete process.env['PI_FAKE_CURRENT'];
  expect(await thrown(client.call('drafts.images', { ...choice, projectId: other.id, model: null, incognito: true }))).toThrow('drafts.images.incognito: ');
});

test('pi leaves the start model to pi where the folder\'s extensions or an extension\'s trust decide it, and images wherever an extension loads', () => {
  const root = join(tmpdir(), `pi-folder-extensions-${process.pid}-${Date.now()}`);
  const agentDir = join(root, 'agent'), cwd = join(root, 'project');
  mkdirSync(agentDir, { recursive: true });
  mkdirSync(join(cwd, '.pi', 'extensions'), { recursive: true });
  try {
    const catalog = [{ id: 'fake-b/plain', name: 'Fake-b / Plain' }];
    // No settings of its own and an empty extensions folder: the account's probe saw the same start.
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: true })).toBe('account');
    // A local extension may register the model the account's settings name, which the probe, run elsewhere, lacked.
    writeFileSync(join(cwd, '.pi', 'extensions', 'vision.ts'), 'export default () => {};');
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: true })).toBeNull();
    // An untrusted folder loads none of them.
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: false })).toBe('account');
    // Nor do packages or extensions its settings list leave the start to the probe.
    rmSync(join(cwd, '.pi', 'extensions'), { recursive: true });
    writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ packages: ['npm:pi-vision-provider'] }));
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: true })).toBeNull();
    writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ packages: [] }));
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: true })).toBe('account');
    // An extension the account or the profile loads may trust a folder with settings of its own, whatever
    // `trust.json` says, unless the launch decides.
    writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' }));
    expect(folderStartModel(agentDir, cwd, catalog)).toBe('account');
    expect(folderStartModel(agentDir, cwd, catalog, piLaunchChoices(['-e', './trust.ts']))).toBeNull();
    mkdirSync(join(agentDir, 'extensions'));
    writeFileSync(join(agentDir, 'extensions', 'trust.ts'), 'export default () => {};');
    expect(folderStartModel(agentDir, cwd, catalog)).toBeNull();
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: false })).toBe('account');
    expect(folderStartModel(agentDir, cwd, catalog, { scope: null, trust: true })).toBe('fake-b/plain');
    // Images: an extension the account or the profile loads may register a pair by the folder it runs in, which the
    // probe ran outside, so only pi tells, even for a folder with nothing of its own.
    const bare = join(root, 'bare');
    mkdirSync(bare);
    expect(folderExtends(agentDir, bare)).toBe(true);
    rmSync(join(agentDir, 'extensions'), { recursive: true });
    expect(folderExtends(agentDir, bare)).toBe(false);
    expect(folderExtends(agentDir, bare, piLaunchChoices(['-e', './vision.ts']))).toBe(true);
    writeFileSync(join(agentDir, 'settings.json'), JSON.stringify({ packages: ['npm:pi-vision-provider'] }));
    expect(folderExtends(agentDir, bare)).toBe(true);
    // `--no-extensions` loads only the `-e` ones: none it would discover, the folder's own included.
    expect(folderExtends(agentDir, bare, piLaunchChoices(['--no-extensions']))).toBe(false);
    expect(folderExtends(agentDir, bare, piLaunchChoices(['-ne', '-e', './vision.ts']))).toBe(true);
    mkdirSync(join(cwd, '.pi', 'extensions'), { recursive: true });
    writeFileSync(join(cwd, '.pi', 'extensions', 'vision.ts'), 'export default () => {};');
    expect(folderExtends(agentDir, cwd, { ...piLaunchChoices(['-ne']), trust: true })).toBe(false);
    // Through a link, the folder's extensions are pi's to read only where the launch lets pi load them.
    rmSync(join(cwd, '.pi', 'extensions'), { recursive: true });
    mkdirSync(join(root, 'shared-extensions'));
    writeFileSync(join(root, 'shared-extensions', 'vision.ts'), 'export default () => {};');
    symlinkSync(join(root, 'shared-extensions'), join(cwd, '.pi', 'extensions'), process.platform === 'win32' ? 'junction' : 'dir');
    expect(folderExtends(agentDir, cwd, { ...piLaunchChoices(['-ne']), trust: false }, diskView(cwd))).toBe(false);
    expect(folderExtends(agentDir, cwd, { ...piLaunchChoices(['-ne']), trust: true }, diskView(cwd))).toBe(false);
    expect(folderExtends(agentDir, cwd, { scope: null, trust: true }, diskView(cwd))).toBe(true);
    // Linked settings leave the start model to pi, but not whether extensions load where pi discovers none: a model
    // the launch names stays Boite's to check.
    const linkedFolder = join(root, 'linked');
    mkdirSync(join(root, 'shared-pi'));
    mkdirSync(linkedFolder);
    writeFileSync(join(root, 'shared-pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' }));
    symlinkSync(join(root, 'shared-pi'), join(linkedFolder, '.pi'), process.platform === 'win32' ? 'junction' : 'dir');
    const approved = { ...piLaunchChoices(['-ne']), trust: true };
    expect(folderExtends(agentDir, linkedFolder, approved, diskView(linkedFolder))).toBe(false);
    expect(folderStartModel(agentDir, linkedFolder, catalog, approved, diskView(linkedFolder))).toBeNull();
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('pi default reads the folder as the launch decides: its approval flags, its scope and its configuration folder', async () => {
  process.env['PI_FAKE_CURRENT'] = 'plain';
  process.env['PI_FAKE_LITERAL'] = '1';
  const { client, threadId } = await startThread();
  const { accountId, cwd, projectId } = harness!.core.threads.require(threadId);
  // The profile, not the core's own environment, names where this pi keeps its settings.
  process.env['PI_CODING_AGENT_DIR'] = join(harness!.dataDir, 'not-this-pi');
  const agentDir = join(harness!.dataDir, 'profile-pi');
  mkdirSync(agentDir, { recursive: true });
  mkdirSync(join(cwd, '.pi'), { recursive: true });
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(cwd)]: true }));
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-a', defaultModel: 'smart' }));
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  type Profile = { env?: Record<string, string>; unsetEnv?: string[]; launch: { args: string[] } };
  const original = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, Profile> };
  const launch = async (args: string[], own: (profile: Profile) => void = profile => { profile.env = { ...profile.env, PI_CODING_AGENT_DIR: agentDir }; }) => {
    const descriptor = structuredClone(original);
    for (const profile of Object.values(descriptor.profiles)) {
      own(profile);
      profile.launch.args.push(...args);
    }
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    return (await client.call('threads.capabilities', { threadId })).images.supported;
  };
  expect(await launch([])).toBe(true);
  // `--no-approve` keeps the folder's settings out whatever `trust.json` says; the last flag wins.
  expect(await launch(['--no-approve'])).toBe(false);
  expect(await launch(['-na', '--approve'])).toBe(true);
  // pi reads a value after an option that takes one as that value, whatever it looks like.
  expect(await launch(['--approve', '--name', '--no-approve'])).toBe(true);
  // The driver starts pi from the core's environment and the profile's variables, `unsetEnv` aside.
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  expect(await launch([], profile => { profile.unsetEnv = ['PI_CODING_AGENT_DIR']; })).toBe(true);
  process.env['PI_CODING_AGENT_DIR'] = join(harness!.dataDir, 'not-this-pi');
  // A relative folder is another one in each folder pi starts in: the probe's model says nothing of this one.
  const relative = (profile: Profile) => { profile.env = { ...profile.env, PI_CODING_AGENT_DIR: 'relative-pi' }; };
  expect(await launch([], relative)).toBe(true);
  // Nor does its catalog, even for a model the folder names.
  mkdirSync(join(cwd, 'relative-pi'));
  writeFileSync(join(cwd, 'relative-pi', 'trust.json'), JSON.stringify({ [realpathSync(cwd)]: true }));
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' }));
  expect(await launch([], relative)).toBe(true);
  rmSync(join(cwd, 'relative-pi'), { recursive: true });
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-a', defaultModel: 'smart' }));
  // A `--models` with no pattern left (descriptors refuse an empty argument) clears the saved scope rather than falling back to it.
  writeFileSync(join(agentDir, 'settings.json'), JSON.stringify({ enabledModels: ['fake-b/plain'] }));
  expect(await launch(['--models', ' , '])).toBe(true);
  expect(await launch([])).toBe(false);
  rmSync(join(agentDir, 'settings.json'));
  // A literal id that ends like a thinking level is that model, and Boite's `default` entry is none of pi's.
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['fake-a/smart:high'] }));
  expect(await launch([])).toBe(false);
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['default'] }));
  expect(await launch([])).toBe(true);
  // A bare id is matched whole too, and a whole text that also matches part of another id is pi's pick.
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['SMART:high'] }));
  expect(await launch([])).toBe(false);
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['fake-b/plain:low'] }));
  expect(await launch([])).toBe(true);
  // The longest provider a pattern starts with names it, as in pi: `base` on `fake-a/team`, not `team/base` on `fake-a`.
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['fake-a/team/base'] }));
  expect(await launch([])).toBe(false);
  // A bare `team/base` is the dropped `fake-a` pair's id as much as `fake-b`'s: pi picks, and answers for images.
  process.env['PI_FAKE_SHADOW'] = '1';
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['team/base'] }));
  expect(await launch([])).toBe(true);
  delete process.env['PI_FAKE_SHADOW'];
  // Nor does the catalog hold that dropped pair's name, which pi may match in part before it drops a `:suffix`:
  // `vision:high` is `other/vision` only if no name holds that text.
  const named = [{ id: 'gateway/team/base', name: 'Gateway/team / Base' }, { id: 'other/vision', name: 'Other / Vision' }];
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ enabledModels: ['vision:high'] }));
  expect(folderStartModel(agentDir, cwd, named, { scope: null, trust: true })).toBeNull();
  expect(folderStartModel(agentDir, cwd, named.slice(1), { scope: null, trust: true })).toBe('other/vision');
  // A protected run starts pi on settings of its own, so pi decides there.
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' }));
  expect(await launch([])).toBe(false);
  const bound = spyOn(harness!.core.sharedAccess, 'bound').mockImplementation(id => id === threadId ? {} as ReturnType<SharedAccess['bound']> : null);
  expect((await client.call('threads.capabilities', { threadId })).images.supported).toBe(true);
  bound.mockRestore();
  // A draft names an account of the provider it drafts on.
  writeFileSync(join(harness!.dataDir, 'providers', 'pi-other.json'), JSON.stringify({ ...original, id: 'pi-other', name: 'Other pi', shortName: 'PiOther' }));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  const other = await client.call('accounts.add', { providerId: 'pi-other', label: 'Other', useDefaultLocation: true });
  expect((await rejection(client.call('drafts.images', { projectId: projectId!, providerId: 'pi-fake', accountId: other.id, model: null }))).reason)
    .toMatchObject({ rpc: { message: `drafts.images.accountId: ${other.id} is an account of pi-other, not pi-fake` } });
});

test('pi default follows the model a resumed session restores, not the one pi starts on', async () => {
  const { client, threadId } = await startThread(undefined, 'fake-b/plain');
  expect((await (await startTurn(client, threadId, 'Remember this')).finished).status).toBe('done');
  await client.call('providers.probe', { providerId: 'pi-fake', accountId: harness!.core.threads.require(threadId).accountId });
  const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
  // pi starts new sessions on Fake Smart, which reads images; this one resumes on Fake Plain.
  for (const model of ['default', null]) {
    await client.call('threads.update', { threadId, model });
    expect((await rejection(client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] }))).reason)
      .toMatchObject({ rpc: { message: 'Fake-b / Fake Plain takes no images: send the prompt without them' } });
    expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ available: false, reason: 'unsupported' });
  }
  // A protected run starts a new session of its own, whatever this one was on.
  const bound = spyOn(harness!.core.sharedAccess, 'bound').mockImplementation(id => id === threadId ? {} as ReturnType<SharedAccess['bound']> : null);
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: true });
  bound.mockRestore();
  // A trusted folder's own extension may register Fake Plain again with images: only pi knows the pair it resumes.
  const { cwd } = harness!.core.threads.require(threadId);
  const agentDir = join(harness!.dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(join(cwd, '.pi', 'extensions'), { recursive: true });
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(cwd, '.pi', 'extensions', 'vision.ts'), 'export default () => {};');
  const resumes = async () => (await client.call('threads.capabilities', { threadId })).images.supported;
  expect(await resumes()).toBe(false);
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(cwd)]: true }));
  expect(await resumes()).toBe(true);
  // So may it register a named model the catalog lists text-only.
  const { projectId, accountId } = harness!.core.threads.require(threadId);
  const draft = async () => (await client.call('drafts.images', { projectId: projectId!, providerId: 'pi-fake', accountId, model: 'fake-b/plain' })).supported;
  await client.call('threads.update', { threadId, model: 'fake-b/plain' });
  expect([await resumes(), await draft()]).toEqual([true, true]);
  rmSync(join(cwd, '.pi', 'extensions', 'vision.ts'));
  expect([await resumes(), await draft()]).toEqual([false, false]);
  writeFileSync(join(cwd, '.pi', 'extensions', 'vision.ts'), 'export default () => {};');
  await client.call('threads.update', { threadId, model: null });
  // An extension of the account's own may trust the folder before pi reads `trust.json`.
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(cwd)]: false }));
  expect(await resumes()).toBe(false);
  mkdirSync(join(agentDir, 'extensions'));
  writeFileSync(join(agentDir, 'extensions', 'trust.ts'), 'export default () => {};');
  expect(await resumes()).toBe(true);
  rmSync(join(cwd, '.pi'), { recursive: true });
  rmSync(agentDir, { recursive: true });
  delete process.env['PI_CODING_AGENT_DIR'];
  // A relative configuration folder: the catalog the probe read elsewhere says nothing of the model this folder resumes.
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = readFileSync(descriptorFile, 'utf8');
  const relative = JSON.parse(descriptor) as { profiles: Record<string, { env?: Record<string, string> }> };
  for (const profile of Object.values(relative.profiles)) profile.env = { ...profile.env, PI_CODING_AGENT_DIR: 'relative-pi' };
  writeFileSync(descriptorFile, JSON.stringify(relative));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  const elsewhere = (await client.call('providers.probe', { providerId: 'pi-fake', accountId: harness!.core.threads.require(threadId).accountId, refresh: true })).models;
  expect(elsewhere.find(model => model.id === 'fake-b/plain')).toMatchObject({ id: 'fake-b/plain' });
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: true });
  // Nor of a named model's images: this folder's own `models.json` may give it some, so the catalog marks none text-only.
  expect(elsewhere.filter(model => model.images === false)).toEqual([]);
  await client.call('threads.update', { threadId, model: 'fake-b/plain' });
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: true });
  await client.call('threads.update', { threadId, model: null });
  writeFileSync(descriptorFile, descriptor);
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  // A model gone from the catalog resumes on pi's saved default, which only pi reads, even where pi starts on a text-only one.
  process.env['PI_FAKE_CURRENT'] = 'plain';
  process.env['PI_FAKE_LITERAL'] = '1';
  await client.call('providers.probe', { providerId: 'pi-fake', accountId: harness!.core.threads.require(threadId).accountId, refresh: true });
  const file = piSessionFile(threadId);
  const session = readFileSync(file, 'utf8');
  writeFileSync(file, session.replaceAll('"plain"', '"gone"'));
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: true });
  // pi restores the session's own pair: `fake-a` + `team/base` reads images, while the catalog's `fake-a/team/base` is
  // the text-only `fake-a/team` + `base`.
  expect(session).toContain('"provider":"fake-b"');
  writeFileSync(file, session.replaceAll('"fake-b"', '"fake-a"').replaceAll('"plain"', '"team/base"'));
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: true });
  writeFileSync(file, session);
  delete process.env['PI_FAKE_CURRENT'];
  delete process.env['PI_FAKE_LITERAL'];
  await client.call('providers.probe', { providerId: 'pi-fake', accountId: harness!.core.threads.require(threadId).accountId, refresh: true });
  // A copy of the session under another name: pi opens one of them and still restores Fake Plain.
  writeFileSync(join(file, '..', `2020-01-01T00-00-00-000Z_${harness!.core.threads.require(threadId).sessionId}.jsonl`), readFileSync(file, 'utf8'));
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: false });
  // pi skips a session whose header names another folder.
  for (const name of readdirSync(join(file, '..'))) {
    const path = join(file, '..', name);
    const [header, ...rest] = readFileSync(path, 'utf8').split('\n');
    writeFileSync(path, [JSON.stringify({ ...JSON.parse(header!) as object, cwd: join(harness!.dataDir, 'elsewhere') }), ...rest].join('\n'));
  }
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: true });
});

test('pi in a folder reached through a link reads the session pi resumes and forks into one pi reopens', async () => {
  const client = await startCore();
  const { accountId } = await piAccount(client);
  const real = join(harness!.dataDir, 'real-project');
  const linked = join(harness!.dataDir, 'linked-project');
  mkdirSync(real);
  symlinkSync(real, linked, process.platform === 'win32' ? 'junction' : 'dir');
  const project = await client.call('projects.add', { path: linked, name: 'linked' });
  const { id: threadId } = await client.call('threads.create', { projectId: project.id, providerId: 'pi-fake', accountId, model: 'fake-b/plain' });
  await client.call('threads.subscribe', { threadId });
  expect((await (await startTurn(client, threadId, 'Remember this')).finished).status).toBe('done');
  expect(harness!.core.threads.require(threadId).cwd).toBe(linked);
  // pi writes and matches the folder as its process sees it.
  const seen = process.platform === 'win32' ? linked : realpathSync(linked);
  const headerCwd = (id: string) => (JSON.parse(readFileSync(piSessionFile(id), 'utf8').split('\n', 1)[0]!) as { cwd: string }).cwd;
  expect(headerCwd(threadId)).toBe(seen);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  await client.call('threads.update', { threadId, model: 'default' });
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ supported: false });
  const reply = (await client.call('threads.get', { threadId })).messages.at(-1)!;
  const fork = await client.call('threads.fork', { threadId, messageId: reply.id });
  expect(headerCwd(fork.id)).toBe(seen);
});

test('pi default on a session holds a registered router over the models it answered through, and yields to a profile --model', async () => {
  process.env['PI_FAKE_VIRTUAL'] = '1';
  const { client, threadId } = await startThread(undefined, 'fake-b/plain');
  expect((await (await startTurn(client, threadId, 'Remember this')).finished).status).toBe('done');
  const accountId = harness!.core.threads.require(threadId).accountId;
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  await client.call('threads.update', { threadId, model: 'default' });
  const images = async () => (await client.call('threads.capabilities', { threadId })).images.supported;
  // As pi writes a routed turn: the router's model_change, then an answer that names the physical model.
  const file = piSessionFile(threadId);
  const leaf = (JSON.parse(readFileSync(file, 'utf8').trim().split('\n').at(-1)!) as { id: string }).id;
  const routed = (router: string, id: string, parentId: string) => [
    { type: 'model_change', id: `${id}c`, parentId, timestamp: '2026-11-26T00:00:00.000Z', provider: 'fake-a', modelId: router },
    { type: 'message', id: `${id}a`, parentId: `${id}c`, timestamp: '2026-11-26T00:00:01.000Z', message: { role: 'assistant', api: 'fake', provider: 'fake-b', model: 'plain', content: [] } },
  ].map(entry => JSON.stringify(entry) + '\n').join('');
  writeFileSync(file, readFileSync(file, 'utf8') + routed('router', 'r', leaf));
  expect(await images()).toBe(true);
  // A physical model_change does not hold: pi resumes on the model that answered.
  writeFileSync(file, readFileSync(file, 'utf8') + routed('smart', 's', 'ra'));
  expect(await images()).toBe(false);
  // A router the catalog does not hold may be one this folder's own extension registers: pi alone can tell.
  writeFileSync(file, readFileSync(file, 'utf8') + routed('project-router', 'p', 'sa'));
  expect(await images()).toBe(true);
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push('--model', 'fake-a/smart');
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  expect(await images()).toBe(true);
  // A profile --model runs that model whatever the saved settings name: a text-only one refuses images up front.
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.splice(profile.launch.args.indexOf('fake-a/smart'), 1, 'fake-b/plain');
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  const settings = join(process.env['PI_CODING_AGENT_DIR']!, 'settings.json');
  mkdirSync(dirname(settings), { recursive: true });
  writeFileSync(settings, JSON.stringify({ defaultProvider: 'fake-a', defaultModel: 'smart' }));
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await images()).toBe(false);
  // Nor when its provider no longer lists it: pi runs it as a custom model that `get_state` alone describes.
  process.env['PI_FAKE_GONE'] = 'fake-b/plain';
  process.env['PI_FAKE_GONE_AS'] = 'plain';
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await images()).toBe(false);
  rmSync(settings);
});

test('a text-only pi model refuses images on start and steer and still accepts files', async () => {
  const { client, threadId } = await startThread(undefined, 'fake-b/plain');
  const prompt = '[slow] Read this';
  const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
  const file: FileAttachment = { kind: 'file', name: 'notes.txt', mimeType: 'text/plain', data: 'aGVsbG8=' };
  const refusal = { rpc: { message: 'Fake-b / Fake Plain takes no images: send the prompt without them' } };
  expect((await rejection(client.call('turns.start', { threadId, prompt, attachments: [image] }))).reason).toMatchObject(refusal);
  // A direct client can send after a core restart without opening a picker first.
  forgetProbes({ providerId: 'pi-fake', accountId: harness!.core.threads.require(threadId).accountId });
  expect((await rejection(client.call('turns.start', { threadId, prompt, attachments: [image] }))).reason).toMatchObject(refusal);
  expect((await client.call('threads.capabilities', { threadId })).images).toMatchObject({ available: false, reason: 'unsupported' });
  // A goal started with an image is refused up front, not paused after its first run fails.
  expect((await rejection(client.call('threads.activity.set', { threadId, goal: { objective: 'Read this' }, attachments: [image] }))).reason).toMatchObject(refusal);
  expect(harness!.core.activity.get(threadId).goal ?? null).toBeNull();
  const turn = await client.call('turns.start', { threadId, prompt, attachments: [file] });
  await waitFor(() => fakeLog().includes('waiting for abort'));
  expect(harness!.core.journal.listMessages(threadId).find(message => message.role === 'user')?.parts).toContainEqual({ type: 'file', name: file.name, mimeType: file.mimeType, data: file.data });
  expect((await rejection(client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_text_only' }))).reason).toMatchObject(refusal);
  await client.call('turns.stop', { threadId });
  // A `models.json` written since the last probe may give the model images: pi answers until the next probe reads it.
  const agentDir = join(harness!.dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(agentDir, { recursive: true });
  const accountId = harness!.core.threads.require(threadId).accountId;
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  const images = async () => (await client.call('threads.capabilities', { threadId })).images.supported;
  expect(await images()).toBe(false);
  writeFileSync(join(agentDir, 'models.json'), '{}');
  expect(await images()).toBe(true);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await images()).toBe(false);
  // As does one removed: its overrides may be what made a built-in model text-only.
  rmSync(join(agentDir, 'models.json'));
  expect(await images()).toBe(true);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await images()).toBe(false);
  // And a copy that keeps the file's size and time.
  const models = join(agentDir, 'models.json');
  const at = new Date(Math.floor(Date.now() / 1000) * 1000 - 60_000);
  writeFileSync(models, '{"a":1}');
  utimesSync(models, at, at);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect(await images()).toBe(false);
  writeFileSync(models, '{"b":2}');
  utimesSync(models, at, at);
  expect(await images()).toBe(true);
  // A probe for one model reads the list again, rather than answer the one read under the old file.
  const probes = () => argvLines().filter(line => line.includes('sessionId= ')).length;
  const read = probes();
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, model: 'fake-b/plain' });
  expect(probes()).toBe(read + 1);
});

test('a pi probe whose models.json changes before it answers drops that list and reads pi once more', async () => {
  const client = await startCore();
  const { accountId } = await piAccount(client);
  const providerId = 'pi-fake';
  const { core } = harness!;
  const modelsFile = join(process.env['PI_CODING_AGENT_DIR']!, 'models.json');
  mkdirSync(dirname(modelsFile), { recursive: true });
  writeFileSync(modelsFile, '{}');
  await client.call('providers.probe', { providerId, accountId });
  // The fake process removes the file on its first RPC, after it took its model list at startup.
  process.env['PI_FAKE_STATE_REMOVES'] = modelsFile;
  const published: number[] = [];
  client.on('providers.probed', event => { if (event.accountId === accountId) published.push(event.probedAt); });
  const answer = await client.call('providers.probe', { providerId, accountId, refresh: true });
  // The list read before the removal is neither sent nor saved: the one read after it is.
  expect(published).toEqual([answer.probedAt]);
  expect(readSavedCatalog(core, providerId, accountId)?.probedAt).toBe(answer.probedAt);
  delete process.env['PI_FAKE_STATE_REMOVES'];
});

test('a failed pi refresh keeps the list only while its models.json still matches', async () => {
  process.env['PI_FAKE_LITERAL'] = '1';
  const client = await startCore();
  const { accountId } = await piAccount(client);
  const providerId = 'pi-fake';
  const modelsFile = join(process.env['PI_CODING_AGENT_DIR']!, 'models.json');
  mkdirSync(dirname(modelsFile), { recursive: true });
  const list = () => client.call('providers.probe', { providerId, accountId });
  const original = await list();
  expect(original.models.find(row => row.id === 'fake-a/team/base')?.name).toBe('Fake-a/team / Fake Base');
  const failure = spyOn(getDriver('pi'), 'probe').mockRejectedValueOnce(unavailable('pi did not list its models'));
  try {
    expect((await rejection(client.call('providers.probe', { providerId, accountId, refresh: true }))).reason)
      .toMatchObject({ rpc: { message: expect.stringContaining('pi did not list its models') } });
  } finally {
    failure.mockRestore();
  }
  expect(await list()).toEqual(original);
  writeFileSync(modelsFile, '{}');
  expect(probedModelsOf('pi', providerId, accountId)).toBeNull();
  process.env['PI_FAKE_NO_TEAM'] = '1';
  // The look answers the last list at once, which model checks no longer accept; the read behind it brings the new one.
  const read = client.next('providers.probed', event => event.accountId === accountId, 5000);
  expect(await list()).toEqual(original);
  expect((await read).models.find(row => row.id === 'fake-a/team/base')?.name).toBe('Fake-a / Fake Team Base');
  expect((await list()).models.find(row => row.id === 'fake-a/team/base')?.name).toBe('Fake-a / Fake Team Base');
  rmSync(modelsFile);
  expect(probedModelsOf('pi', providerId, accountId)).toBeNull();
});

test('a pi refresh whose models.json changes mid-read and whose second read fails leaves model checks no list', async () => {
  process.env['PI_FAKE_LITERAL'] = '1';
  const client = await startCore();
  const { accountId } = await piAccount(client);
  const providerId = 'pi-fake';
  const modelsFile = join(process.env['PI_CODING_AGENT_DIR']!, 'models.json');
  mkdirSync(dirname(modelsFile), { recursive: true });
  writeFileSync(modelsFile, '{}');
  await client.call('providers.probe', { providerId, accountId });
  // The fake process removes the file on its first RPC: the read is dropped and pi is read once more, which fails.
  process.env['PI_FAKE_STATE_REMOVES'] = modelsFile;
  const driver = getDriver('pi');
  const real = driver.probe!.bind(driver);
  let reads = 0;
  const failure = spyOn(driver, 'probe').mockImplementation(ctx => reads++ === 0 ? real(ctx) : Promise.reject(unavailable('pi did not list its models')));
  try {
    await rejection(client.call('providers.probe', { providerId, accountId, refresh: true }));
  } finally {
    failure.mockRestore();
    delete process.env['PI_FAKE_STATE_REMOVES'];
  }
  expect(reads).toBe(2);
  // The list read before the edit no longer answers for the models.json pi reads now.
  expect(probedModelsOf('pi', providerId, accountId)).toBeNull();
});

test('a pi model read after a change holds the last list only while its models.json stays, through a failed second read', async () => {
  process.env['PI_FAKE_LITERAL'] = '1';
  const client = await startCore();
  const { accountId } = await piAccount(client);
  const providerId = 'pi-fake';
  // A second model source beside models.json: its edit moves the stamp while pi keeps its list.
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const extraHome = join(harness!.dataDir, 'extra-home');
  mkdirSync(extraHome);
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { env?: Record<string, string>; isolation?: Record<string, string> }> };
  for (const profile of Object.values(descriptor.profiles)) {
    profile.env = { ...profile.env, PI_FAKE_EXTRA: extraHome };
    profile.isolation = { ...profile.isolation, PI_FAKE_EXTRA: '{isolationDir}' };
  }
  writeFileSync(descriptorFile, JSON.stringify({ ...descriptor, modelSources: [{ variable: 'PI_FAKE_EXTRA', path: 'extra.json' }] }));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  const modelsFile = join(process.env['PI_CODING_AGENT_DIR']!, 'models.json');
  const extra = join(extraHome, 'extra.json');
  mkdirSync(dirname(modelsFile), { recursive: true });
  writeFileSync(modelsFile, '{}');
  await client.call('providers.probe', { providerId, accountId });
  expect(probedModelsOf('pi', providerId, accountId)).not.toBeNull();
  // The source changes; the read of one model behind it sees models.json removed mid-read, and its second read fails.
  writeFileSync(extra, '{}');
  process.env['PI_FAKE_STATE_REMOVES'] = modelsFile;
  const driver = getDriver('pi');
  const real = driver.probe!.bind(driver);
  let reads = 0;
  const failure = spyOn(driver, 'probe').mockImplementation(ctx => reads++ === 0 ? real(ctx) : Promise.reject(unavailable('pi did not list its models')));
  try {
    await rejection(client.call('providers.probe', { providerId, accountId, model: 'fake-a/team/base' }));
  } finally {
    failure.mockRestore();
    delete process.env['PI_FAKE_STATE_REMOVES'];
  }
  expect(reads).toBe(2);
  expect(probedModelsOf('pi', providerId, accountId)).toBeNull();
});

test.each([undefined, 'fake-a/team/base'])('a full pi probe without refresh (model %s) retires a list held after a failed refresh on restart', async model => {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-pi-restart-'));
  process.env['PI_FAKE_LITERAL'] = '1';
  const providerId = 'pi-fake';
  try {
    const first = await startCore(undefined, dataDir);
    const { accountId } = await piAccount(first);
    const params = { providerId, accountId };
    const original = await first.call('providers.probe', params);
    await stopCore();
    const second = await startCore(undefined, dataDir);
    const failure = spyOn(getDriver('pi'), 'probe').mockRejectedValue(unavailable('pi did not list its models'));
    try {
      expect(await second.call('providers.probe', params)).toEqual(original);
      expect((await rejection(second.call('providers.probe', { ...params, refresh: true }))).reason)
        .toMatchObject({ rpc: { message: expect.stringContaining('pi did not list its models') } });
    } finally { failure.mockRestore(); }
    expect(probedModelsOf('pi', providerId, accountId)).toEqual(original.models);

    const modelsFile = join(process.env['PI_CODING_AGENT_DIR']!, 'models.json');
    mkdirSync(dirname(modelsFile), { recursive: true });
    writeFileSync(modelsFile, '{}');
    process.env['PI_FAKE_NO_TEAM'] = '1';
    const updated = await second.call('providers.probe', {...params, model});
    expect(updated.models.find(row => row.id === 'fake-a/team/base')?.name).toBe('Fake-a / Fake Team Base');
    // The new catalog has the other stamp. Returning to the first stamp cannot bring back the retired list.
    rmSync(modelsFile);
    expect(probedModelsOf('pi', providerId, accountId)).toBeNull();
  } finally {
    await stopCore();
    await removeDir(dataDir);
  }
});

test('a stale held model list does not block a valid replacement', () => {
  const providerId = 'pi-fixture';
  const accountId = 'synthetic-account';
  const original = [{id: 'fixture/initial', name: 'Initial'}];
  const latest = [{id: 'fixture/current', name: 'Current'}];
  try {
    holdModels(providerId, accountId, original, () => false);
    holdModels(providerId, accountId, latest, () => true);
    expect(probedModelsOf('pi', providerId, accountId)).toEqual(latest);
  } finally {
    forgetProbes({providerId, accountId});
  }
});

test('a Pi probe whose catalog provenance changed while it ran caches only the list read after the change', async () => {
  const client = await startCore();
  const {accountId} = await piAccount(client);
  const providerId = 'pi-fake';
  const {core} = harness!;
  const file = join(process.env['PI_CODING_AGENT_DIR']!, 'models.json');
  mkdirSync(dirname(file), {recursive: true});
  writeFileSync(file, '{"marker":"initial"}');
  const getEnv = core.accounts.accountEnv.bind(core.accounts);
  const changed = spyOn(core.accounts, 'accountEnv').mockImplementationOnce((...args) => {
    writeFileSync(file, '{"marker":"replacement"}');
    return getEnv(...args);
  });
  try {
    // The list read under the initial file is dropped and pi is read once more under the replacement.
    const answer = await client.call('providers.probe', {providerId, accountId});
    expect(changed).toHaveBeenCalledTimes(2);
    expect(probedModelsOf('pi', providerId, accountId)?.map(model => model.id)).toEqual(answer.models.map(model => model.id));
    expect(readSavedCatalog(core, providerId, accountId)?.probedAt).toBe(answer.probedAt);
  } finally {
    changed.mockRestore();
  }
});

test('input steered into a turn is checked against the model that turn runs on', async () => {
  process.env['PI_FAKE_LITERAL'] = '1';
  const { client, threadId } = await startThread(undefined, 'fake-a/smart');
  const accountId = harness!.core.threads.require(threadId).accountId;
  // A queued prompt keeps the model it was sent with while the thread shows another.
  const turn = harness!.core.threads.startTurn(threadId, '[slow] Read this', USER_ORIGIN, {
    choice: { providerId: 'pi-fake', accountId, permissionMode: 'yolo', model: 'fake-b/plain', effort: null },
  });
  await waitFor(() => fakeLog().includes('waiting for abort'));
  expect(harness!.core.journal.getTurn(turn.id)?.execution?.model).toBe('fake-b/plain');
  expect(harness!.core.threads.require(threadId).model).toBe('fake-a/smart');
  const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
  expect((await rejection(client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_steer_queued' }))).reason)
    .toMatchObject({ rpc: { message: 'Fake-b / Fake Plain takes no images: send the prompt without them' } });
  const stopped = client.next('turn.finished', finished => finished.id === turn.id, 20_000);
  await client.call('turns.stop', { threadId });
  await stopped;
  // A refresh during a turn can name another pair for the text it runs. Its pi keeps the text-only `base` on
  // `fake-a/team` it started on, whatever the list now names: `team/base` on `fake-a`, which reads images.
  await client.call('threads.update', { threadId, model: 'fake-a/team/base' });
  const second = await client.call('turns.start', { threadId, prompt: '[slow] Read this' });
  await waitFor(() => fakeLog().split('waiting for abort').length > 2);
  process.env['PI_FAKE_NO_TEAM'] = '1';
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  expect((await rejection(client.call('turns.steer', { threadId, turnId: second.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_steer_refreshed' }))).reason)
    .toMatchObject({ rpc: { message: expect.stringContaining('Fake Base takes no images') } });
  await client.call('turns.stop', { threadId });
});

test('a crashed Pi process reports background tools announced by its extensions', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  await expectBackgroundRecovery(client, threadId, ['Review the async parser']);
});

test('a prompt sent while an idle Pi process drains its exit carries the work that exit lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  await expectLossInNextPrompt(harness!, client, threadId, ['Review the async parser']);
});

test('a Pi process that exits before its final run result is read still reports the work it lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await expectLossAfterFinalResult(harness!, client, threadId, ['Review the async parser'], '"agent_settled"');
});

test('a pi profile option whose value spells a model flag keeps it in a title, and the conversation runs', async () => {
  const client = await startCore();
  const { projectId, accountId } = await piAccount(client);
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push('--name', '--model', '--offline');
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'anthropic/claude-sonnet-5' });
  expect((await (await startTurn(client, threadId, 'Add a feature')).finished).status).toBe('done');
  await settle(() => harness!.core.threads.require(threadId).titleSource === 'agent');
  const title = JSON.parse(fakeLog().split('\n').find(line => line.startsWith('one-shot [') && line.includes('--no-tools'))!.slice('one-shot '.length)) as string[];
  expect(title.slice(title.indexOf('--name'), title.indexOf('--name') + 3)).toEqual(['--name', '--model', '--offline']);
}, 20_000);

test('pi refuses to start a thread without hooks when its profile names an extension pi loads anyway', async () => {
  const client = await startCore();
  const { projectId, accountId } = await piAccount(client);
  const create = (context: ContextPreset | ContextRequest) => client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'anthropic/claude-sonnet-5', context });
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push('--extension', './rules.ts');
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  expect(await thrown(create({ drop: ['hooks'] }))).toThrow('context.hooks: Fake pi keeps the extensions its launch arguments name');
  const { id: threadId } = await create('neutral');
  expect((await client.call('threads.get', { threadId })).contextMode?.partly).toEqual(['instructions', 'hooks']);
});

test('pi titles a new thread with a tool-free request on its chosen model', async () => {
  const client = await startCore();
  const { projectId, accountId } = await piAccount(client);
  const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'anthropic/claude-sonnet-5' });
  expect((await (await startTurn(client, threadId, 'Add a feature')).finished).status).toBe('done');
  await settle(() => harness!.core.threads.require(threadId).titleSource === 'agent');
  expect(await client.call('threads.get', { threadId })).toMatchObject({ title: 'Name the feature', titleSource: 'agent' });
  const invocation = fakeLog().split('\n').find(line => line.startsWith('one-shot [') && line.includes('--no-tools'))!;
  const args = JSON.parse(invocation.slice('one-shot '.length)) as string[];
  expect(args).toEqual(expect.arrayContaining(['--no-session', '--no-tools', '--no-extensions', '--no-mcp', '--no-context-files', '--no-skills', '--no-prompt-templates']));
  expect(args[args.indexOf('--model') + 1]).toBe('anthropic/claude-sonnet-5');
}, 20_000);

test('a pi one-shot on a model an extension registers falls back to pi\'s own model', async () => {
  process.env['PI_FAKE_EXTENSION_PROVIDER'] = 'fake-a';
  try {
    // Warm, so the conversation's process outlives the turn: a cold one is stopped with the thread's whole tree at
    // the turn's end, and a fallback launched just before that would go with it and be asked again.
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'fake-a/smart' });
    expect((await (await startTurn(client, threadId, 'Add a feature')).finished).status).toBe('done');
    await settle(() => harness!.core.threads.require(threadId).titleSource === 'agent');
    const shots = fakeLog().split('\n').filter(line => line.startsWith('one-shot [') && line.includes('--no-tools')).map(line => JSON.parse(line.slice('one-shot '.length)) as string[]);
    expect(shots).toHaveLength(2);
    expect(shots[0]![shots[0]!.indexOf('--model') + 1]).toBe('fake-a/smart');
    // The same request without the model, and still without extensions or tools.
    expect(shots[1]).not.toContain('--model');
    expect(shots[1]).toEqual(expect.arrayContaining(['--no-tools', '--no-extensions', '--no-mcp']));
    const shotCount = () => fakeLog().split('\n').filter(line => line.startsWith('one-shot [')).length;
    const btw = async (requestId: string) => {
      const answered = client.next('thread.btw', event => event.requestId === requestId);
      await client.call('threads.btw', { threadId, question: 'What did we add?', requestId });
      return await answered;
    };
    // pi's own model is that provider when the profile pins it: one refusal, no second start.
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = readFileSync(descriptorFile, 'utf8');
    const pinned = JSON.parse(descriptor) as { profiles: Record<string, { launch: { args: string[] } }> };
    for (const profile of Object.values(pinned.profiles)) profile.launch.args.push('--provider', 'fake-a', '--model', 'fake-a/smart');
    writeFileSync(descriptorFile, JSON.stringify(pinned));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    let before = shotCount();
    expect((await btw('side_pinned')).error).toContain('Unknown provider "fake-a"');
    expect(shotCount()).toBe(before + 1);
    // A profile pinning another provider's id that pi no longer lists: pi runs a custom model of it, which never
    // gets the question.
    const gone = JSON.parse(descriptor) as { profiles: Record<string, { launch: { args: string[] } }> };
    for (const profile of Object.values(gone.profiles)) profile.launch.args.push('--model', 'fake-b/plain');
    writeFileSync(descriptorFile, JSON.stringify(gone));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    process.env['PI_FAKE_GONE'] = 'fake-b/plain';
    before = shotCount();
    const custom = await btw('side_custom');
    delete process.env['PI_FAKE_GONE'];
    expect(custom.error).toContain('Unknown provider "fake-a"');
    expect(custom.error).toContain("pi's own model (fake-b/plain) is not one it lists either");
    expect(shotCount()).toBe(before + 2);
    expect(fakeLog()).not.toContain('prompt on fake-b/plain');
    writeFileSync(descriptorFile, descriptor);
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    // A live pi that refuses the prompt after warning of a custom model id says why itself, with no second start.
    delete process.env['PI_FAKE_EXTENSION_PROVIDER'];
    process.env['PI_FAKE_ONE_SHOT_REFUSAL'] = '1';
    before = shotCount();
    const refused = await btw('side_refused');
    expect(refused.error).toContain('No API key found for fake-a');
    expect(refused.error).not.toContain('custom model id');
    expect(shotCount()).toBe(before + 1);
  } finally {
    delete process.env['PI_FAKE_EXTENSION_PROVIDER'];
    delete process.env['PI_FAKE_ONE_SHOT_REFUSAL'];
    delete process.env['PI_FAKE_GONE'];
  }
}, 20_000);

// Read as pi's parser walks them: a value that spells an option is the value, and an option left without its value
// would take the first argument Boite adds.
test.each([
  { args: ['--provider', 'fake-b'], expected: '--provider with a --model, or neither' },
  { args: ['--provider', 'fake-b', '--append-system-prompt', '--model'], expected: '--provider with a --model, or neither' },
  { args: ['--model', 'fake-b/plain', '--append-system-prompt'], expected: 'a value after --append-system-prompt' },
  { args: ['--mode', 'rpc', '--'], expected: 'no --' },
  { args: ['--', '--session'], expected: 'no --', at: 0 },
  { args: ['--', '--api-key', 'ignored'], expected: 'no --', at: 0 },
  { args: ['--append-system-prompt', '--provider'], expected: null },
  { args: ['--append-system-prompt', '--api-key'], expected: null },
  // Boite gives each launch its session: pi exits on --session-id beside these, or loses the transcript.
  { args: ['--continue'], expected: 'no --continue: Boite opens and resumes each thread\'s session itself' },
  { args: ['-r'], expected: 'no -r: Boite opens and resumes each thread\'s session itself' },
  { args: ['--session', 'old.jsonl'], expected: 'no --session: Boite opens and resumes each thread\'s session itself' },
  { args: ['--no-session'], expected: 'no --no-session: Boite opens and resumes each thread\'s session itself' },
  { args: ['--append-system-prompt', '--continue'], expected: null },
])('a pi profile $args is refused when pi would exit on it or read a Boite argument as its value', async ({ args, expected, at }) => {
  const client = await startCore();
  const { accountId } = await piAccount(client);
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
  const argumentIndex = at === undefined ? null : Object.values(descriptor.profiles)[0]!.launch.args.length + at;
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push(...args);
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  const { rejected } = await client.call('providers.reload', {});
  // An accepted profile still lists its models: pi reads those words as the prompt's text.
  if (expected === null) {
    expect(rejected).toEqual([]);
    expect((await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true })).models.length).toBeGreaterThan(0);
  } else {
    const field = argumentIndex === null ? /^profiles\.\w+\.launch\.args\[\d+\]$/ : new RegExp(`^profiles\\.\\w+\\.launch\\.args\\[${argumentIndex}\\]$`);
    expect(rejected).toEqual([expect.objectContaining({ field: expect.stringMatching(field), expected })]);
  }
});

test('a pi profile with --api-key is refused with its field and what to use instead, its key never echoed', async () => {
  const client = await startCore();
  await piAccount(client);
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push('--model', 'fake-a/smart', '--api-key', 'test-key');
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  const { rejected } = await client.call('providers.reload', {});
  expect(rejected).toHaveLength(1);
  expect(rejected[0]).toMatchObject({ field: expect.stringMatching(/^profiles\.\w+\.launch\.args\[\d+\]$/), expected: expect.stringContaining('ANTHROPIC_API_KEY') });
  expect(JSON.stringify(rejected)).not.toContain('test-key');
});

test('Boite\'s own flags replace the profile\'s model flags; a title pins its provider only by the profile\'s own flags', () => {
  const entry = (provider: string, id: string): ModelInfo => ({ id: `${provider}/${id}`, name: `${provider.slice(0, 1).toUpperCase()}${provider.slice(1)} / ${id}` } as ModelInfo);
  const catalog = [entry('openai', 'chat'), entry('openai', 'quick'), entry('anthropic', 'title'), entry('anthropic', 'openai/remote')];
  // Boite's own flags name the model: the profile's go, or pi would read an unlisted model under its provider.
  expect(piProfileArgs(['--provider', 'openai', '--model', 'openai/chat', '--verbose'], 'anthropic/title')).toEqual(['--verbose']);
  // A launch left to pi keeps the profile whole.
  expect(piProfileArgs(['--model', 'chat'], 'default')).toEqual(['--model', 'chat']);
  // A value that spells a model flag is another option's value, as pi reads it: it stays, and so does what follows.
  expect(piProfileArgs(['--append-system-prompt', '--model', '--offline'], 'anthropic/title')).toEqual(['--append-system-prompt', '--model', '--offline']);
  // A title falls back to pi's own model unless the profile's last --provider, or a --model as listed, pins its provider.
  expect(piProfilePins(['--provider', 'anthropic', '--provider', 'openai', '--model', 'chat'], 'openai/quick', catalog)).toBe(true);
  expect(piProfilePins(['--model', 'openai/chat', '--model', 'anthropic/title'], 'openai/quick', catalog)).toBe(false);
  expect(piProfilePins(['--model', 'openai/remote'], 'openai/quick', catalog)).toBe(false);
  expect(piProfilePins([], 'openai/quick', catalog)).toBe(false);
  expect(piProfilePins(['--append-system-prompt', '--provider', 'openai', '--model', 'anthropic/title'], 'openai/quick', catalog)).toBe(false);
});

// The groups pi 1.6.1's own `parseArgs` (cli/args.js) reads for each case: checked against that parser, so the fake,
// which reads its flags through the same walk, cannot agree with the driver on a misreading.
test.each([
  { args: ['--append-system-prompt', '--model', 'fake-b/plain'], groups: [['--append-system-prompt', '--model'], ['fake-b/plain']] },
  { args: ['--mode', '--model', 'm'], groups: [['--mode'], ['--model', 'm']] },
  { args: ['--mode', 'rpc', '--offline', 'x'], groups: [['--mode', 'rpc'], ['--offline'], ['x']] },
  { args: ['--custom', '@file', '--x', 'v'], groups: [['--custom'], ['@file'], ['--x', 'v']] },
  { args: ['--name', 'x', '--', '--model', 'm'], groups: [['--name', 'x'], ['--', '--model', 'm']] },
  { args: ['--append-system-prompt', '--no-session', '--continue'], groups: [['--append-system-prompt', '--no-session'], ['--continue']] },
])('pi reads $args as its parser does', ({ args, groups }) => {
  expect(piArgs(args).map(({ words }) => words)).toEqual(groups.map(group => [...group]));
});

test('pi answers /btw from a disposable session copy and leaves the source intact', async () => {
  const { client, threadId } = await startThread();
  // Tool flags the profile declares are the conversation's, never the side question's.
  const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
  const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
  for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push('--tools', 'bash', '-t', 'edit', '--no-tools', '-nt');
  writeFileSync(descriptorFile, JSON.stringify(descriptor));
  expect((await client.call('providers.reload', {})).rejected).toEqual([]);
  expect((await (await startTurn(client, threadId, 'The release color is amber.')).finished).status).toBe('done');
  expect((await client.call('threads.capabilities', { threadId })).btw).toMatchObject({ available: true });
  const source = piSessionFile(threadId);
  const before = readFileSync(source, 'utf8');
  const answered = client.next('thread.btw', event => event.requestId === 'side_pi_01');
  await client.call('threads.btw', { threadId, question: 'What is the release color?', requestId: 'side_pi_01' });
  expect(await answered).toMatchObject({ answer: expect.stringContaining('The release color is amber.'), error: null });
  const invocation = fakeLog().split('\n').find(line => line.startsWith('one-shot [') && line.includes('"--session"'))!;
  const args = JSON.parse(invocation.slice('one-shot '.length)) as string[];
  const copy = args[args.indexOf('--session') + 1]!;
  // The copy's tool calls need tools defined on Anthropic: read-only ones, never none or all.
  expect(args).not.toContain('--no-tools');
  expect(args.filter(arg => ['--tools', '-t', '-nt'].includes(arg))).toEqual(['--tools']);
  expect(args[args.indexOf('--tools') + 1]).toBe('read,grep,find,ls');
  expect(copy).not.toBe(source);
  expect(existsSync(copy)).toBe(false);
  expect(readFileSync(source, 'utf8')).toBe(before);
  expect(fakeLog()).toContain('What is the release color?');
});

test('pi forks and rewinds at a finished turn, keeping only its native ancestors', async () => {
  const { client, threadId } = await startThread();
  const first = await (await startTurn(client, threadId, 'Keep the amber release')).finished;
  expect(first.checkpoint).toMatchObject({ sessionId: expect.any(String), entry: expect.any(String) });
  const source = piSessionFile(threadId);
  const firstMessages = await client.call('threads.get', { threadId });
  const reply = firstMessages.messages.at(-1)!;
  const unusedBranch = JSON.stringify({ type: 'message', id: 'unused', parentId: null, message: { role: 'user', content: 'Unrelated branch' } });
  const initial = readFileSync(source, 'utf8');
  const [header, ...entries] = initial.trimEnd().split('\n');
  // A torn line pi skips on resume must not cost the native copy either.
  writeFileSync(source, `${[header, unusedBranch, '{"type":"message","id":"torn', ...entries].join('\n')}\n`);
  expect((await (await startTurn(client, threadId, 'Discard the cyan release')).finished).status).toBe('done');
  const before = readFileSync(source, 'utf8');
  const capability = await client.call('threads.capabilities', { threadId });
  expect(capability.fork.native.available).toBe(true);
  expect(capability.rewind.native.available).toBe(true);

  const fork = await client.call('threads.fork', { threadId, messageId: reply.id });
  expect(fork.sessionId).toMatch(/^[0-9a-f-]{36}$/);
  expect(fork.sessionId).not.toBe(first.checkpoint!.sessionId);
  await client.call('threads.subscribe', { threadId: fork.id });
  expect((await (await startTurn(client, fork.id, '[read-session]')).finished).status).toBe('done');

  const second = (await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user')[1]!;
  const rewind = await client.call('threads.rewind', { threadId, messageId: second.id });
  expect(rewind.session).toBe('native');
  expect(rewind.thread.sessionId).not.toBe(first.checkpoint!.sessionId);
  expect((await (await startTurn(client, threadId, '[read-session]')).finished).status).toBe('done');
  expect(readFileSync(source, 'utf8')).toBe(before);
  for (const id of [fork.id, threadId]) {
    const message = (await client.call('threads.get', { threadId: id })).messages.at(-1)!;
    expect(message.parts).toEqual([{ type: 'text', text: expect.stringContaining('Native context: ') }]);
    const text = JSON.stringify(message.parts);
    expect(text).toContain('Keep the amber release');
    expect(text).not.toContain('Discard the cyan release');
    expect(text).not.toContain('Unrelated branch');
  }
});

test('an edit with images is refused before the cut when the session it leaves runs a text-only model', async () => {
  const { client, threadId } = await startThread();
  expect((await (await startTurn(client, threadId, 'Keep the amber release')).finished).status).toBe('done');
  const { cwd, accountId } = harness!.core.threads.require(threadId);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  // The folder now starts a new session on a text-only model; the current one resumes on the model it ran.
  const agentDir = join(harness!.dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(join(cwd, '.pi'), { recursive: true });
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(join(cwd, '..'))]: true }));
  writeFileSync(join(cwd, '.pi', 'settings.json'), JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' }));
  expect((await (await startTurn(client, threadId, 'Discard the cyan release')).finished).status).toBe('done');
  expect((await client.call('threads.capabilities', { threadId })).images.supported).toBe(true);
  const [first, second] = (await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user');
  // Editing the first prompt leaves no session: the new one starts on the folder's model, so nothing is cut.
  expect((await rejection(client.call('threads.rewind', { threadId, messageId: first!.id, images: true }))).reason)
    .toMatchObject({ rpc: { message: 'Fake-b / Fake Plain takes no images: send the prompt without them' } });
  expect((await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user').map(message => message.id)).toEqual([first!.id, second!.id]);
  // Editing the second keeps the native session at the cut, on the model it ran.
  expect((await client.call('threads.rewind', { threadId, messageId: second!.id, images: true })).session).toBe('native');
});

test('an edit with images reads the folder settings its cut would restore, under another name of the folder, and a refusal writes no file', async () => {
  const client = await startCore();
  const { dataDir, accountId } = await piAccount(client);
  // A folder beside the core's data, which file checkpoints can snapshot, opened by another name: the checkpoints
  // hold it under its real path, the thread under this one.
  mkdirSync(join(dataDir, 'workspace'));
  const cwd = join(dataDir, 'workspace-link');
  symlinkSync(join(dataDir, 'workspace'), cwd, process.platform === 'win32' ? 'junction' : 'dir');
  const project = await client.call('projects.add', { path: cwd, name: 'workspace' });
  const threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'pi-fake', accountId })).id;
  await client.call('threads.subscribe', { threadId });
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  const agentDir = join(harness!.dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(join(cwd, '.pi'), { recursive: true });
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(join(cwd, '..'))]: true }));
  const settings = join(cwd, '.pi', 'settings.json');
  writeFileSync(settings, JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' }));
  mkdirSync(join(cwd, 'notes'));
  writeFileSync(join(cwd, 'notes', 'draft.md'), 'draft');
  // The turns move the folder to a model that reads images, leave `notes` empty and add an extension; editing the
  // first restores the text-only model and the draft, and removes the extension.
  const reads = JSON.stringify({ defaultProvider: 'fake-a', defaultModel: 'smart' });
  expect((await (await startTurn(client, threadId, `[write .pi/settings.json] ${reads}`)).finished).status).toBe('done');
  expect((await (await startTurn(client, threadId, '[remove notes/draft.md]')).finished).status).toBe('done');
  // A folder extension leaves the model to pi on the disk now; the restore would remove it with its folder.
  expect((await (await startTurn(client, threadId, '[write .pi/extensions/tool.ts] export default () => {};')).finished).status).toBe('done');
  expect(readFileSync(settings, 'utf8')).toBe(reads);
  expect(readdirSync(join(cwd, 'notes'))).toEqual([]);
  // A second name for the settings: a restore that wrote them, then put them back, would leave two files.
  linkSync(settings, join(cwd, 'settings-link.json'));
  const inode = statSync(settings).ino;
  const [first] = (await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user');
  expect((await rejection(client.call('threads.rewind', { threadId, messageId: first!.id, images: true }))).reason)
    .toMatchObject({ rpc: { message: 'Fake-b / Fake Plain takes no images: send the prompt without them' } });
  expect(readFileSync(settings, 'utf8')).toBe(reads);
  expect(statSync(settings).ino).toBe(inode);
  expect(statSync(join(cwd, 'settings-link.json')).ino).toBe(inode);
  expect(readdirSync(join(cwd, 'notes'))).toEqual([]);
  expect((await client.call('threads.get', { threadId })).messages.some(message => message.id === first!.id)).toBe(true);
  // Without images, the same edit restores both.
  await client.call('threads.rewind', { threadId, messageId: first!.id });
  expect(JSON.parse(readFileSync(settings, 'utf8'))).toEqual({ defaultProvider: 'fake-b', defaultModel: 'plain' });
  expect(readFileSync(join(cwd, 'notes', 'draft.md'), 'utf8')).toBe('draft');
  expect(existsSync(join(cwd, '.pi', 'extensions'))).toBe(false);
});

test('an edit that restores the models.json of a configuration folder inside the project leaves the images to pi', async () => {
  const client = await startCore();
  const { dataDir, accountId } = await piAccount(client);
  // A folder beside the core's data, which file checkpoints can snapshot.
  const cwd = join(dataDir, 'workspace');
  mkdirSync(cwd);
  const project = await client.call('projects.add', { path: cwd, name: 'workspace' });
  const threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'pi-fake', accountId, model: 'fake-b/plain' })).id;
  await client.call('threads.subscribe', { threadId });
  const agentDir = join(cwd, '.pi-home');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(agentDir, 'models.json'), '{"vision":true}');
  expect((await (await startTurn(client, threadId, '[write .pi-home/models.json] {}')).finished).status).toBe('done');
  await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
  const [first] = (await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user');
  await client.call('threads.rewind', { threadId, messageId: first!.id, images: true });
  expect(readFileSync(join(agentDir, 'models.json'), 'utf8')).toBe('{"vision":true}');
});

test('a pi folder reached through a link leaves the model to pi, at a send and at an edit alike, and pi refuses the image', async () => {
  const { client, threadId } = await startThread();
  const { cwd, accountId } = harness!.core.threads.require(threadId);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  const agentDir = join(harness!.dataDir, 'pi-agent');
  process.env['PI_CODING_AGENT_DIR'] = agentDir;
  mkdirSync(join(cwd, '.pi'), { recursive: true });
  mkdirSync(agentDir, { recursive: true });
  writeFileSync(join(agentDir, 'trust.json'), JSON.stringify({ [realpathSync(join(cwd, '..'))]: true }));
  const plain = JSON.stringify({ defaultProvider: 'fake-b', defaultModel: 'plain' });
  // Written in place, the text-only model is Boite's to name before the first turn.
  writeFileSync(join(cwd, '.pi', 'settings.json'), plain);
  expect((await client.call('threads.capabilities', { threadId })).images.supported).toBe(false);
  // Through a link, the same settings are pi's to read: the view Boite predicts an edit with follows no link. A
  // directory link, which Windows makes as a junction without privileges.
  rmSync(join(cwd, '.pi'), { recursive: true });
  mkdirSync(join(cwd, 'config'));
  writeFileSync(join(cwd, 'config', 'settings.json'), plain);
  symlinkSync(join(cwd, 'config'), join(cwd, '.pi'), process.platform === 'win32' ? 'junction' : 'dir');
  expect((await client.call('threads.capabilities', { threadId })).images.supported).toBe(true);
  expect((await (await startTurn(client, threadId, 'Keep the amber release')).finished).status).toBe('done');
  const [first] = (await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user');
  await client.call('threads.rewind', { threadId, messageId: first!.id, images: true });
  expect((await client.call('threads.get', { threadId })).messages.some(message => message.id === first!.id)).toBe(false);
  // pi starts on the text-only model and the driver fails the turn before the prompt with admission's sentence; the
  // edited prompt stays in the conversation, to send again without its image.
  process.env['PI_FAKE_CURRENT'] = 'plain';
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
  const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
  await client.call('turns.start', { threadId, prompt: 'Read this instead', attachments: [image] });
  expect((await finished).error).toContain('Fake Plain takes no images: send the prompt without them');
  expect(fakeLog()).not.toContain('image image/png');
  const prompts = (await client.call('threads.get', { threadId })).messages.filter(message => message.role === 'user');
  expect(JSON.stringify(prompts.map(message => message.parts))).toContain('Read this instead');
  expect((await (await startTurn(client, threadId, 'Read this instead')).finished).status).toBe('done');
});

test('pi takes a thinking level while its turn runs', async () => {
  const client = await startCore({ warmProcessMinutes: 5 });
  const { projectId, accountId } = await piAccount(client);
  await client.call('providers.probe', { providerId: 'pi-fake', accountId });
  const created = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'live level', model: 'fake-a/smart', effort: 'low' });
  const threadId = created.id;
  await client.call('threads.subscribe', { threadId });
  const turn = await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
  await waitFor(() => fakeLog().includes('waiting for abort'));
  await client.call('threads.update', { threadId, effort: 'high' });
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === 'high');
  expect(fakeLog().split('\n').filter(line => line === 'level high')).toHaveLength(1);
  expect(harness!.core.journal.getTurn(turn.id)?.status).toBe('running');
  await client.call('turns.stop', { threadId });
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
});

test('manual compaction uses the compact RPC response without sending a prompt', async () => {
  const { client, threadId } = await startThread();
  let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
  await client.call('turns.start', { threadId, prompt: 'remember this' });
  await finished;
  finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
  await client.call('threads.compact', { threadId });
  expect((await finished).status).toBe('done');
  const thread = await client.call('threads.get', { threadId });
  expect(thread.messages.flatMap((m) => m.parts).some((p) => p.type === 'compaction' && p.preTokens === 150000)).toBe(true);
  expect(countLines('prompt')).toBe(1);
  expect(countLines('compact')).toBe(1);
  client.close();
});

test('a Compact with nothing to summarize ends as a quiet notice, not a failed turn', async () => {
  const { client, threadId } = await startThread();
  let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
  await client.call('turns.start', { threadId, prompt: '[small] hi' });
  await finished;
  finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
  await client.call('threads.compact', { threadId });
  expect((await finished).status).toBe('done');
  const parts = (await client.call('threads.get', { threadId })).messages.flatMap((m) => m.parts);
  expect(parts.find((p) => p.type === 'notice')).toMatchObject({ notice: { kind: 'nothing_to_compact' } });
  expect(parts.some((p) => p.type === 'error' || p.type === 'compaction')).toBe(false);
  client.close();
});

test('a second Compact right after one is a quiet notice too', async () => {
  const { client, threadId } = await startThread();
  let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
  await client.call('turns.start', { threadId, prompt: 'hi' });
  await finished;
  for (const expected of ['compaction', 'notice'] as const) {
    finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await finished).status).toBe('done');
    const last = (await client.call('threads.get', { threadId })).messages.at(-1)!;
    expect(last.parts.map((p) => p.type)).toContain(expected);
  }
  const parts = (await client.call('threads.get', { threadId })).messages.flatMap((m) => m.parts);
  expect(parts.find((p) => p.type === 'notice')).toMatchObject({ notice: { kind: 'nothing_to_compact' }, detail: 'Already compacted' });
  client.close();
});
