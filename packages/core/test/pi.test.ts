import { existsSync, linkSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, symlinkSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import { TOOL_FREE_CONTEXT } from '@boite/contracts';
import type { ContextPreset, ContextRequest, FileAttachment, ImageAttachment, MessagePart, ModelInfo, RpcEvents, RpcParams, Settings } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import type { SharedAccess } from '../src/contacts/access-policy.ts';
import { forgetProbes, getDriver, holdModels, probedModelsOf } from '../src/drivers/index.ts';
import { unavailable } from '../src/errors.ts';
import { removeDir } from '../src/fs-retry.ts';
import { linuxStartKey } from '../src/platform/linux-load.ts';
import { setPiReadDeadlineForTests, setPiStopDeadlineForTests } from '../src/drivers/pi/session.ts';
import { piArgs } from '../src/drivers/pi/args.ts';
import { piPathFollowsCwd } from '../src/drivers/pi/mapping.ts';
import { piProfileArgs, piProfilePins } from '../src/drivers/pi/models.ts';
import { folderExtends, folderStartModel, piLaunchChoices } from '../src/drivers/pi/start-model.ts';
import { LIVE_SETTINGS_TIMEOUT_MS } from '../src/drivers/types.ts';
import { diskView } from '../src/threads/checkpoint-files.ts';
import { forgetSavedCatalog, readSavedCatalog } from '../src/providers/saved-catalogs.ts';
import { BACKGROUND_COMPACT } from '../src/threads/background-compact.ts';
import * as selection from '../src/threads/selection.ts';
import { USER_ORIGIN } from '../src/threads/turn-origin.ts';
import { startTestCore, startTurn, waitFor, recordReadings } from './harness.ts';
import type { TestCore } from './harness.ts';
import { rejection, thrown } from './settle.ts';
import { countLogLines, countProcesses, expectBackgroundRecovery, expectLossAfterFinalResult, expectLossInNextPrompt, readScriptedLog, writeScriptedProvider } from './scripted-provider.ts';

/** The fake pi in RPC mode: a real JSON-lines process over stdio, run by bun. */
const FAKE_AGENT = fileURLToPath(new URL('./fixtures/pi-agent.ts', import.meta.url));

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

let harness: TestCore | null = null;
let logFile = '';

afterEach(async () => {
  const open = harness;
  harness = null;
  delete process.env['PI_FAKE_LOG'];
  delete process.env['PI_FAKE_CURRENT'];
  delete process.env['PI_FAKE_STATE_REMOVES'];
  delete process.env['PI_FAKE_GONE'];
  delete process.env['PI_FAKE_GONE_AS'];
  delete process.env['PI_CODING_AGENT_DIR'];
  delete process.env['PI_FAKE_VIRTUAL'];
  delete process.env['PI_FAKE_LITERAL'];
  delete process.env['PI_FAKE_PARTIAL_SUFFIX'];
  delete process.env['PI_FAKE_SHADOW'];
  delete process.env['PI_FAKE_NO_TEAM'];
  delete process.env['PI_FAKE_PLAIN_IMAGES'];
  delete process.env['PI_FAKE_SLOW_EXIT'];
  delete process.env['PI_FAKE_SLOW_STATE'];
  delete process.env['PI_FAKE_SLOW_EFFORT'];
  delete process.env['PI_FAKE_EFFORT_ACK_ORDER'];
  delete process.env['PI_FAKE_TEXT_ONLY_SMART'];
  delete process.env['PI_FAKE_LATE_MODEL_REPORT'];
  delete process.env['PI_FAKE_EFFORT_DEFAULTS'];
  delete process.env['PI_FAKE_AFTER_MODEL_EFFORT'];
  delete process.env['PI_FAKE_STARTUP_EFFORT'];
  delete process.env['PI_FAKE_STARTUP_EFFORT_FROM'];
  delete process.env['PI_FAKE_DURING_MODEL_STATE_EFFORT'];
  delete process.env['PI_FAKE_MODEL_STATE_ORDER'];
  delete process.env['PI_FAKE_PERSIST_EFFORT'];
  delete process.env['PI_FAKE_REFUSE_EFFORT'];
  delete process.env['PI_FAKE_REFUSE_STATE'];
  delete process.env['PI_FAKE_INHERIT_EFFORT'];
  delete process.env['PI_FAKE_SILENT'];
  delete process.env['PI_FAKE_END_ON_STATE'];
  if (open !== null) await open.stop();
});

async function startCore(settings?: Partial<Settings>, dataDir?: string): Promise<CoreClient> {
  const started = await startTestCore({ settings, dataDir });
  harness = started;
  logFile = join(started.dataDir, 'pi-fake.log');
  // `spawnChild` gets `process.env` plus the account environment, so this is
  // what reaches the fake agent.
  process.env['PI_FAKE_LOG'] = logFile;
  // pi's settings live in its agent folder: one of this core's own, never the machine's `~/.pi/agent`.
  process.env['PI_CODING_AGENT_DIR'] ??= join(started.dataDir, 'pi-agent');
  return started.connect();
}

/** Ends the running core so the next `startCore` gets a fresh data directory and log. */
async function stopCore(): Promise<void> {
  const open = harness;
  harness = null;
  if (open !== null) await open.stop();
}

function fakeLog(): string {
  return readScriptedLog(logFile);
}

/** Every `argv ...` line the fake wrote, one per agent process it started. */
function argvLines(): string[] {
  return fakeLog()
    .split('\n')
    .filter((line) => line.startsWith('argv '));
}

/** The `BOITE_COMPACTION` each agent process the fake started was given, in launch order. */
function compactionLines(): { tokens: number; background: boolean; ratios: Record<string, number> }[] {
  return fakeLog().split('\n').filter((line) => line.startsWith('compaction ')).map((line) => JSON.parse(line.slice('compaction '.length)));
}

/** How many times the fake was sent one command, so a cached probe is provable. */
function countLines(line: string): number {
  return countLogLines(fakeLog(), line);
}

/**
 * Waits for something without failing on the wait, so the assertion that
 * follows is what names whatever did not happen.
 */
async function settle(predicate: () => boolean): Promise<void> {
  try {
    await waitFor(predicate);
  } catch {
    // the expectation after this call reports what is missing
  }
}

/**
 * A second fake pi, as small as the one thing it proves: it raises an extension
 * dialog once the run has settled, which is a dialog reaching the client with
 * no prompt in flight. The shared fixture only ever asks inside a run.
 */
function writeLateDialogAgent(dataDir: string): string {
  const path = join(dataDir, 'pi-late-dialog.mjs');
  writeFileSync(
    path,
    [
      "import { appendFileSync, existsSync } from 'node:fs';",
      "const LOG = process.env.PI_FAKE_LOG ?? '';",
      `const READY = ${JSON.stringify(join(dataDir, 'pi-late-dialog-ready'))};`,
      "function log(line) { if (LOG.length > 0) appendFileSync(LOG, line + '\\n', 'utf8'); }",
      "function send(payload) { process.stdout.write(JSON.stringify(payload) + '\\n'); }",
      'const ZERO = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens: 0,',
      '  cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 } };',
      'function run() {',
      "  send({ type: 'message_update', usage: ZERO,",
      "    assistantMessageEvent: { type: 'text_delta', contentIndex: 0, delta: 'done' } });",
      "  send({ type: 'agent_settled' });",
      '  // The test releases this dialog after turn.finished, so context reads',
      '  // cannot leave a closing turn attached when the request arrives.',
      '  const ready = setInterval(() => {',
      '    if (!existsSync(READY)) return;',
      '    clearInterval(ready);',
      "    send({ type: 'extension_ui_request', id: 'late-1', method: 'confirm',",
      "      title: 'Late', message: 'after the run' });",
      '  }, 10);',
      '}',
      'function handle(message) {',
      "  if (message.type === 'extension_ui_response') {",
      "    log('late-answer ' + message.id + ' cancelled=' + (message.cancelled === true));",
      '    return;',
      '  }',
      "  if (message.type === 'prompt') {",
      "    send({ id: message.id, type: 'response', command: 'prompt', success: true });",
      '    setTimeout(run, 0);',
      '    return;',
      '  }',
      "  if (message.type === 'get_state') {",
      "    send({ id: message.id, type: 'response', command: 'get_state', success: true, data: { isStreaming: false } });",
      '    return;',
      '  }',
      "  if (message.type === 'get_commands') {",
      "    send({ id: message.id, type: 'response', command: 'get_commands', success: true, data: { commands: [] } });",
      '    return;',
      '  }',
      "  send({ id: message.id, type: 'response', command: message.type, success: false, error: 'not implemented' });",
      '}',
      "let buffer = '';",
      "process.stdin.setEncoding('utf8');",
      "process.stdin.on('data', (chunk) => {",
      '  buffer += chunk;',
      '  for (;;) {',
      "    const at = buffer.indexOf('\\n');",
      '    if (at < 0) break;',
      '    const line = buffer.slice(0, at).trim();',
      '    buffer = buffer.slice(at + 1);',
      '    if (line.length === 0) continue;',
      '    handle(JSON.parse(line));',
      '  }',
      '});',
      '',
    ].join('\n'),
    'utf8',
  );
  return path;
}

/** A user descriptor for the fake agent: `protocol: "pi"`, launched as `bun <fixture>`. */
function writeDescriptor(dataDir: string, agent: string = FAKE_AGENT): void {
  writeScriptedProvider(dataDir, agent, {
    id: 'pi-fake',
    schemaVersion: 1,
    name: 'Fake pi',
    shortName: 'PiFake',
    protocol: 'pi',
    roots: ['{isolationDir}'],
    auth: { kind: 'none' },
    models: [
      // Like the shipped descriptor: "the agent keeps its own", plus one entry
      // written down, so a thread can pick a model before anything is probed.
      { id: 'default', name: 'pi default', default: true },
      {
        id: 'anthropic/claude-sonnet-5',
        name: 'Fake pi model',
        effort: {
          levels: [
            { id: 'low', label: 'Low' },
            { id: 'high', label: 'High' },
          ],
          default: 'low',
        },
      },
    ],
    capabilities: {
      approvals: false,
      hooks: false,
      checkpoint: true,
      images: true,
      planMode: false,
      resume: true,
    },
  });
}

async function piAccount(
  client: CoreClient,
  agent: string = FAKE_AGENT,
): Promise<{ dataDir: string; projectId: string; accountId: string }> {
  const dataDir = harness?.dataDir ?? '';
  writeDescriptor(dataDir, agent);
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.some((provider) => provider.id === 'pi-fake' && provider.available)).toBe(true);

  const project = await client.call('projects.add', { path: dataDir, name: 'pi' });
  const account = await client.call('accounts.add', {
    providerId: 'pi-fake',
    label: 'Fake',
    useDefaultLocation: true,
  });
  return { dataDir, projectId: project.id, accountId: account.id };
}

async function piThread(client: CoreClient, model?: string, effort?: string): Promise<string> {
  const { projectId, accountId } = await piAccount(client);
  const thread = await client.call('threads.create', {
    projectId,
    providerId: 'pi-fake',
    accountId,
    ...(model === undefined ? {} : { model }),
    ...(effort === undefined ? {} : { effort }),
  });
  // Pin the title for tests that measure the lifetime of the conversation process.
  await client.call('threads.update', { threadId: thread.id, title: 'pi thread' });
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

/** A fresh core with one Pi thread on it, the opening of most tests here. */
async function startThread(
  settings?: Partial<Settings>,
  ...thread: [model?: string, effort?: string]
): Promise<{ client: CoreClient; threadId: string }> {
  const client = await startCore(settings);
  return { client, threadId: await piThread(client, ...thread) };
}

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

function piSessionFile(threadId: string): string {
  const sessionId = harness!.core.threads.require(threadId).sessionId;
  const dir = join(harness!.dataDir, 'pi-sessions', threadId);
  return join(dir, readdirSync(dir).find(name => name.endsWith(`_${sessionId}.jsonl`))!);
}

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

/** The same thread, on a fake pi the test wrote rather than the shared fixture. */
async function threadOnAgent(client: CoreClient, agent: string): Promise<string> {
  const { projectId, accountId } = await piAccount(client, agent);
  const thread = await client.call('threads.create', {
    projectId,
    providerId: 'pi-fake',
    accountId,
  });
  await client.call('threads.update', { threadId: thread.id, title: 'pi thread' });
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

/** Everything the core logged on this connection, as `<level> <message>` lines. */
function collectLogs(client: CoreClient): string[] {
  const lines: string[] = [];
  client.on('core.log', (entry) => {
    lines.push(`${entry.level} ${entry.message}`);
  });
  return lines;
}

describe('pi driver', () => {
  test('getDriver returns the pi driver', () => {
    expect(getDriver('pi').protocol).toBe('pi');
  });

  test('a plain prompt streams back as one text part, and the session id is kept', async () => {
    const { client, threadId } = await startThread();

    const deltas: string[] = [];
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push(event.text);
    });

    const prompt = 'the fake pi agent echoes this back';
    const { finished } = await startTurn(client, threadId, prompt, 20000);

    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
    expect(deltas.length).toBeGreaterThan(0);
    expect(deltas.join('')).toBe(prompt);

    const thread = await client.call('threads.get', { threadId });
    // The driver minted a uuid and launched pi on it; it is the thread's session.
    expect(thread.sessionId).toMatch(/^[0-9a-f-]{36}$/);
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: prompt }]);
    expect(fakeLog()).toContain('prompt\n');
    expect(argvLines()).toHaveLength(1);
    expect(argvLines()[0]).toContain(`sessionId=${thread.sessionId ?? ''}`);
  });

  test('get_commands lists the agent commands once the process is up', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, 'hello', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.commands).toEqual([
      { name: 'fake-report', description: 'Write a status report', hint: null },
      { name: 'skill:fake-search', description: 'Search fake docs', hint: null },
    ]);
    expect(fakeLog()).toContain('get_commands\n');
  });

  test('an image attachment rides the prompt command as an images entry', async () => {
    const { client, threadId } = await startThread();

    const PNG =
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('turns.start', {
      threadId,
      prompt: 'what is this',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: PNG, name: 'pixel.png' }],
    });
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');

    // The fake logs the mimeType and the length of the string it got, which
    // proves pi received the base64 data itself, not a reference to it.
    expect(fakeLog()).toContain(`image image/png ${PNG.length}`);
  });

  test('the session directory is the thread s own, under the account s location', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, 'first');

    // The account is on the provider's own location, so the transcript lives
    // under the core's data directory and never in the user's real `~/.pi`.
    const expected = join(harness?.dataDir ?? '', 'pi-sessions', threadId);
    expect(argvLines()[0]).toContain(`sessionDir=${expected}`);
    expect(existsSync(expected)).toBe(true);
  });

  test('the model goes on the command line and the explicit effort reaches the first prompt', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"low"}';
    const { client, threadId } = await startThread(undefined, 'anthropic/claude-sonnet-5', 'high');
    await runTurn(client, threadId, '[read-effort]');
    // A model no probe listed goes as its text, without a `:high` tail pi may read as an id.
    expect(argvLines()[0]).toContain('model=anthropic/claude-sonnet-5 provider= thinking=');
    // A listed model goes as its exact pair: `fake-a/smart` with `high` is not the text-only `fake-a` + `smart:high`,
    // and `fake-a/team/base` is `base` on `fake-a/team`, the pair the catalog keeps.
    const { accountId } = harness!.core.threads.require(threadId);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    for (const [model, line] of [['fake-a/smart', 'model=fake-a/smart provider=fake-a thinking='], ['fake-a/team/base', 'model=fake-a/team/base provider=fake-a/team thinking=']] as const) {
      const id = await piThread(client, model, 'high');
      await runTurn(client, id, '[read-effort]');
      expect(argvLines().find(entry => entry.startsWith(`argv sessionId=${harness!.core.threads.require(id).sessionId} `))).toContain(line);
    }
    // A thread made before a restart runs before the next probe on the list saved before, as image admission does.
    const { projectId } = harness!.core.threads.require(threadId);
    const onAccount = async (model: string, restart = false): Promise<string> => {
      const { id } = await client.call('threads.create', { projectId: projectId!, providerId: 'pi-fake', accountId, model, effort: 'high' });
      await client.call('threads.update', { threadId: id, title: 'pi thread' });
      await client.call('threads.subscribe', { threadId: id });
      if (restart) forgetProbes({ providerId: 'pi-fake', accountId });
      if (restart) expect(probedModelsOf('pi', 'pi-fake', accountId)).toBeNull();
      await runTurn(client, id, '[read-effort]');
      return argvLines().find(entry => entry.startsWith(`argv sessionId=${harness!.core.threads.require(id).sessionId} `)) ?? '';
    };
    expect(await onAccount('fake-a/team/base', true)).toContain('model=fake-a/team/base provider=fake-a/team thinking=');
    // That list holds for the configuration folder pi read it in: another one, which the core's own environment may
    // name after a restart, sets it aside until a probe reads that folder.
    expect(readSavedCatalog(harness!.core, 'pi-fake', accountId)).not.toBeNull();
    process.env['PI_CODING_AGENT_DIR'] = join(harness!.dataDir, 'another-pi');
    expect(readSavedCatalog(harness!.core, 'pi-fake', accountId)).toBeNull();
    delete process.env['PI_CODING_AGENT_DIR'];
    // A relative configuration folder: the probe read another folder's providers, so the model goes as its text.
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { env?: Record<string, string> }> };
    for (const profile of Object.values(descriptor.profiles)) profile.env = { ...profile.env, PI_CODING_AGENT_DIR: 'relative-pi' };
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    // On the probed account itself: `piThread` would rewrite the descriptor and add an unprobed account.
    expect(await onAccount('fake-a/smart')).toContain('model=fake-a/smart provider= thinking=');
    expect(fakeLog().split('\n').filter(line => line.startsWith('prompt effort '))).toEqual(Array<string>(5).fill('prompt effort high'));
  });

  test('a conversation that must run no tool starts pi with none, and no extension, context file, skill or template', async () => {
    const client = await startCore();
    const parent = harness!.core.threads.require(await piThread(client));
    // An ordinary thread keeps them.
    await runTurn(client, parent.id, 'first');
    const plain = (await client.call('trace.get', { threadId: parent.id })).find(process => process.commandLine?.includes('--session-id'));
    expect(plain?.commandLine).not.toContain('--no-tools');
    const child = harness!.core.delegation.createChild(parent, { id: 'memory', name: 'Memory', providerId: 'pi-fake', accountId: parent.accountId, model: parent.model, effort: null },
      'Memory', () => {}, undefined, false, { contextMode: TOOL_FREE_CONTEXT, permissionMode: 'plan' });
    await client.call('threads.subscribe', { threadId: child });
    await runTurn(client, child, 'Rewrite the memory');
    const launched = (await client.call('trace.get', { threadId: child })).find(process => process.commandLine?.includes('--session-id'));
    for (const flag of ['--no-tools', '--no-extensions', '--no-context-files', '--no-skills', '--no-prompt-templates']) expect(launched?.commandLine).toContain(flag);
  });

  test('a mochi starts pi without the user\'s context files, skills or templates and keeps its tools and extensions; a thread keeps them all', async () => {
    const client = await startCore();
    const plain = await piThread(client);
    await runTurn(client, plain, 'first');
    const launch = async (threadId: string) => (await client.call('trace.get', { threadId })).find(process => process.commandLine?.includes('--session-id'));
    const ordinary = await launch(plain);
    expect(ordinary?.commandLine).toBeDefined();
    for (const flag of ['--no-context-files', '--no-skills', '--no-prompt-templates']) expect(ordinary?.commandLine).not.toContain(flag);
    const { accountId } = harness!.core.threads.require(plain);
    const agent = await client.call('agents.profile.save', { value: {
      name: 'Ada', domain: '', instructions: 'Keep notes.', avatar: '', status: 'active', projectIds: [],
      selection: { providerId: 'pi-fake', accountId, model: null, effort: null, permissionMode: 'default' },
    } });
    const self = harness!.core.workforce.sessionOf(agent.id)!.threadId;
    await waitFor(() => harness!.core.journal.listTurns(self).some(turn => turn.status !== 'queued' && turn.status !== 'running'), 20000);
    const own = await launch(self);
    for (const flag of ['--no-context-files', '--no-skills', '--no-prompt-templates']) expect(own?.commandLine).toContain(flag);
    // Its extensions carry its MCP servers and the guards with the hooks: they stay.
    for (const flag of ['--no-tools', '--no-extensions']) expect(own?.commandLine).not.toContain(flag);
  });

  test('a thinking delta becomes a thinking part ahead of the answer', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[thought]the answer', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test('a tool execution arrives running, then done with its output', async () => {
    const { client, threadId } = await startThread();

    const parts: MessagePart[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push(event.part);
    });

    const { finished } = await startTurn(client, threadId, '[tool]', 20000);
    expect((await finished).status).toBe('done');

    const tools = parts.filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);
    expect(tools[0]).toMatchObject({ name: 'bash', status: 'running', output: null });
    expect(tools[0]).toMatchObject({ input: { command: 'echo hello' } });
    expect(tools[1]).toMatchObject({ name: 'bash', status: 'done', output: 'ok' });
  });

  test('the turn usage carries the tokens and the price the agent reported', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[usage]', 20000);

    const done = await finished;
    expect(done.status).toBe('done');
    expect(done.usage).toEqual({
      inputTokens: 8,
      outputTokens: 4,
      cacheReadTokens: 2,
      cacheWriteTokens: 1,
      buckets: 1,
      costUsdEquivalent: 0.03,
    });
  });

  test('stopping a turn aborts it and the agent process is gone', async () => {
    const { client, threadId } = await startThread();

    const started = client.next('process.started', (record) => record.threadId === threadId, 20000);
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    await started;
    await waitFor(() => fakeLog().includes('waiting for abort'));

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    await exited;

    expect(fakeLog()).toContain('abort\n');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    const trace = await client.call('trace.get', { threadId });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitedAt).not.toBeNull();
  });

  test('an agent that dies fails the turn with its exit code and stderr, and the next turn works', async () => {
    const { client, threadId } = await startThread();

    const { finished: crashed } = await startTurn(client, threadId, '[crash]', 20000);

    const failure = await crashed;
    expect(failure.status).toBe('error');
    expect(failure.error).toContain('exited with code 3');
    expect(failure.error).toContain('boom');

    const { finished: again } = await startTurn(client, threadId, 'still here', 20000);
    const done = await again;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
  });

  test('a stderr line that comes in two chunks is quoted whole when the agent dies', async () => {
    const { client, threadId } = await startThread();
    const { finished: crashed } = await startTurn(client, threadId, '[splitcrash]', 20000);
    const failure = await crashed;
    expect(failure.status).toBe('error');
    expect(failure.error).toContain('half of a line');
  });

  test('an extension dialog draws a question and returns the answer', async () => {
    const { client, threadId } = await startThread();
    const requested = client.next('question.asked', (request) => request.threadId === threadId);

    const { finished } = await startTurn(client, threadId, '[ask]', 20000);
    const request = await requested;
    await client.call('questions.answer', { threadId, questionId: request.id, optionIds: ['yes'] });
    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages[thread.messages.length - 1]?.parts ?? [];
    const text = parts.find((part) => part.type === 'text');
    expect(text?.type === 'text' ? text.text : '').toBe('dialog answered');
  });

  for (const method of ['select', 'input', 'editor']) {
    test(`the ${method} dialog returns the value pi expects`, async () => {
      const { client, threadId } = await startThread();
      const asked = client.next('question.asked', (request) => request.threadId === threadId);
      const { finished } = await startTurn(client, threadId, `[${method}]`);
      const request = await asked;
      const value = method === 'select' ? 'Second choice' : 'replacement text';
      await client.call('questions.answer', { threadId, questionId: request.id,
        optionIds: method === 'select' ? ['1'] : [], ...(method === 'select' ? {} : { text: value }) });
      expect((await finished).status).toBe('done');
      const thread = await client.call('threads.get', { threadId });
      expect(thread.messages.at(-1)?.parts.some((part) => part.type === 'text' && part.text === value)).toBe(true);
    });
  }

  test('a question on a warm session is filed under the turn that asked it', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });

    const turnIds: string[] = [];
    client.on('turn.started', (turn) => {
      if (turn.threadId === threadId) turnIds.push(turn.id);
    });

    await runTurn(client, threadId, 'first');

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[ask]', 20000);
    const request = await asked;
    await client.call('questions.answer', { threadId, questionId: request.id, optionIds: ['yes'] });
    expect((await finished).status).toBe('done');

    // One process for the two turns, so the event handler still carries the
    // first turn's context: the question belongs to the second one all the same.
    expect(argvLines()).toHaveLength(1);
    expect(turnIds).toHaveLength(2);
    expect(request.turnId).toBe(turnIds[1] ?? '');
  });

  test('a dialog raised outside a turn is refused on its id, not dropped', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const threadId = await threadOnAgent(client, writeLateDialogAgent(harness?.dataDir ?? ''));
    const logs = collectLogs(client);
    const refusal = client.next('core.log', (entry) => entry.message.includes('confirm dialog late-1 is refused'));

    await runTurn(client, threadId, 'first');
    // Raise the late dialog after final stats and turn cleanup have finished.
    writeFileSync(join(harness!.dataDir, 'pi-late-dialog-ready'), 'ready');

    // The process stays warm, so the extension's dialog lands with no turn to
    // draw a card on. Unanswered, it blocks that extension for the life of the
    // process and the agent waits on an id nobody holds.
    await settle(() => fakeLog().includes('late-answer'));
    // The child can write its answer before the socket delivers the warning.
    await refusal;
    expect(fakeLog()).toContain('late-answer late-1 cancelled=true');
    expect(logs.some((line) => line.includes('confirm') && line.includes('late-1'))).toBe(true);
  }, 20_000);

  test('stopping while a dialog waits cancels it and clears the question', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (request) => request.threadId === threadId);
    const { finished } = await startTurn(client, threadId, '[ask]');
    await asked;
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('a warm thread keeps one agent process for two turns, a cold one starts a second', async () => {
    const warmClient = await startCore({ warmProcessMinutes: 5 });
    const warmThread = await piThread(warmClient);
    const warm = countProcesses(warmClient, warmThread);
    await runTurn(warmClient, warmThread, 'first');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    await runTurn(warmClient, warmThread, 'second');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    // One process, so one argv line for the two turns.
    expect(argvLines()).toHaveLength(1);
    await stopCore();

    const coldClient = await startCore({ warmProcessMinutes: 0 });
    const coldThread = await piThread(coldClient);
    const cold = countProcesses(coldClient, coldThread);
    await runTurn(coldClient, coldThread, 'first');
    await runTurn(coldClient, coldThread, 'second');
    expect(cold.started).toHaveLength(2);
  });

  test('a dropped session is reopened on the id and the directory the first turn used', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });

    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    // The process went with the turn, so the second one is a new pi launched on
    // the very same id and directory, which is how pi reopens its transcript.
    await runTurn(client, threadId, 'second');
    const lines = argvLines();
    expect(lines).toHaveLength(2);
    expect(lines[1]).toBe(lines[0]);
    expect(lines[0]).toContain(`sessionId=${sessionId}`);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
  });

  test('a probe lists the models pi offers, each with the levels that model supports', async () => {
    const client = await startCore();
    const { accountId } = await piAccount(client);

    const probed = client.next(
      'providers.probed',
      (event) => event.providerId === 'pi-fake' && event.accountId === accountId,
      20000,
    );
    const result = await client.call('providers.probe', { providerId: 'pi-fake', accountId });

    // The id is what `--model` takes, and the name carries the provider.
    expect(result.models.map((model) => model.id)).toEqual([
      'default',
      'fake-a/smart',
      'fake-a/quick',
      'fake-b/plain',
    ]);
    expect(result.models[0]).toEqual({ id: 'default', name: 'pi default', default: false });
    expect(result.models[1]?.name).toBe('Fake-a / Fake Smart');
    expect(result.models.map((model) => model.images)).toEqual([undefined, undefined, undefined, false]);
    // pi reports one model as current; that is the one the picker opens on.
    expect(result.models.find((model) => model.default === true)?.id).toBe('fake-a/smart');

    // The two opt-in levels are there only for the model that maps them, and the
    // session's own level is the default of the model it is on, and of no other.
    expect(result.models[1]?.effort).toEqual({
      levels: [
        { id: 'off', label: 'Off' },
        { id: 'minimal', label: 'Minimal' },
        { id: 'low', label: 'Low' },
        { id: 'medium', label: 'Medium' },
        { id: 'high', label: 'High' },
        { id: 'xhigh', label: 'Extra high' },
        { id: 'max', label: 'Max' },
      ],
      default: 'medium',
    });
    expect(result.models[2]?.effort?.levels.map((level) => level.id)).toEqual([
      'off',
      'minimal',
      'low',
      'medium',
      'high',
    ]);
    // pi keeps its own level for another model, clamped to it: the core has no default to send.
    expect(result.models[2]?.effort?.default).toBeUndefined();
    // A model without reasoning has `off` and nothing else, which is no choice.
    expect(result.models[3]?.effort).toBeUndefined();
    expect(result.probedAt).toBeGreaterThan(0);

    // A second client learns the same list from the event.
    expect((await probed).models.map((model) => model.id)).toEqual([
      'default',
      'fake-a/smart',
      'fake-a/quick',
      'fake-b/plain',
    ]);

    // The answer is cached, and the agent process is gone: a probe leaves nothing.
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    expect(countLines('get_available_models')).toBe(1);
    await waitFor(() => harness?.core.procs.liveCount(`probe:pi-fake:${accountId}`) === 0);
    const trace = await client.call('trace.get', { threadId: `probe:pi-fake:${accountId}` });
    expect(trace.length).toBeGreaterThan(0);
    expect(trace.every((row) => row.exitedAt !== null)).toBe(true);
  });

  test('creating a pi thread discovers its model and launches with its effort', async () => {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);

    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'pi-fake',
      accountId,
      title: 'after the probe',
      model: 'fake-a/quick',
      effort: 'high',
    });
    expect(thread.model).toBe('fake-a/quick');
    expect(thread.effort).toBe('high');

    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, '[read-effort]');
    const turnProcess = argvLines().find(line => line.startsWith(`argv sessionId=${harness!.core.threads.require(thread.id).sessionId} `));
    expect(turnProcess).toContain('model=fake-a/quick provider=fake-a thinking=');
    expect(fakeLog()).toContain('prompt effort high');
  });

  test('a 529 that pi retried by itself ends the turn done, with no error card', async () => {
    const { client, threadId } = await startThread();
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    const progress = client.next('thread.updated', thread => thread.id === threadId && thread.progress?.phase === 'retrying');
    await client.call('turns.start', { threadId, prompt: '[retry]' });
    const done = await finished;
    expect((await progress).progress?.detail).toBe('1/3');
    expect(done.status).toBe('done');
    expect(done.error).toBeNull();
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts.some((part) => part.type === 'error')).toBe(false);
    expect(parts.some((part) => part.type === 'text' && part.text === 'recovered answer')).toBe(true);
    expect(thread.status).toBe('idle');
  });

  test('a 529 pi gave up on after its retries fails the turn with one error card', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[giveup]', 20000);
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('529 overloaded after 3 attempts');
    const thread = await client.call('threads.get', { threadId });
    const errors = thread.messages.flatMap((message) => message.parts).filter((part) => part.type === 'error');
    expect(errors).toEqual([{ type: 'error', message: '529 overloaded after 3 attempts' }]);
  });

  test('an extension command that starts no run ends the turn, takes no steer, and the process stays warm', async () => {
    // Each state answer waits, so a steer can come while Boite reads it.
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const { finished } = await startTurn(client, threadId, '/fake-report', 10000);
    const done = await finished;
    expect(done.status).toBe('done');
    expect(fakeLog()).toContain('extension command handled');
    expect(harness?.core.procs.liveCount(threadId)).toBe(1);
    // pi took that prompt without a run: a steer before Boite reads its state would open one of its own.
    const settled = client.next('turn.finished', ended => ended.threadId === threadId, 10_000);
    const started = await client.call('turns.start', { threadId, prompt: '/fake-report again' });
    await waitFor(() => fakeLog().split('extension command handled').length === 3);
    expect(await client.call('turns.steer', { threadId, turnId: started.id, prompt: 'Also this', clientRequestId: 'pi_handled' })).toEqual({ accepted: false });
    expect((await settled).status).toBe('done');
    expect(fakeLog()).not.toContain('steer without a run');
    // A normal turn on the same process still streams to its own agent_settled.
    await runTurn(client, threadId, '[tool] after the command');
    expect(argvLines()).toHaveLength(1);
  });

  test('a stop that pi never answers ends the turn stopped at the deadline, and the process is gone', async () => {
    setPiStopDeadlineForTests(300);
    try {
      const { client, threadId } = await startThread();
      const { finished } = await startTurn(client, threadId, '[deaf]', 10000);
      await waitFor(() => fakeLog().includes('waiting forever'));
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      expect(fakeLog()).toContain('abort ignored');
      await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    } finally {
      setPiStopDeadlineForTests(null);
    }
  });

  test('a stop while pi never answers the prompt ends the turn stopped at the deadline', async () => {
    setPiStopDeadlineForTests(300);
    try {
      const { client, threadId } = await startThread();
      const { finished } = await startTurn(client, threadId, '[preflight]', 10000);
      await waitFor(() => fakeLog().includes('preflight never ends'));
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
      expect((await client.call('threads.get', { threadId })).status).not.toBe('running');
    } finally {
      setPiStopDeadlineForTests(null);
    }
  });

  test.each(['noclear', 'hang-clear'])('Stop closes a steered pi when clear_queue is uncertain (%s)', async condition => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, `[slow][${condition}] Deploy`, 2000);
    await waitFor(() => fakeLog().includes('waiting for abort'));
    await waitFor(() => harness!.core.journal.listMessages(threadId).some((m) => m.role === 'assistant'));
    expect(await harness!.core.threads.steer(threadId, 'Boite agent coordination. Wait.')).toBe(true);
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    expect(fakeLog()).toContain('clear_queue\n');
    expect(fakeLog()).not.toMatch(/^abort$/m);
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
  });

  test('a stopped pi turn settles while the context read is still unanswered', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[hang-stats] Deploy', 2000);
    await waitFor(() => fakeLog().includes('get_session_stats'));
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
  });

  test('a notify is drawn in the turn and no fire-and-forget method gets an answer', async () => {
    const { client, threadId } = await startThread();
    const logs = collectLogs(client);
    const { finished } = await startTurn(client, threadId, '[notify]', 20000);
    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts).toContainEqual({ type: 'text', text: 'pi: heads up' });
    expect(parts).toContainEqual({ type: 'error', message: 'it broke' });
    expect(fakeLog()).not.toContain('ui-response');
    expect(logs.some((line) => line.includes('refused'))).toBe(false);
  });

  test('a dialog pi gave up on after its timeout takes its card away while the turn runs', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (request) => request.threadId === threadId, 20000);
    const withdrawn = client.next('question.answered', (event) => event.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[timeout][slow]', 20000);
    const request = await asked;
    const answered = await withdrawn;
    expect(answered.questionId).toBe(request.id);
    expect(answered.answer).toBeNull();
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(await client.call('questions.list', { threadId })).toEqual([]);
    expect((await client.call('threads.get', { threadId })).status).toBe('running');
    expect(fakeLog()).not.toContain('ui-response');
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
  });

  test('an automatic compaction draws its divider and the turn reports the context pi counts', async () => {
    const { client, threadId } = await startThread();
    const readings = recordReadings(client, threadId);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    const progress = client.next('thread.updated', thread => thread.id === threadId && thread.progress?.phase === 'compacting');
    await client.call('turns.start', { threadId, prompt: '[compacted] [usage] go on' });
    expect((await finished).status).toBe('done');
    expect((await progress).progress?.phase).toBe('compacting');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts).toContainEqual({ type: 'compaction', trigger: 'auto', preTokens: 180000, postTokens: 30000 });
    // pi's estimate at once, then the first answer measured on the compacted context, then pi's own count at the end.
    expect(readings).toEqual([30000, 15, 4321]);
    expect(thread.context?.tokens).toBe(4321);
    expect(thread.context?.window).toBe(200000);
  });

  test('with background compaction on, pi loads Boite\'s extension with the thread\'s setting, and a changed setting restarts it at the next turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 100000, moments: [] }, backgroundCompaction: true });
    const compactionExtensions = () => fakeLog().split('\n')
      .filter(line => line.startsWith('extension ') && line.endsWith('pi-compaction.mjs'))
      .map(line => line.slice('extension '.length));
    await runTurn(client, threadId, 'first');
    await runTurn(client, threadId, 'second');
    // One process for both turns, launched with the extension and the setting it reads.
    expect(argvLines()).toHaveLength(1);
    const extensions = compactionExtensions();
    expect(extensions).toHaveLength(1);
    expect(readFileSync(extensions[0]!, 'utf8')).toContain("from '@earendil-works/pi-coding-agent'");
    expect(compactionLines()).toEqual([{ tokens: 100000, background: true, ratios: { ...BACKGROUND_COMPACT } }]);

    await client.call('settings.set', { autoCompact: { tokens: 200000, moments: [] } });
    await runTurn(client, threadId, 'third');
    expect(argvLines()).toHaveLength(2);
    expect(compactionLines().map(setting => setting.tokens)).toEqual([100000, 200000]);

    // Off: the next process runs without the compaction extension.
    await client.call('settings.set', { backgroundCompaction: false });
    await runTurn(client, threadId, 'fourth');
    expect(argvLines()).toHaveLength(3);
    expect(compactionLines()).toHaveLength(2);
    expect(compactionExtensions()).toHaveLength(2);
  });

  test('the copy Boite\'s extension hands pi draws a background divider, at a turn end or at pi\'s threshold', async () => {
    const { client, threadId } = await startThread();
    const readings = recordReadings(client, threadId);
    await runTurn(client, threadId, '[swapped] [taken] [usage] go on');
    // The copy pi swapped in names no size: the gauge waits for one instead of keeping the old count.
    expect(readings).toEqual(['pending', 40000, 15, 4321]);
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap((message) => message.parts).filter(part => part.type === 'compaction');
    expect(parts).toEqual([
      { type: 'compaction', trigger: 'auto', preTokens: 100000, postTokens: null, background: true },
      { type: 'compaction', trigger: 'auto', preTokens: 170000, postTokens: 40000, background: true },
    ]);
  });

  test('a gauge a compaction left pending takes the next turn\'s first answer at once', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, '[swapped] go on');
    expect((await client.call('threads.get', { threadId })).context?.pending).toBe(true);
    const readings = recordReadings(client, threadId);
    await runTurn(client, threadId, '[usage] next');
    // 15 is the first answer's usage, written as it ends; 4321 is pi's count when the run settles.
    expect(readings).toEqual(['pending', 15, 4321]);
  });

  test('a warm process takes a new effort and a new model over RPC instead of restarting', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const created = await client.call('threads.create', {
      projectId,
      providerId: 'pi-fake',
      accountId,
      title: 'switching',
      model: 'fake-a/smart',
      effort: 'low',
    });
    const threadId = created.id;
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, '[read-effort]');
    // The title's one-shot pi writes the same log: it ends first, so the warm process's commands read in order.
    await waitFor(() => harness!.core.threads.require(threadId).titleSource === 'agent');
    await client.call('threads.update', { threadId, effort: 'high' });
    await runTurn(client, threadId, 'second');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    await runTurn(client, threadId, 'third');
    const turnProcesses = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(turnProcesses).toHaveLength(1);
    expect(turnProcesses[0]).toContain('model=fake-a/smart provider=fake-a thinking=');
    expect(fakeLog()).toContain('prompt effort low');
    expect(fakeLog()).toContain('level high\n');
    expect(fakeLog()).toContain('model fake-a quick\nget_state\nset_thinking_level\nlevel high\n');
    // pi's listing names the pair of a text two pairs spell: `base` on `fake-a/team`, as at a cold start.
    await client.call('threads.update', { threadId, model: 'fake-a/team/base', effort: 'high' });
    await runTurn(client, threadId, 'fourth');
    expect(argvLines().filter((line) => !line.includes('sessionId= '))).toHaveLength(1);
    expect(fakeLog()).toContain('model fake-a/team base\n');
    // A refresh that puts another pair behind the same id (`fake-a/team` gone, so `team/base` on `fake-a`) moves the
    // warm process to the pair image admission now checks.
    process.env['PI_FAKE_NO_TEAM'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    await runTurn(client, threadId, 'fifth');
    expect(argvLines().filter((line) => !line.includes('sessionId= '))).toHaveLength(1);
    expect(fakeLog()).toContain('model fake-a team/base\n');
  });

  test.each([
    { source: 'account', settings: {defaultThinkingLevel: 'low'}, native: 'low' },
    { source: 'model', settings: {defaultThinkingLevel: 'low', modelThinkingLevels: {'fake-a/smart': 'minimal'}}, native: 'minimal' },
  ])('Pi restores the $source default before the first prompt when explicit effort is cleared at startup', async ({settings, native}) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = JSON.stringify(settings);
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => fakeLog().includes('get_state\nstate asked\n'));
    expect(fakeLog()).not.toContain('prompt effort');
    await client.call('threads.update', { threadId, effort: null });
    expect(await finished).toMatchObject({ status: 'done' });
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${native}`]);
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${native}`, `prompt effort ${native}`]);
  }, 15_000);

  test('a reopened Pi uses the model default after Boite clears a persisted RPC effort', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_PERSIST_EFFORT'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '250';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"low","modelThinkingLevels":{"fake-a/smart":"minimal"}}';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-a/smart', 'high');
    await runTurn(client, threadId, '[read-effort]');
    const transcript = piSessionFile(threadId);
    const original = readFileSync(transcript, 'utf8');
    expect(original).toContain('"thinkingLevel":"high"');
    expect(fakeLog()).toContain('level high\n');
    const reads = countLines('state asked');
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => countLines('state asked') > reads);
    await client.call('threads.update', { threadId, effort: null });
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
    await runTurn(client, threadId, '[read-effort]');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId;
    expect(argvLines().filter(line => line.startsWith(`argv sessionId=${sessionId} `))).toHaveLength(3);
    expect(piSessionFile(threadId)).toBe(transcript);
    expect(readFileSync(transcript, 'utf8').startsWith(original)).toBe(true);
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high', 'prompt effort minimal', 'prompt effort minimal']);
  }, 15_000);

  test.each([true, false])('Pi fails a refused startup effort only when it is still selected (cleared %s)', async cleared => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"low"}';
    process.env['PI_FAKE_REFUSE_EFFORT'] = 'high';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => fakeLog().includes('get_state\nstate asked\n'));
    if (cleared) {
      await client.call('threads.update', { threadId, effort: null });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort low', 'prompt effort low']);
      expect(fakeLog()).not.toContain('refused effort');
    } else {
      expect(await finished).toMatchObject({ status: 'error', error: 'synthetic high effort refusal' });
      expect(fakeLog()).toContain('refused effort high');
      expect(fakeLog()).not.toContain('prompt effort');
    }
  }, 15_000);

  test.each(['ready', 'slow', 'stopped', 'failed'] as const)('Pi handles effort updates during cold startup (%s)', async outcome => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = outcome === 'slow' ? '3800' : '600';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    const refusal = join(harness!.dataDir, 'refuse-state');
    process.env['PI_FAKE_REFUSE_STATE'] = refusal;
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
    const turn = await client.call('turns.start', { threadId, prompt: '[read-effort]' });
    await waitFor(() => fakeLog().includes('get_state\nstate asked\n'));
    expect(fakeLog()).not.toContain('prompt effort');

    if (outcome !== 'slow') await client.call('threads.update', { threadId, effort: 'high' });
    await client.call('threads.update', { threadId, effort: 'low' });
    if (outcome === 'stopped') await client.call('turns.stop', { threadId });
    if (outcome === 'failed') writeFileSync(refusal, '');
    const result = await finished;
    const writes = fakeLog().match(/^(?:level|prompt effort) .*$/gm) ?? [];
    const opens = outcome === 'ready' || outcome === 'slow';
    if (opens) {
      expect(result.status).toBe('done');
      expect(writes).toEqual(['level low', 'prompt effort low']);
    } else {
      if (outcome === 'stopped') expect(result.status).toBe('stopped');
      else expect(result).toMatchObject({ status: 'error', error: 'synthetic get_state refusal' });
      expect(writes).toEqual([]);
    }
    expect(harness!.core.journal.getTurn(turn.id)?.execution?.effort).toBe(opens ? 'low' : null);
  }, 15_000);

  test('the first prompt takes a live effort queued during long warm preparation', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '3800';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick' });
    const { finished } = await startTurn(client, threadId, '[read-effort]', 15_000);
    await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nstate asked\n'));
    await client.call('threads.update', { threadId, effort: 'low' });

    expect(await finished).toMatchObject({ status: 'done' });
    expect(fakeLog().match(/^(?:level|prompt effort) .*$/gm)).toEqual(['level low', 'prompt effort low']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  }, 20_000);

  test('a Pi turn joining a prepared launch after model alignment started takes the live effort', async () => {
    process.env['PI_FAKE_CASE'] = 'reasoning';
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      process.env['PI_FAKE_SLOW_STATE'] = '800';
      const { id: threadId } = await client.call('threads.create', { projectId, accountId, providerId: 'pi-fake', title: 'Prepared', model: 'fake-b/plain' });
      await client.call('threads.focus', { threadId, protectedThreadIds: [threadId] });
      await waitFor(() => fakeLog().includes('model fake-b plain\nget_state\nstate asked'));
      expect(countLines('prompt')).toBe(0);

      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      await client.call('threads.update', { threadId, effort: 'low' });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: 'low' } });
      expect(fakeLog()).toContain('prompt on fake-b/plain low');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      delete process.env['PI_FAKE_CASE'];
    }
  });

  test.each(['coalesced', 'responded', 'unanswered', 'stopped'] as const)('the first prompt on a warm model waits for the latest live effort (%s)', async outcome => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    if (outcome === 'responded') process.env['PI_FAKE_SLOW_EFFORT'] = '500';
    const silent = join(tmpdir(), `pi-prompt-effort-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    if (outcome === 'unanswered') setPiStopDeadlineForTests(400);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
      await runTurn(client, threadId, 'Warm up');
      await client.call('threads.update', { threadId, model: 'fake-a/quick' });
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 15_000);
      await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nstate asked\n'));
      if (outcome === 'unanswered') writeFileSync(silent, 'set_thinking_level');
      await client.call('threads.update', { threadId, effort: 'high' });
      if (outcome === 'responded') await waitFor(() => fakeLog().includes('level high'));
      if (outcome === 'unanswered') {
        await waitFor(() => fakeLog().includes('unanswered effort high'));
        rmSync(silent);
      }
      await client.call('threads.update', { threadId, effort: 'low' });
      if (outcome !== 'stopped') await waitFor(() => fakeLog().includes('waiting for abort'));
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped' });
      const writes = fakeLog().match(/^(?:unanswered effort|level|prompt effort) .*$/gm) ?? [];
      if (outcome === 'stopped') expect(writes).toEqual([]);
      else if (outcome === 'coalesced') expect(writes).toEqual(['level low', 'prompt effort low']);
      else expect(writes).toEqual([outcome === 'unanswered' ? 'unanswered effort high' : 'level high', 'level low', 'prompt effort low']);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 15_000);

  test.each([false, true])('a warm model without an effort default inherits the previous native effort (unanswered %s)', async unanswered => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '80';
    const silent = join(tmpdir(), `pi-inherit-effort-${process.pid}-${Date.now()}`);
    const endOnState = silent + '-settle';
    process.env['PI_FAKE_SILENT'] = silent;
    process.env['PI_FAKE_END_ON_STATE'] = endOnState;
    setPiStopDeadlineForTests(250);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
      const started = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const { core } = harness!;
      const handle = core.threads.runner.handles.get(threadId)!;
      const apply = handle.applySettings!;
      let refusal: unknown;
      handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
      if (unanswered) writeFileSync(silent, 'set_thinking_level');
      await client.call('threads.update', { threadId, effort: 'high' });
      if (unanswered) {
        await waitFor(() => refusal !== undefined);
        expect(fakeLog()).toContain('unanswered effort high');
        rmSync(silent);
      } else await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === 'high');
      writeFileSync(endOnState, '');
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      expect(await handle.steer!('Use this', [image])).toBe(false);
      expect(await finished).toMatchObject({ status: 'done' });
      await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: null });
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort medium', 'prompt effort medium']);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
      rmSync(endOnState, { force: true });
    }
  }, 15_000);

  test('a replacement effort reaches the first prompt when the initial write never answers', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_EFFORT'] = '150';
    const silent = join(tmpdir(), `pi-replace-effort-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    setPiStopDeadlineForTests(LIVE_SETTINGS_TIMEOUT_MS);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
      writeFileSync(silent, 'set_thinking_level');
      const { finished } = await startTurn(client, threadId, '[read-effort]');
      await waitFor(() => fakeLog().includes('unanswered effort high'));
      rmSync(silent);
      await client.call('threads.update', { threadId, effort: 'low' });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: 'low' } });
      expect(fakeLog().match(/^(?:unanswered effort|level|prompt effort) .*$/gm)).toEqual([
        'unanswered effort high', 'level low', 'prompt effort low',
      ]);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 15_000);

  test('the first prompt records its effort without waiting for live settings', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    const { finished } = await startTurn(client, threadId, '[read-effort]');
    await waitFor(() => fakeLog().includes('state asked'));
    const handle = harness!.core.threads.runner.handles.get(threadId)!;
    // This turn can finish while the live queue is still waiting on the driver.
    const release = Promise.withResolvers<void>();
    const apply = handle.applySettings!;
    handle.applySettings = async (change, signal) => {
      await release.promise;
      return apply(change, signal);
    };
    try {
      await client.call('threads.update', { threadId, effort: 'low' });
      const turn = await finished;
      expect(fakeLog()).toContain('prompt effort low');
      expect(turn).toMatchObject({ status: 'done', execution: { effort: 'low' } });
      expect(turn.execution?.startedOn).toBeUndefined();
    } finally {
      release.resolve();
    }
  }, 15_000);

  test('a warm model can restore its own default after the state read times out', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = JSON.stringify({ modelThinkingLevels: { 'fake-a/quick': 'minimal' } });
    const silent = join(tmpdir(), `pi-model-default-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    setPiReadDeadlineForTests(200);
    try {
      writeFileSync(silent, 'get_state');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
      const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nget_state unanswered\n'));
      rmSync(silent);
      await waitFor(() => fakeLog().includes('waiting for abort'));
      expect(fakeLog()).toContain('prompt effort high');
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === null, 1_500);
      expect(fakeLog().match(/^level .*$/gm)?.at(-1)).toBe('level minimal');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high', 'prompt effort minimal']);
    } finally {
      setPiReadDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 15_000);

  test('a warm model already active in Pi keeps its default when the state read times out', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = JSON.stringify({ modelThinkingLevels: { 'fake-a/quick': 'minimal' } });
    const silent = join(tmpdir(), `pi-same-model-default-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up [switch-quick]');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    setPiReadDeadlineForTests(800);
    try {
      writeFileSync(silent, 'get_state');
      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nget_state unanswered\n'));
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
      await client.call('threads.update', { threadId, effort: null });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort minimal']);
    } finally {
      setPiReadDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort minimal', 'prompt effort minimal']);
  }, 15_000);

  test.each([false, true])('a warm model already active in Pi keeps the later hook effort (state unanswered %s)', async silent => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'high';
    process.env['PI_FAKE_SLOW_STATE'] = '200';
    if (silent) process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up [switch-quick]');
    const writes = fakeLog().match(/^level .*$/gm);
    expect(writes).toEqual(['level low']);
    expect(fakeLog()).toContain('later hook effort high');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'high' });
    setPiReadDeadlineForTests(800);
    try {
      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      const read = silent ? 'model state unanswered' : 'state asked';
      await waitFor(() => fakeLog().includes(`model fake-a quick\nget_state\n${read}\n`));
      await client.call('threads.update', { threadId, effort: null });
      expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high']);
      expect(fakeLog().match(/^level .*$/gm)).toEqual(writes);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
  }, 15_000);

  test('a warm model follows the level set by a later model_select hook', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'low';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: null });
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog()).toContain('model fake-a quick\nlater hook effort low\nget_state\n');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort low']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([null, 'low'])('a warm model sees Pi effort changes during an unanswered state read (selected %s)', async effort => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"modelThinkingLevels":{"fake-a/smart":"low"}}';
    process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
    process.env['PI_FAKE_DURING_MODEL_STATE_EFFORT'] = 'high';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: 'low' });
    setPiReadDeadlineForTests(800);
    try {
      const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
      if (effort === null) {
        await waitFor(() => fakeLog().includes('effort during state read high'));
        await client.call('threads.update', { threadId, effort });
      }
      expect(await finished).toMatchObject({ status: 'done', execution: { effort } });
      const writes = effort === null ? '' : 'set_thinking_level\nlevel low\n';
      expect(fakeLog()).toContain(`model fake-a quick\nget_state\nmodel state unanswered\neffort during state read high\n${writes}prompt\nprompt effort ${effort ?? 'high'}`);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    } finally {
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
  }, 15_000);

  test.each([
    { order: 'state-first', selected: null, expected: 'high', log: 'state low then effort high', write: '' },
    { order: 'state-first', selected: 'low', expected: 'low', log: 'state low then effort high', write: 'set_thinking_level\nlevel low\n' },
    { order: 'event-first', selected: null, expected: 'low', log: 'effort high then state low', write: '' },
  ])('a warm model uses the newest effort in one RPC read ($order, picked $expected)', async ({ order, selected, expected, log, write }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"modelThinkingLevels":{"fake-a/smart":"low"}}';
    process.env['PI_FAKE_MODEL_STATE_ORDER'] = order;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', selected ?? undefined);
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, model: 'fake-a/quick', effort: selected });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const started = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(fakeLog()).toContain(`model fake-a quick\nget_state\n${log}\n${write}prompt\nprompt effort ${expected}`);
    if (selected === null) {
      await client.call('threads.update', { threadId, effort: 'minimal' });
      await waitFor(() => harness!.core.journal.getTurn(started.id)?.execution?.effort === 'minimal');
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => harness!.core.journal.getTurn(started.id)?.execution?.effort === null);
      expect(fakeLog().match(/^level .*$/gm)).toEqual(['level minimal', `level ${expected}`]);
    }
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    await client.call('turns.stop', { threadId });
    expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: selected } });
  });

  test('a warm Pi in automatic mode keeps the level selected by a hook between prompts', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, '[end-effort-high] Warm up');
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog()).toContain('end hook effort high');
    expect(fakeLog().match(/^(?:level|prompt effort) .*$/gm)).toEqual(['prompt effort high']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test('a warm Pi applies explicit effort using the model selected by an extension', async () => {
    process.env['PI_FAKE_TEXT_ONLY_SMART'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, '[read-effort] [switch-quick]');
    await client.call('threads.update', { threadId, effort: 'high' });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    expect(fakeLog().match(/^prompt on .*$/gm)).toEqual(['prompt on fake-a/smart off', 'prompt on fake-a/quick high']);
    await client.call('threads.update', { threadId, effort: 'low' });
    await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === 'low');
    await client.call('threads.update', { threadId, effort: null });
    await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === null);
    expect(fakeLog().match(/^level .*$/gm)).toEqual(['level high', 'level medium', 'level off']);
    await client.call('turns.stop', { threadId });
    expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
  });

  test.each(['get_state', 'set_model'])('Pi uses the model reported after %s in the same read', async command => {
    process.env['PI_FAKE_TEXT_ONLY_SMART'] = '1';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_LATE_MODEL_REPORT'] = command;
    const warm = command === 'set_model';
    if (warm) process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, warm ? 'fake-a/quick' : 'fake-a/smart', 'high');
    if (warm) {
      await runTurn(client, threadId, 'Warm up');
      await client.call('threads.update', { threadId, model: 'fake-a/smart', effort: 'high' });
    }
    setPiReadDeadlineForTests(800);
    try {
      await runTurn(client, threadId, '[read-effort]');
    } finally {
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
    expect(fakeLog()).toContain(`${command} then model_select fake-a/quick`);
    if (warm) expect(fakeLog()).toContain('model state unanswered');
    expect(fakeLog().match(/^prompt on .*$/gm)).toEqual(['prompt on fake-a/quick high']);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test('a warm Pi can select its former default explicitly after a restore and a later hook', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    const client = await startCore({ warmProcessMinutes: 5 });
    const marker = join(harness!.dataDir, 'end-on-state');
    process.env['PI_FAKE_END_ON_STATE'] = marker;
    const threadId = await piThread(client, 'fake-a/smart');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const warm = await client.call('turns.start', { threadId, prompt: '[slow] [end-effort-high] Warm up' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    for (const effort of ['high', null] as const) {
      await client.call('threads.update', { threadId, effort });
      await waitFor(() => harness!.core.journal.getTurn(warm.id)?.execution?.effort === effort);
    }
    // An image steer reads state. The fake settles the run before answering it, without stopping the warm peer.
    writeFileSync(marker, '');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    expect(await harness!.core.threads.runner.handles.get(threadId)!.steer!('Read', [image])).toBe(false);
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });

    const reads = countLines('state asked');
    const next = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    await client.call('turns.start', { threadId, prompt: '[read-effort]', attachments: [image] });
    await waitFor(() => countLines('state asked') > reads);
    await client.call('threads.update', { threadId, effort: 'medium' });
    expect(await next).toMatchObject({ status: 'done', execution: { effort: 'medium' } });
    expect(fakeLog().match(/^(?:level|end hook effort|prompt effort) .*$/gm)).toEqual([
      'level high', 'level medium', 'end hook effort high', 'level medium', 'prompt effort medium',
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([
    { order: 'ack-first', held: [], selected: 'low', native: 'high' },
    { order: 'event-first', held: [], selected: 'low', native: 'high' },
    { order: 'hook-first', held: [], selected: 'low', native: 'high' },
    { order: 'superseded', held: ['high'], selected: 'low', native: 'medium' },
    { order: 'coalesced', held: ['high'], selected: 'low', native: 'medium' },
    { order: 'crossed', held: ['high'], selected: 'low', native: 'medium' },
    { order: 'chain', held: ['high', 'low'], selected: 'high', native: 'minimal' },
    { order: 'clamped', held: [], selected: 'low', effective: 'medium', native: 'high' },
    { order: 'clamped-noop', held: ['high'], selected: 'low', effective: 'medium', native: 'medium' },
  ])('Pi preserves selected and automatic effort across several records in one read ($order)', async ({ order, held, selected, effective = selected, native }) => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    if (order === 'clamped') process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"minimal"}';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart');
    await runTurn(client, threadId, 'Warm up');
    const reads = countLines('state asked');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    await client.call('turns.start', { threadId, prompt: '[read-effort]', attachments: [image] });
    await waitFor(() => countLines('state asked') > reads);
    for (const effort of held) {
      await client.call('threads.update', { threadId, effort });
      await waitFor(() => fakeLog().includes(`held effort output ${effort}`));
    }
    await client.call('threads.update', { threadId, effort: selected });
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: selected } });
    await client.call('threads.update', { threadId, effort: null });
    await runTurn(client, threadId, '[read-effort]');
    const levels = [...(fakeLog().match(/^(?:level|effort ACK hook|held effort output|prompt effort) .*$/gm) ?? [])];
    expect(levels).toEqual([
      ...(held.length ? held.map(effort => `held effort output ${effort}`) : ['effort ACK hook high']),
      ...(order === 'hook-first' || order === 'clamped' ? [] : [`level ${effective}`]),
      `prompt effort ${effective}`, ...(native === effective ? [] : [`level ${native}`]), `prompt effort ${native}`,
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([
    { order: 'clamped-coalesced-noop', third: 'high' },
    { order: 'clamped-coalesced-missing-refusal', third: 'minimal' },
    { order: 'clamped-coalesced-native', third: 'high', native: 'xhigh' },
  ])('a setter without an echo leaves the later echoes for their own replies ($order)', async ({ order, third, native = 'off' }) => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"off"}';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
    await runTurn(client, threadId, 'Warm up');
    await client.call('threads.update', { threadId, effort: 'medium' });
    const reads = countLines('state asked');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]', attachments: [image] });
    await waitFor(() => countLines('state asked') > reads);
    for (const effort of ['medium', 'low', third]) {
      if (effort !== 'medium') await client.call('threads.update', { threadId, effort });
      await waitFor(() => fakeLog().includes(`held effort output ${effort}`));
    }
    await client.call('threads.update', { threadId, effort: 'medium' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(harness!.core.journal.getTurn(turn.id)?.execution?.effort).toBe('medium');
    await client.call('threads.update', { threadId, effort: null });
    await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === null);
    expect(fakeLog().match(/^(?:level|held effort output|native effort|prompt effort) .*$/gm)).toEqual([
      'level high', 'held effort output medium', ...(native === 'off' ? [] : [`native effort ${native}`]),
      'held effort output low', `held effort output ${third}`, 'level medium', 'prompt effort medium', `level ${native}`,
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
    await client.call('turns.stop', { threadId });
    expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
  });

  test.each([
    { order: 'model-first', requested: 'high', effective: 'high' },
    { order: 'model-first-clamped', requested: 'low', effective: 'medium' },
  ])('live Pi effort preserves the default when a model report precedes the setter ($order)', async ({ order, requested, effective }) => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"modelThinkingLevels":{"fake-a/quick":"off"}}';
    process.env['PI_FAKE_SLOW_STATE'] = '100';
    const client = await startCore({ warmProcessMinutes: 5 });
    const marker = join(harness!.dataDir, 'end-on-state');
    process.env['PI_FAKE_END_ON_STATE'] = marker;
    const threadId = await piThread(client, 'fake-a/smart');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    for (const effort of [requested, null]) {
      await client.call('threads.update', { threadId, effort });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === effort);
    }
    writeFileSync(marker, '');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    expect(await harness!.core.threads.runner.handles.get(threadId)!.steer!('Read', [image])).toBe(false);
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^(?:model_select|level|prompt on) .*$/gm)).toEqual([
      'prompt on fake-a/smart medium', `model_select fake-a/quick before effort ${requested}`,
      `level ${effective}`, 'level off', 'prompt on fake-a/quick off',
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each(['live-clear', 'live-clear-split'] as const)('clearing live effort restores the native level reported during the write (%s)', async order => {
    process.env['PI_FAKE_EFFORT_ACK_ORDER'] = order;
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"off"}';
    setPiStopDeadlineForTests(250);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', 'high');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10_000);
      const turn = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const { core } = harness!;
      if (order === 'live-clear-split') {
        const handle = core.threads.runner.handles.get(threadId)!;
        const apply = handle.applySettings!;
        let refusal: unknown;
        handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
        await client.call('threads.update', { threadId, effort: 'medium' });
        await waitFor(() => refusal !== undefined);
        expect(refusal).toMatchObject({ message: 'pi agent: request timed out' });
        expect(core.journal.getTurn(turn.id)?.execution?.effort).toBe('high');
      }
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => core.journal.getTurn(turn.id)?.execution?.effort === null);
      expect(fakeLog().match(/^(?:level|native effort|held effort|late effort reply|prompt effort).*$/gm)).toEqual([
        'level high', 'prompt effort high', ...(order === 'live-clear-split' ? ['held effort medium'] : []),
        'native effort xhigh', ...(order === 'live-clear-split' ? ['late effort reply'] : []), 'level off', 'level xhigh',
      ]);
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped', execution: { effort: null } });
    } finally {
      setPiStopDeadlineForTests(null);
    }
  });

  test('a refused effort write leaves a subsequent Pi hook at that level as the default', async () => {
    process.env['PI_FAKE_REFUSE_EFFORT'] = 'high';
    process.env['PI_FAKE_SLOW_STATE'] = '100';
    const client = await startCore({ warmProcessMinutes: 5 });
    const marker = join(harness!.dataDir, 'end-on-state');
    process.env['PI_FAKE_END_ON_STATE'] = marker;
    const threadId = await piThread(client, 'fake-a/smart');
    const { finished } = await startTurn(client, threadId, '[slow] [end-effort-high]', 10_000);
    await waitFor(() => fakeLog().includes('waiting for abort'));
    await client.call('threads.update', { threadId, effort: 'high' });
    await waitFor(() => fakeLog().includes('refused effort high'));
    writeFileSync(marker, '');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    expect(await harness!.core.threads.runner.handles.get(threadId)!.steer!('Read', [image])).toBe(false);
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: null } });
    await client.call('threads.update', { threadId, effort: null });
    await runTurn(client, threadId, '[read-effort]');
    expect(fakeLog().match(/^(?:refused effort|end hook effort|level|prompt effort) .*$/gm)).toEqual([
      'refused effort high', 'end hook effort high', 'prompt effort high',
    ]);
    expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
  });

  test.each([
    { change: 'updates', before: 'high', sent: 'medium', moved: false },
    { change: 'adds', before: 'low', sent: 'medium', moved: false },
    { change: 'clears', before: 'high', sent: 'low', moved: false },
    { change: 'keeps handover on', before: 'high', sent: null, moved: true },
  ])('the first Pi prompt $change its selection divider', async ({ before, sent, moved }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-a/smart', 'low');
    await runTurn(client, threadId, 'Original turn');
    const account = moved ? await client.call('accounts.add', { providerId: 'pi-fake', label: 'Other', useDefaultLocation: true }) : null;
    await client.call('threads.update', { threadId, model: 'fake-a/smart', effort: before, ...(account ? { accountId: account.id } : {}) });
    const precedingReads = countLogLines(fakeLog(), 'state asked');
    const events: RpcEvents['turn.switched'][] = [];
    client.on('turn.switched', event => events.push(event));
    const starting = client.next('turn.started', turn => turn.threadId === threadId, 10_000);
    const { finished } = await startTurn(client, threadId, '[read-effort]', 10_000);
    const started = await starting;
    expect(started.switched?.to.effort).toBe(before === 'low' && !moved ? undefined : before);
    await waitFor(() => countLogLines(fakeLog(), 'state asked') > precedingReads);
    await client.call('threads.update', { threadId, model: 'fake-a/smart', effort: sent });
    expect(await finished).toMatchObject({ status: 'done', execution: { effort: sent } });
    expect(fakeLog()).toContain(`prompt effort ${sent ?? 'medium'}`);
    const stored = harness!.core.journal.getTurn(started.id)!;
    if (sent === 'low') expect(stored.switched).toBeUndefined();
    else expect(stored.switched).toMatchObject({ from: { effort: 'low' }, to: { effort: sent } });
    expect(events.at(-1)).toEqual({ threadId, turnId: started.id, switched: stored.switched ?? null, effort: sent });
    if (moved) {
      const handover = events[0]?.switched?.handover;
      expect(handover).toMatchObject({ session: 'fresh', full: 2 });
      expect(stored.switched?.handover).toEqual(handover);
    }
    expect((await client.call('threads.get', { threadId })).turns.find(turn => turn.id === started.id)?.switched).toEqual(stored.switched);
  }, 15_000);

  test.each([
    { bound: 'pi', deadline: 250, error: 'timed out', nextEffort: 'medium' },
    { bound: 'core', deadline: null, error: 'cancelled', nextEffort: 'low' },
  ])('an unanswered live effort change expires in $bound and the running turn can take the next change', async ({ deadline, error, nextEffort }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const silent = join(tmpdir(), `pi-live-effort-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    setPiStopDeadlineForTests(deadline);
    try {
      const { client, threadId } = await startThread(undefined, 'fake-a/smart', 'low');
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: '[slow] Stay running' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const { core } = harness!;
      const handle = core.threads.runner.handles.get(threadId)!;
      const apply = handle.applySettings!;
      let refusal: unknown;
      handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
      writeFileSync(silent, 'set_thinking_level');
      await client.call('threads.update', { threadId, effort: 'high' });
      await waitFor(() => fakeLog().includes('set_thinking_level unanswered'));
      await waitFor(() => refusal !== undefined, 5_000);
      expect(refusal).toMatchObject({ message: `pi agent: request ${error}` });
      expect(core.journal.getTurn(started.id)).toMatchObject({ status: 'running', execution: { effort: 'low' } });

      rmSync(silent);
      await client.call('threads.update', { threadId, effort: nextEffort });
      await waitFor(() => fakeLog().includes(`level ${nextEffort}`));
      await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === nextEffort);
      await waitFor(() => fakeLog().includes('late effort reply'));
      expect(core.journal.getTurn(started.id)?.execution?.effort).toBe(nextEffort);
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(1);
      await client.call('turns.stop', { threadId });
      expect(await finished).toMatchObject({ status: 'stopped' });
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 20_000);

  test.each([
    { scenario: 'on a new process', switchModel: false, explicit: false },
    { scenario: 'while switching models on a warm process', switchModel: true, explicit: false },
    { scenario: 'after switching a warm process to a model with an explicit effort', switchModel: true, explicit: true },
  ])('an unanswered live effort returns to the native default $scenario', async ({ switchModel, explicit }) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const silent = join(tmpdir(), `pi-default-effort-${process.pid}-${Date.now()}`);
    const endOnState = silent + '-settle';
    process.env['PI_FAKE_SILENT'] = silent;
    process.env['PI_FAKE_END_ON_STATE'] = endOnState;
    process.env['PI_FAKE_SLOW_STATE'] = switchModel ? '400' : '80';
    setPiStopDeadlineForTests(250);
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/smart', explicit ? 'low' : undefined);
      if (switchModel) {
        await runTurn(client, threadId, 'Warm up');
        await client.call('threads.update', { threadId, model: 'fake-a/quick', ...(explicit ? { effort: 'high' } : {}) });
      }
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: '[slow] [read-effort]' });
      const { core } = harness!;
      if (switchModel && !explicit) {
        // Change the live effort once the new model is on, while Pi is still answering the default-level read.
        await waitFor(() => fakeLog().includes('model fake-a quick\nget_state\nstate asked\n'));
        await client.call('threads.update', { threadId, effort: 'high' });
        await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === 'high');
      }
      await waitFor(() => fakeLog().includes('waiting for abort'));
      const promptEffort = switchModel ? 'high' : 'medium';
      const unansweredEffort = switchModel ? 'low' : 'high';
      expect(fakeLog()).toContain(`prompt effort ${promptEffort}`);
      const handle = core.threads.runner.handles.get(threadId)!;
      const apply = handle.applySettings!;
      let refusal: unknown;
      handle.applySettings = (change, signal) => apply(change, signal).catch(error => { refusal = error; throw error; });
      writeFileSync(silent, 'set_thinking_level');
      await client.call('threads.update', { threadId, effort: unansweredEffort });
      await waitFor(() => fakeLog().includes('set_thinking_level unanswered'));
      await waitFor(() => refusal !== undefined);
      expect(refusal).toMatchObject({ message: 'pi agent: request timed out' });
      expect(fakeLog()).toContain(`unanswered effort ${unansweredEffort}`);
      rmSync(silent);
      await client.call('threads.update', { threadId, effort: null });
      await waitFor(() => fakeLog().includes('late effort reply'));
      await waitFor(() => core.journal.getTurn(started.id)?.execution?.effort === null);
      expect(fakeLog().match(/^level .*$/gm)?.at(-1)).toBe('level medium');
      writeFileSync(endOnState, '');
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      expect(await handle.steer!('Use this', [image])).toBe(false);
      expect(await finished).toMatchObject({ status: 'done' });
      const turnProcesses = () => argvLines().filter(line => !line.includes('sessionId= '));
      expect(turnProcesses()).toHaveLength(1);
      await runTurn(client, threadId, '[read-effort]');
      expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${promptEffort}`, 'prompt effort medium']);
      // A launch with an explicit effort has a different warm-session key from one without it.
      expect(turnProcesses()).toHaveLength(explicit ? 2 : 1);
    } finally {
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
      rmSync(endOnState, { force: true });
    }
  }, 20_000);

  test('a pair pi listed only after the warm process started opens a new process on it, in the same session', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'fake-a/team/base', effort: 'high' });
    await client.call('threads.update', { threadId, title: 'refreshed' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, '[read-effort]');
    // pi's models gain `base` on `fake-a/team`, which the catalog then keeps for that text: the running pi read its
    // models at start and would refuse it.
    delete process.env['PI_FAKE_NO_TEAM'];
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    await runTurn(client, threadId, '[read-effort]');
    const launched = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    expect(launched[0]).toContain('model=fake-a/team/base provider=fake-a thinking=');
    expect(launched[1]).toContain('model=fake-a/team/base provider=fake-a/team thinking=');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high', 'prompt effort high']);
    expect(launched[1]!.split(' ')[1]).toBe(launched[0]!.split(' ')[1]!);
    expect(fakeLog()).not.toContain('model fake-a/team base\n');
  });

  test.skipIf(process.platform !== 'linux')('closing a reopened Pi stops tools left by its previous process', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    process.env['PI_FAKE_SLOW_EXIT'] = '30';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/team/base');
    const { core } = harness!;
    const { accountId } = core.threads.require(threadId);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    await runTurn(client, threadId, '[lingering-tool] Open a tool');
    const pid = Number(fakeLog().match(/^lingering tool (\d+)$/m)?.[1]);
    const birth = linuxStartKey(pid);
    const alive = () => {
      if (birth === null || linuxStartKey(pid) !== birth) return false;
      try { return !/\) Z /.test(readFileSync(`/proc/${pid}/stat`, 'utf8')); } catch { return false; }
    };
    try {
      expect(alive()).toBe(true);
      delete process.env['PI_FAKE_NO_TEAM'];
      await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
      await runTurn(client, threadId, 'Use the replacement');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(2);
      expect(alive()).toBe(true);
      getDriver('pi').releaseThread?.(threadId);
      await waitFor(() => core.procs.liveCount(threadId) === 0);
      expect(await thrown(waitFor(() => !alive(), 750))).not.toThrow();
    } finally {
      if (alive()) process.kill(pid, 'SIGKILL');
    }
  });

  test('a reopen waits for the old pi to exit, and a stop meanwhile opens no new one', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    process.env['PI_FAKE_SLOW_EXIT'] = '1500';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const thread = async (title: string): Promise<string> => {
      const { id } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title, model: 'fake-a/team/base' });
      await client.call('threads.subscribe', { threadId: id });
      await runTurn(client, id, 'first');
      return id;
    };
    const waited = await thread('waited'), stopped = await thread('stopped');
    delete process.env['PI_FAKE_NO_TEAM'];
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    const session = harness!.core.threads.require(waited).sessionId;
    // pi's shutdown hooks may still write the session file: the new process opens it once the old one has exited.
    await runTurn(client, waited, 'second');
    expect(harness!.core.threads.require(waited).sessionId).toBe(session);
    // The whole log in the message when the old process's exit is missing.
    expect(fakeLog()).toContain(`exited ${session}\n`);
    const lines = fakeLog().split('\n');
    expect(lines.indexOf(`exited ${session}`)).toBeLessThan(lines.findLastIndex(line => line.startsWith(`argv sessionId=${session} `)));
    const launched = argvLines().length;
    const { finished } = await startTurn(client, stopped, 'second', 20_000);
    const other = harness!.core.threads.require(stopped).sessionId;
    await waitFor(() => fakeLog().includes(`shutting down ${other}`));
    await client.call('turns.stop', { threadId: stopped });
    // The stop ends the turn while the old pi finishes shutting down.
    expect((await finished).status).toBe('stopped');
    expect(fakeLog()).not.toContain(`exited ${other}`);
    await new Promise(resolve => setTimeout(resolve, 300));
    expect(argvLines()).toHaveLength(launched);
    // A turn that waits for that exit stops at once too, and its session, closed before it launched pi, still holds
    // the next one behind the old pi's exit.
    const waiting = await startTurn(client, stopped, 'third', 20_000);
    await new Promise(resolve => setTimeout(resolve, 150));
    const stoppedAt = Date.now();
    await client.call('turns.stop', { threadId: stopped });
    expect((await waiting.finished).status).toBe('stopped');
    expect(Date.now() - stoppedAt).toBeLessThan(500);
    expect(fakeLog()).not.toContain(`exited ${other}`);
    expect(argvLines()).toHaveLength(launched);
    await runTurn(client, stopped, 'fourth');
    const after = fakeLog().split('\n');
    expect(after.indexOf(`exited ${other}`)).toBeGreaterThan(-1);
    expect(after.indexOf(`exited ${other}`)).toBeLessThan(after.findLastIndex(line => line.startsWith(`argv sessionId=${other} `)));
  }, 20_000);

  test('a reopen whose old pi outlives the deadline opens that session only once it has exited', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    process.env['PI_FAKE_SLOW_EXIT'] = '2000';
    setPiStopDeadlineForTests(400);
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'stuck', model: 'fake-a/team/base' });
      await client.call('threads.subscribe', { threadId: id });
      await runTurn(client, id, 'first');
      const session = harness!.core.threads.require(id).sessionId;
      const first = fakeLog().split('\n').length - 1;
      delete process.env['PI_FAKE_NO_TEAM'];
      await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
      // The old pi still runs its shutdown hooks past the deadline: a turn meanwhile fails rather than open its session
      // file beside it, unless a slow machine gave it time to exit first.
      for (const prompt of ['second', 'third']) {
        const { finished } = await startTurn(client, id, prompt, 20_000);
        const ended = await finished;
        if (ended.status !== 'done') expect(ended.error).toContain('did not exit');
      }
      await waitFor(() => fakeLog().includes(`exited ${session}`));
      await runTurn(client, id, 'fourth');
      const lines = fakeLog().split('\n');
      const opened = lines.flatMap((line, index) => index >= first && line.startsWith(`argv sessionId=${session} `) ? [index] : []);
      expect(opened.length).toBeGreaterThan(0);
      expect(Math.min(...opened)).toBeGreaterThan(lines.indexOf(`exited ${session}`));
    } finally {
      setPiStopDeadlineForTests(null);
    }
  }, 20_000);

  test('a plain prompt reaches a text-only pi model when the conversation it carries holds images', async () => {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'history', model: 'fake-a/smart' });
    await client.call('threads.subscribe', { threadId });
    // A real picture, which the carried history keeps as its preview.
    const image: ImageAttachment = { kind: 'image', name: 'dot.png', mimeType: 'image/png', data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' };
    const shown = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    expect(await shown).toMatchObject({ status: 'done', error: null });
    // Another account starts a new session, which gets the conversation, its image included; pi replaces it for a model that reads none.
    const other = await client.call('accounts.add', { providerId: 'pi-fake', label: 'Other', useDefaultLocation: true });
    await client.call('providers.probe', { providerId: 'pi-fake', accountId: other.id });
    await client.call('threads.update', { threadId, accountId: other.id, model: 'fake-b/plain' });
    const asked = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'What did it say?' });
    expect(await asked).toMatchObject({ status: 'done', error: null });
    expect(fakeLog().split('\n').filter(line => line.startsWith('image image/png'))).toHaveLength(2);
  });

  test('input steered while the driver checks that the running pi reads images waits for the next turn', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'checking', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const asked = fakeLog().split('\n').filter(line => line === 'state asked').length;
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    const turn = await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    await waitFor(() => fakeLog().split('\n').filter(line => line === 'state asked').length > asked);
    // The old process is about to be replaced: what it accepted now would go with it.
    expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Also this', clientRequestId: 'pi_checking_steer' })).toEqual({ accepted: false });
    expect(await finished).toMatchObject({ status: 'done', error: null });
    expect(fakeLog()).not.toContain('steering Also this');
  }, 20_000);

  test('an image steer whose turn ends while pi reads the model leaves no unconfirmed delivery behind', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '2000';
    const { client, threadId } = await startThread(undefined, 'fake-a/smart');
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    const asked = fakeLog().split('\n').filter(line => line === 'state asked').length;
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const steered = client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_cut_state' });
    await waitFor(() => fakeLog().split('\n').filter(line => line === 'state asked').length > asked);
    const ended = client.next('turn.finished', done => done.id === turn.id, 20_000);
    await client.call('turns.stop', { threadId });
    await ended;
    expect(await steered).toEqual({ accepted: false });
    expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all('pi_cut_state')).toEqual([]);
    expect(fakeLog()).not.toContain('steering Use this');
  }, 20_000);

  test('an image steer whose run pi ends while it reads the model is not sent', async () => {
    const ended = join(tmpdir(), `pi-end-on-state-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SLOW_STATE'] = '200';
    process.env['PI_FAKE_END_ON_STATE'] = ended;
    try {
      const { client, threadId } = await startThread(undefined, 'fake-a/smart');
      // pi's stats hang after the run, so the turn is over in pi but not yet settled in Boite when the state comes.
      const finished = client.next('turn.finished', done => done.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: '[hang-stats] [slow] Deploy' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      writeFileSync(ended, '');
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      const steered = await client.call('turns.steer', { threadId, turnId: started.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_ended_run' });
      expect(steered).toEqual({ accepted: false });
      expect(fakeLog()).not.toContain('steer without a run');
      expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all('pi_ended_run')).toEqual([]);
      await finished;
    } finally {
      rmSync(ended, { force: true });
    }
  }, 20_000);

  test('an image steer refused because pi gave no state in time leaves no unconfirmed delivery behind', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    try {
      const { client, threadId } = await startThread(undefined, 'fake-a/smart');
      const asked = () => fakeLog().split('\n').filter(line => line === 'state asked').length;
      const before = asked();
      const turn = await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
      // The run is up and the state read after its prompt went out on the default deadline: only the steer's own
      // read gets the short one. A short deadline from the start fails the turn itself once a loaded runner is late.
      await waitFor(() => fakeLog().includes('waiting for abort') && asked() > before);
      setPiReadDeadlineForTests(100);
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_late_state' })).toEqual({ accepted: false });
      expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all('pi_late_state')).toEqual([]);
      const ended = client.next('turn.finished', done => done.id === turn.id, 20_000);
      await client.call('turns.stop', { threadId });
      await ended;
    } finally {
      setPiReadDeadlineForTests(null);
    }
  }, 20_000);

  test('images reach a pair that gained them after the warm process started through a new process, and wait while a run holds the old one', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'gained', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    // A run cannot change its process: the image waits for the next turn.
    const held = await client.call('turns.start', { threadId, prompt: '[slow] Read this' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(await client.call('turns.steer', { threadId, turnId: held.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_gained_steer' })).toEqual({ accepted: false });
    const ended = client.next('turn.finished', turn => turn.id === held.id, 20_000);
    await client.call('turns.stop', { threadId });
    await ended;
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    expect(await finished).toMatchObject({ status: 'done', error: null });
    const launched = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    expect(launched[1]).toContain('model=fake-b/plain provider=fake-b');
    expect(fakeLog()).toContain('image image/png');
  });

  test.each(['path', 'file URL'] as const)('images reach warm pi after models.json changes, with its agent dir given as a %s', async (kind) => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const agentDir = join(harness!.dataDir, 'pi agent');
    process.env['PI_CODING_AGENT_DIR'] = kind === 'file URL' ? pathToFileURL(agentDir).href : agentDir;
    mkdirSync(agentDir, { recursive: true });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'edited', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
    writeFileSync(join(agentDir, 'models.json'), '{}');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    expect(await finished).toMatchObject({ status: 'done', error: null });
    const launched = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    // The list read under the old file may name a pair pi no longer has: the new process gets the text to resolve.
    expect(launched[0]).toContain('model=fake-b/plain provider=fake-b ');
    expect(launched[1]).toContain('model=fake-b/plain provider= ');
    expect(fakeLog()).toContain('image image/png');
  });

  test('a prepared image turn drops its captured catalog when warm pi has to reopen', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const agentDir = join(harness!.dataDir, 'pi-agent');
    process.env['PI_CODING_AGENT_DIR'] = agentDir;
    mkdirSync(agentDir, { recursive: true });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'taken', model: 'fake-a/smart' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    // The turn has captured the old list when the file changes, before the driver reopens the process.
    const readCatalog = selection.piCatalogOf;
    const catalog = spyOn(selection, 'piCatalogOf').mockImplementationOnce((...args) => {
      const captured = readCatalog(...args);
      writeFileSync(join(agentDir, 'models.json'), '{}');
      return captured;
    });
    try {
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
      expect(await finished).toMatchObject({ status: 'done', error: null });
    } finally { catalog.mockRestore(); }
    const launched = argvLines().filter(line => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    expect(launched[0]).toContain('model=fake-a/smart provider=fake-a ');
    expect(launched[1]).toContain('model=fake-a/smart provider= ');
  });

  test('an image admitted on a list a later attempt no longer runs fails that attempt instead of reaching a text-only pi', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    // The list an attempt is given (a retry's, after a refresh) keeps `base` on `fake-a/team`, which reads no images,
    // while admission read the one where `fake-a/team/base` is `team/base` on `fake-a`, which does.
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const given = selection.piCatalogOf(harness!.core, harness!.core.providers.require('pi-fake'), accountId);
    process.env['PI_FAKE_NO_TEAM'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    delete process.env['PI_FAKE_NO_TEAM'];
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'attempt', model: 'fake-a/team/base' });
    await client.call('threads.subscribe', { threadId });
    const catalog = spyOn(selection, 'piCatalogOf').mockImplementation(() => given);
    try {
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
      expect(await finished).toMatchObject({ status: 'error', error: expect.stringContaining('Fake Base takes no images') });
    } finally {
      catalog.mockRestore();
    }
    expect(argvLines().find(line => line.includes('provider=fake-a/team '))).toBeDefined();
    expect(fakeLog()).not.toContain('image image/png');
  });

  test.each([
    ['get_available_models', 'fake-a/quick'],
    // pi answers `set_model` once its `model_select` hooks ran.
    ['set_model', 'fake-a/quick'],
  ])('a warm switch whose %s pi never answers takes no steer, fails the turn and drops the process', async (command, model) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const silent = join(tmpdir(), `pi-silent-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    setPiReadDeadlineForTests(1_000);
    setPiStopDeadlineForTests(1_000);
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'silent', model: 'fake-a/smart' });
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'first');
      writeFileSync(silent, command);
      await client.call('threads.update', { threadId, model });
      const finished = client.next('turn.finished', done => done.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: 'second' });
      // pi has no run yet: a steer now would open one of its own beside the prompt.
      await waitFor(() => fakeLog().includes(`${command} unanswered`));
      expect(await client.call('turns.steer', { threadId, turnId: started.id, prompt: 'Also this', clientRequestId: `pi_switch_${command}` })).toEqual({ accepted: false });
      expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all(`pi_switch_${command}`)).toEqual([]);
      expect(await finished).toMatchObject({ status: 'error', error: expect.stringContaining('timed out') });
      expect(fakeLog()).not.toContain('steer without a run');
      // The process went with the turn: the next one starts a new pi.
      rmSync(silent, { force: true });
      const launched = argvLines().filter(line => !line.includes('sessionId= ')).length;
      await runTurn(client, threadId, 'third');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(launched + 1);
    } finally {
      setPiReadDeadlineForTests(null);
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 20_000);

  test('a warm process pi launched on the text keeps its level when a probe names the pair it already runs', async () => {
    process.env['PI_FAKE_CURRENT'] = 'smart';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'unprobed', model: 'fake-a/smart' });
    await client.call('threads.subscribe', { threadId });
    forgetProbes({ providerId: 'pi-fake', accountId });
    forgetSavedCatalog(harness!.core, accountId);
    const turnProcesses = () => argvLines().filter((line) => !line.includes('sessionId= '));
    await runTurn(client, threadId, 'first');
    expect(turnProcesses()[0]).toContain('model=fake-a/smart provider= thinking=');
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    await runTurn(client, threadId, 'second');
    expect(turnProcesses()).toHaveLength(1);
    expect(fakeLog()).not.toContain('model fake-a smart\n');
  });

  test('core shutdown during a turn pi never settles ends it before the journal closes', async () => {
    const { client, threadId } = await startThread();
    const finished: { status: string; error: string | null }[] = [];
    const logs: string[] = [];
    harness!.core.bus.onAny((name, payload) => {
      if (name === 'core.log') logs.push((payload as RpcEvents['core.log']).message);
      if (name !== 'turn.finished') return;
      const turn = payload as RpcEvents['turn.finished'];
      if (turn.threadId === threadId) finished.push({ status: turn.status, error: turn.error });
    });
    const uncaught: string[] = [];
    const onUncaught = (error: unknown): void => {
      uncaught.push(error instanceof Error ? error.message : String(error));
    };
    process.on('uncaughtException', onUncaught);
    process.on('unhandledRejection', onUncaught);
    try {
      await client.call('turns.start', { threadId, prompt: '[deaf]' });
      await waitFor(() => fakeLog().includes('waiting forever'));
      // Nothing may write to the closed journal once the child's close lands.
      await stopCore();
      await new Promise((resolve) => setTimeout(resolve, 500));
    } finally {
      process.off('uncaughtException', onUncaught);
      process.off('unhandledRejection', onUncaught);
    }
    // The drain stops the turn, pi ignores the abort, and the driver shutdown
    // ends it stopped while the bus and the journal are still open.
    expect(finished).toEqual([{ status: 'stopped', error: null }]);
    expect(uncaught).toEqual([]);
    expect(logs.filter((line) => /closed database|database is closed/i.test(line))).toEqual([]);
  }, 20000);

  test('core shutdown before the stop deadline keeps a stopped pi turn stopped', async () => {
    const { client, threadId } = await startThread();
    const statuses: string[] = [];
    harness!.core.bus.onAny((name, payload) => {
      if (name !== 'turn.finished') return;
      const turn = payload as RpcEvents['turn.finished'];
      if (turn.threadId === threadId) statuses.push(turn.status);
    });
    await client.call('turns.start', { threadId, prompt: '[deaf]' });
    await waitFor(() => fakeLog().includes('waiting forever'));
    await client.call('turns.stop', { threadId });
    await waitFor(() => fakeLog().includes('abort ignored'));
    // The 15 s stop deadline has not run: the shutdown is what closes pi.
    await stopCore();
    expect(statuses).toEqual(['stopped']);
  }, 20000);

  test.each([
    { source: 'explicit profile', profile: true, silent: false, level: 'high' },
    { source: 'state after all hooks', profile: false, silent: false, level: 'low' },
    { source: 'exact pair report on timeout', profile: false, silent: true, level: 'medium' },
  ])('a launch pi resolved to another case switches to the catalog\'s pair with effort from $source', async ({ profile, silent, level }) => {
    process.env['PI_FAKE_CASE'] = '1';
    if (!silent) process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'low';
    try {
      const client = await startCore();
      const { projectId, accountId } = await piAccount(client);
      if (profile) {
        // Pi reads the first `--thinking` as prompt text and warns about the invalid value after `high`.
        const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
        const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
        for (const entry of Object.values(descriptor.profiles)) entry.launch.args.push('--append-system-prompt', '--thinking', '--thinking', 'high', '--thinking', 'typo');
        writeFileSync(descriptorFile, JSON.stringify(descriptor));
        expect((await client.call('providers.reload', {})).rejected).toEqual([]);
      }
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      if (silent) {
        process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
        // Long enough for the reads pi answers on a loaded runner, the title process's included; the silent one still runs out.
        setPiReadDeadlineForTests(1_000);
      }
      const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'fake-b/plain' });
      expect((await client.call('threads.get', { threadId })).effort).toBeNull();
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'hello');
      await settle(() => harness!.core.threads.require(threadId).titleSource === 'agent');
      // pi started on `fake-b/Plain`, which reads images; the thread and image admission are on `fake-b/plain`. The
      // title, a process of its own, goes to the same pair at its own effort.
      const prompts = fakeLog().split('\n').filter(line => line.startsWith('prompt on '));
      expect(fakeLog()).toContain(`model fake-b plain\n${silent ? '' : 'later hook effort low\n'}get_state\n`);
      if (silent) expect(fakeLog()).toContain('get_state\nmodel state unanswered\n');
      expect(prompts).toEqual([`prompt on fake-b/plain ${level}`, 'prompt on fake-b/plain low one-shot']);
    } finally {
      delete process.env['PI_FAKE_CASE'];
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
  }, 20_000);

  test.each([
    { source: 'persisted effort', prior: 'high', startup: false, later: false, expected: 'medium' },
    { source: 'model hook after persisted effort', prior: 'high', startup: false, later: true, expected: 'low' },
    { source: 'startup hook', prior: null, startup: true, later: false, expected: 'high' },
    { source: 'startup hook reselecting the stored effort', prior: 'high', startup: true, later: false, expected: 'high' },
    { source: 'profile effort', prior: 'high', startup: true, later: false, expected: 'low', profile: true },
  ])('a case correction on cold resume distinguishes $source', async ({ prior, startup, later, expected, profile }) => {
    process.env['PI_FAKE_CASE'] = 'reasoning';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_PERSIST_EFFORT'] = '1';
    try {
      const client = await startCore({ warmProcessMinutes: 0 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id: threadId } = await client.call('threads.create', { projectId, accountId, providerId: 'pi-fake', title: 'Case', model: 'fake-b/plain', effort: prior });
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'First');
      const path = piSessionFile(threadId);
      const original = readFileSync(path, 'utf8');
      expect(original).toContain(`"thinkingLevel":"${prior ?? 'medium'}"`);
      const priorLog = fakeLog().length;
      if (startup) process.env['PI_FAKE_STARTUP_EFFORT'] = 'high';
      if (later) process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'low';
      if (profile) {
        const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
        const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
        for (const entry of Object.values(descriptor.profiles)) entry.launch.args.push('--thinking', 'low', '-e', 'first.mjs', '--extension', 'second.mjs');
        writeFileSync(descriptorFile, JSON.stringify(descriptor));
        expect((await client.call('providers.reload', {})).rejected).toEqual([]);
      }
      await client.call('threads.update', { threadId, effort: null });
      await runTurn(client, threadId, 'Resumed');
      const resumedLog = fakeLog().slice(priorLog);
      expect(resumedLog).toContain(`prompt on fake-b/plain ${expected}`);
      if (profile) {
        expect(resumedLog).not.toContain('startup native effort');
        expect(resumedLog).toMatch(/extension .*pi-effort-default\.mjs\nextension first\.mjs\nextension second\.mjs\n/);
      }
      else {
        const hookLog = startup ? 'startup hook effort high\n' : '';
        expect(resumedLog).toContain(`startup native effort medium\n${hookLog}get_commands\nget_state\n`);
        expect(resumedLog).not.toContain('set_thinking_level');
      }
      expect(piSessionFile(threadId)).toBe(path);
      expect(readFileSync(path, 'utf8').startsWith(original)).toBe(true);
    } finally {
      delete process.env['PI_FAKE_CASE'];
    }
  });

  test.each([
    { source: 'thinking suffix', model: 'fake-a/smart:high ', expectedModel: 'smart', expected: 'low' },
    { source: 'literal model id', model: 'fake-a/smart:high ', literal: true, expectedModel: 'smart:high', expected: 'medium' },
    { source: 'partial match', model: 'fake-a/smart:high ', partial: true, expectedModel: 'smart:high-preview', expected: 'medium' },
    { source: 'suffix on a literal id', model: 'smart:high:high ', literal: true, flags: ['--provider', 'fake-a'], expectedModel: 'smart:high', expected: 'low' },
    { source: 'explicit --thinking', model: 'fake-a/smart:high ', flags: ['--thinking', 'minimal'], expectedModel: 'smart', expected: 'minimal' },
  ])("a cold resume follows Pi's $source when the profile model has trailing space", async ({ model, literal, partial, flags, expectedModel, expected }) => {
    process.env['PI_FAKE_PERSIST_EFFORT'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-a/smart', 'high');
    await runTurn(client, threadId, 'First');
    const path = piSessionFile(threadId);
    expect(readFileSync(path, 'utf8')).toContain('"thinkingLevel":"high"');

    if (literal) process.env['PI_FAKE_LITERAL'] = '1';
    if (partial) process.env['PI_FAKE_PARTIAL_SUFFIX'] = '1';
    process.env['PI_FAKE_STARTUP_EFFORT_FROM'] = 'high';
    process.env['PI_FAKE_STARTUP_EFFORT'] = 'low';
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
    for (const entry of Object.values(descriptor.profiles)) entry.launch.args.push('--model', model, ...(flags ?? []));
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('threads.update', { threadId, model: 'default', effort: null });
    await runTurn(client, threadId, '[read-effort] Resumed');

    expect(argvLines().filter(line => !line.includes('sessionId= ')).at(-1)).toContain(`model=${model} provider=`);
    expect(piSessionFile(threadId)).toBe(path);
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${expected}`]);
    expect(fakeLog().match(/^prompt on .*$/gm)).toEqual([`prompt on fake-a/${expectedModel} ${expected}`]);
  });

  test('a process reopened for a pair that gained images lands on the catalog\'s case of the id', async () => {
    process.env['PI_FAKE_CASE'] = '1';
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'case', model: 'fake-b/plain' });
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'first');
      process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
      await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
      expect(await finished).toMatchObject({ status: 'done', error: null });
      // The new process also started on `fake-b/Plain`, which reads images too: the picture goes to `fake-b/plain`.
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(2);
      expect(fakeLog().split('\n').filter(line => line.startsWith('prompt on ') && !line.endsWith(' one-shot'))).toEqual(['prompt on fake-b/plain medium', 'prompt on fake-b/plain medium']);
    } finally {
      delete process.env['PI_FAKE_CASE'];
      delete process.env['PI_FAKE_PLAIN_IMAGES'];
    }
  }, 20_000);

  test('a launch on another case of an id pi no longer lists fails the turn and asks a side question on pi\'s own model', async () => {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'gone', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    // A `models.json` edited since the probe: pi lists `fake-b/Plain` alone, and `--model fake-b/plain` starts on it.
    process.env['PI_FAKE_CASE'] = 'only';
    try {
      const shots = () => fakeLog().split('\n').filter(line => line.startsWith('one-shot [')).map(line => JSON.parse(line.slice('one-shot '.length)) as string[]);
      const before = shots().length;
      const answered = client.next('thread.btw', event => event.requestId === 'side_gone');
      await client.call('threads.btw', { threadId, question: 'What did we add?', requestId: 'side_gone' });
      expect((await answered).error).toBeNull();
      // The side question goes again without the model, as for one pi refuses at startup.
      expect(shots().slice(before).map(args => args.includes('--model'))).toEqual([true, false]);
      expect(fakeLog()).not.toContain('prompt on fake-b/Plain');
      const { finished } = await startTurn(client, threadId, 'second', 20000);
      expect((await finished).error).toContain('pi started on fake-b/Plain and does not list fake-b/plain: its models changed');
      expect(fakeLog()).not.toContain('prompt on fake-b/Plain');
    } finally {
      delete process.env['PI_FAKE_CASE'];
    }
  });

  // A profile pinning the provider with another of its models leaves pi's own model to that one, which answers a side
  // question; one pinning the model itself starts pi on the same custom model again, which never gets the question.
  test.each([
    { pin: ['--provider', 'fake-b', '--model', 'fake-b/spare'], side: null },
    { pin: ['--model', 'fake-b/plain'], side: 'pi does not list fake-b/plain' },
  ])('a launch on an id pi no longer lists, which pi runs as a custom model of that id, fails the turn (profile $pin)', async ({ pin, side }) => {
    process.env['PI_FAKE_SPARE'] = '1';
    try {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
    for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push(...pin);
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'gone', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    // A `models.json` edited since the probe: pi reports `fake-b/plain` as the model it runs, with other capabilities.
    process.env['PI_FAKE_GONE'] = 'fake-b/plain';
      const shots = () => fakeLog().split('\n').filter(line => line.startsWith('one-shot [')).map(line => JSON.parse(line.slice('one-shot '.length)) as string[]);
      const before = shots().length;
      const answered = client.next('thread.btw', event => event.requestId === 'side_custom');
      await client.call('threads.btw', { threadId, question: 'What did we add?', requestId: 'side_custom' });
      const error = (await answered).error;
      if (side === null) expect(error).toBeNull();
      else expect(error).toContain(side);
      // The fallback keeps the profile's own `--model`.
      expect(shots().slice(before).map(args => args.includes('--model'))).toEqual([true, true]);
      if (side === null) expect(fakeLog()).toContain('prompt on fake-b/spare medium one-shot');
      const { finished } = await startTurn(client, threadId, 'hello', 20000);
      expect((await finished).error).toContain('pi does not list fake-b/plain: its models changed or its provider is no longer signed in; refresh the models list');
      expect(fakeLog()).not.toContain('prompt on fake-b/plain');
    } finally {
      delete process.env['PI_FAKE_GONE'];
      delete process.env['PI_FAKE_SPARE'];
    }
  });

  async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
  }
});
