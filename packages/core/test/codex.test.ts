import { accountLoginRevision } from '../src/account-login-revision.ts';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import { LIMIT_SWITCH_NO_QUOTA, type MessagePart, type QuotaReading, type RpcEvents } from '@boite/contracts';
import { Core } from '../src/core.ts';
import { getDriver } from '../src/drivers/index.ts';
import { readCodexQuota } from '../src/drivers/codex.ts';
import { codexQuotaDetails, codexQuotaReading } from '../src/quota-details.ts';
import { consumeCodexReset } from '../src/drivers/codex/models.ts';
import { CodexRateLimits } from '../src/drivers/codex/rate-limits.ts';
import { SpentWindows } from '../src/drivers/codex/availability.ts';
import { CodexTurn } from '../src/drivers/codex/turn.ts';
import { CodexUsageReports } from '../src/drivers/codex/usage-report.ts';
import type { TurnContext } from '../src/drivers/types.ts';
import type { CodexRpc } from '../src/drivers/codex/rpc.ts';
import { holdAccountTurns, recordReadings, startTurn, waitFor } from './harness.ts';
import { CONFIG_READ } from '../src/drivers/codex/config.ts';
import { CAPACITY_RETRY } from '../src/threads/turn-attempts.ts';
import { LIMIT_RESUME } from '../src/threads/limit-resume.ts';
import { thrown } from './settle.ts';
import { harness, holdLateUsage, holdUsageDrain, startCore, startThread, fakeLog, codexAccount, codexThread, keepTitle, countLines, runTurn, closeCodexCore } from './codex-fixture.ts';

const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';

afterEach(closeCodexCore);

// Quotas, limits, starts, compaction and configuration; what a turn does is in codex-turns.test.ts.
describe('codex driver', () => {
  test('a reset selects the earliest available Codex credit and uses the supplied retry key without starting a turn', async () => {
    const credit = { status: 'available', resetType: 'codexRateLimits' };
    process.env['CODEX_FAKE_RESET_CREDITS'] = JSON.stringify({ availableCount: 3, credits: [
      { ...credit, id: 'later', expiresAt: 2000000000 },
      { ...credit, id: 'unending', expiresAt: null },
      { ...credit, id: 'soon', expiresAt: 1900000000 },
      { ...credit, id: 'expired', expiresAt: 1 },
      { ...credit, id: 'already-used', status: 'redeemed', expiresAt: 1800000000 },
      { ...credit, id: 'other-purpose', resetType: 'unknown', expiresAt: 1800000000 },
    ] });
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota-reset:${accountId}`;
    let selected: string | undefined;
    const outcome = await consumeCodexReset({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined }, 'fixture-retry-key', { remember: id => { selected = id; } });
    await core.procs.stopAndWait(threadId);
    expect(outcome).toBe('reset');
    expect(selected).toBe('soon');
    expect(fakeLog().trim().split('\n')).toEqual(['initialize', 'initialized', 'account/rateLimits/read {}',
      'account/rateLimitResetCredit/consume {"idempotencyKey":"fixture-retry-key","creditId":"soon"}']);
  });
  test.each([
    { credits: null },
    { credits: [{ id: 'partial', status: 'available', resetType: 'codexRateLimits', expiresAt: 1900000000 }] },
  ])('a Codex reset refuses missing or partial details before consuming a credit (%j)', async ({ credits }) => {
    process.env['CODEX_FAKE_RESET_CREDITS'] = JSON.stringify({ availableCount: 2, credits });
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota-reset:${accountId}`;
    let selected = false;
    expect(await thrown(consumeCodexReset({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined }, 'fixture-retry-key', { remember: () => { selected = true; } })))
      .toThrow('reset details');
    await core.procs.stopAndWait(threadId);
    expect(selected).toBe(false);
    expect(fakeLog().trim().split('\n')).toEqual(['initialize', 'initialized', 'account/rateLimits/read {}']);
  });
  test('a Codex retry sends its pinned credit even when the provider no longer lists it', async () => {
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota-reset:${accountId}`;
    const consume = () => consumeCodexReset({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined }, 'fixture-retry-key', { creditId: 'soon', remember: () => { throw new Error('must reuse the pinned credit'); } });
    process.env['CODEX_FAKE_RESET_ERROR'] = 'private-credit-id and fixture-token in a provider error';
    expect(await thrown(consume())).toThrow('Codex could not confirm the reset');
    await core.procs.stopAndWait(threadId);
    delete process.env['CODEX_FAKE_RESET_ERROR'];
    const outcome = await consume();
    await core.procs.stopAndWait(threadId);
    expect(outcome).toBe('reset');
    expect(fakeLog().trim().split('\n')).toEqual(['initialize', 'initialized',
      'account/rateLimitResetCredit/consume {"idempotencyKey":"fixture-retry-key","creditId":"soon"}',
      'initialize', 'initialized',
      'account/rateLimitResetCredit/consume {"idempotencyKey":"fixture-retry-key","creditId":"soon"}']);
  });
  test('quota reads preserve reset counts and balances without starting a turn or redeeming credits', async () => {
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota:${accountId}`;
    const raw = await readCodexQuota({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined });
    await core.procs.stopAndWait(threadId);
    expect(codexQuotaDetails(raw)).toEqual({ resetCredits: { availableCount: 2, nextExpiresAt: null },
      credits: { kind: 'balance', enabled: null, remaining: 42.5, limit: null, unlimited: false } });
    const lines = fakeLog().trim().split('\n');
    expect(lines).toEqual(['initialize', 'initialized', 'account/rateLimits/read {}']);
  });
  test('a resume on Codex\'s own model checks the bucket of the model Codex is configured with, read without opening a thread', async () => {
    const client = await startCore();
    const { dataDir, projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const created = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'default route', model: 'default' });
    const thread = core.threads.require(created.id);
    // The gateway's address in the account's environment: Codex runs its turns, so reads its model, under the gateway's provider.
    for (const profile of Object.values(core.providers.require('codex-fake').profiles)) if (profile) profile.env = { ...profile.env, BOITE_SUBSCRIPTION_PROXY_URL: 'http://127.0.0.1:9/v1' };
    const resetsAt = Math.floor(Date.now() / 1000) + 3600;
    let sparkUsed = 100;
    // The shape codex-cli answers to account/rateLimits/read, with its Spark bucket (openai/codex#23150).
    const window = (usedPercent: number, windowDurationMins: number, at: number) => ({ usedPercent, windowDurationMins, resetsAt: at });
    // The fake provider has no quota reader of its own: the account answers this reading, ready and fresh.
    spyOn(core.quotas, 'readCurrent').mockImplementation(async id => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: { limitId: 'codex', limitName: null, primary: window(25, 300, resetsAt), secondary: window(9, 10080, resetsAt), credits: null, planType: 'pro' },
        rateLimitsByLimitId: {
          codex: { limitId: 'codex', limitName: null, primary: window(25, 300, resetsAt), secondary: window(9, 10080, resetsAt), credits: null, planType: 'pro' },
          codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(sparkUsed, 300, resetsAt), secondary: window(0, 10080, resetsAt), credits: null, planType: 'pro' },
        },
      }),
    }));
    const quotas = core.threads.limitResumes;
    const reads = () => fakeLog().split('\n').filter(line => line.startsWith('config/read')).length;
    // Codex runs Spark from its config.toml: its spent bucket decides, not the general one with room.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
    expect(await quotas.hasQuota(thread)).toBe(false);
    expect(await quotas.hasQuota({ ...thread, model: null })).toBe(false);
    expect(fakeLog()).toContain(`config/read cwd=${dataDir} noPlugins=false provider=boite_subscription_proxy`);
    expect(fakeLog()).not.toMatch(/thread\/start|turn\/start/);
    // A profile in force names the model over the top-level key.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex', profile: 'quick', profiles: { quick: { model: 'gpt-5.3-codex-spark' } } });
    expect(await quotas.hasQuota(thread)).toBe(false);
    sparkUsed = 20;
    expect(await quotas.hasQuota(thread)).toBe(true);
    sparkUsed = 100;
    // Configured on the general model, or on none (Codex's own default, as model/list flags it): the general room stands.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
    expect(await quotas.hasQuota(thread)).toBe(true);
    process.env['CODEX_FAKE_CONFIG'] = '{}';
    expect(await quotas.hasQuota(thread)).toBe(true);
    // A Codex that cannot say which model it runs claims no room for it.
    process.env['CODEX_FAKE_CONFIG_READ_ERROR'] = '1';
    expect(await quotas.hasQuota(thread)).toBe(false);
    delete process.env['CODEX_FAKE_CONFIG_READ_ERROR'];
    // An explicit model needs no read: its own route decides.
    const before = reads();
    expect(await quotas.hasQuota({ ...thread, model: 'gpt-5.3-codex-spark' })).toBe(false);
    expect(await quotas.hasQuota({ ...thread, model: 'gpt-5.3-codex' })).toBe(true);
    expect(reads()).toBe(before);
  });
  // A model the descriptor knows takes no image refuses the request's own image before the receipt, as a direct start on it would.
  for (const image of [false, true]) test(`a resume on Codex's own model runs the model its quota check confirmed, on a saved thread that ran Spark, the selection kept${image ? ', and refuses images that model does not take' : ''}`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    if (image) provider.models.push({ id: 'gpt-5.3-codex', name: 'GPT-5.3-Codex', images: false });
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId: spare.id, title: 'own model', model: 'default' });
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const resetsAt = Math.floor(Date.now() / 1000) + 3600;
    const window = (usedPercent: number) => ({ usedPercent, windowDurationMins: 300, resetsAt });
    // The general bucket has room, Spark's is spent.
    spyOn(core.quotas, 'readCurrent').mockImplementation(async id => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: { limitId: 'codex', limitName: null, primary: window(25), secondary: null, credits: null, planType: 'pro' },
        rateLimitsByLimitId: {
          codex: { limitId: 'codex', limitName: null, primary: window(25), secondary: null, credits: null, planType: 'pro' },
          codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(100), secondary: null, credits: null, planType: 'pro' },
        },
      }),
    }));
    // The spare account's session ran Spark, from Codex's config at the time.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
    expect((await (await startTurn(client, threadId, 'Draft the plan')).finished).status).toBe('done');
    await client.call('threads.update', { threadId, accountId, model: 'default' });
    const limited = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Go on [usage-limited]', attachments: image ? [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] : [] });
    const failed = await limited;
    expect(failed.status).toBe('error');
    await waitFor(() => core.threads.list({}).find(thread => thread.id === threadId)?.retry !== undefined);
    // Codex is configured on the general model now: the resume on the spare account's saved session checks and runs it.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
    const starts = () => fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
    await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
    if (image) {
      await waitFor(() => core.threads.resumes.entry(threadId)?.recovery?.detail?.includes('GPT-5.3-Codex') === true, 10_000);
      expect(core.journal.turnRequest(threadId, `limit-resume_${failed.id}`)).toBeNull();
      expect(starts()).toHaveLength(2);
      expect(core.threads.require(threadId).model).toBe('default');
      return;
    }
    await waitFor(() => starts().length === 3, 10_000);
    expect(fakeLog()).toContain(`thread/resume ${core.threads.require(threadId).sessionId}`);
    expect(starts()[2]).toStartWith('turn/start model=gpt-5.3-codex ');
    expect(core.threads.require(threadId).model).toBe('default');
  });
  // The confirmed model runs the turn; the thread, a mochi's policy and the plans that guard it keep the selected alias.
  for (const mochi of [false, true]) test(`a resume on the model Codex's quota check confirmed keeps the selected own model${mochi ? ' on a mochi allowed only its own model' : ''}: no divider, and a second limit resumes on that model at its reset`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    let threadId: string;
    if (mochi) {
      const selection = { providerId: 'codex-fake', accountId: spare.id, model: 'default', effort: null, permissionMode: 'default' as const };
      const agent = await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', status: 'active', selection } });
      await client.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: {
        defaultRoute: selection,
        allowedRoutes: [{ ...selection, id: 'spare', name: 'Spare' }, { ...selection, accountId, id: 'main', name: 'Main' }],
        subagents: { enabled: true, paused: false, profiles: [] }, autoMemory: false, dailyBudgetUsd: null,
      } });
      threadId = core.workforce.sessionOf(agent.id)!.threadId;
      // Its introduction goes first.
      await waitFor(() => core.journal.listTurns(threadId).some(turn => turn.status === 'done') && !core.threads.isBusy(threadId), 15_000);
    } else {
      threadId = (await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId: spare.id, title: 'own model', model: 'default' })).id;
    }
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const starts = () => fakeLog().split('\n').filter(line => line.startsWith('turn/start ')).slice(base);
    const base = fakeLog().split('\n').filter(line => line.startsWith('turn/start ')).length;
    // Counted from the first reading that finds Spark spent: a reset already past by then would leave no plan to wait for.
    let soon = 0;
    const later = Math.floor(Date.now() / 1000) + 3600;
    // Spark has room until its one turn spends it; the general bucket always has room.
    const sparkSpent = () => fakeLog().includes('limited model gpt-5.3-codex-spark\n');
    const window = (usedPercent: number, resetsAt: number) => ({ usedPercent, windowDurationMins: 300, resetsAt });
    spyOn(core.quotas, 'readAccount').mockImplementation(async id => {
      if (sparkSpent()) soon ||= Math.ceil(Date.now() / 1000) + 4;
      const spark = soon ? window(100, soon) : window(20, later);
      return {
        accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
        status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
          rateLimits: { limitId: 'codex', limitName: null, primary: window(25, later), secondary: null, credits: null, planType: 'pro' },
          rateLimitsByLimitId: {
            codex: { limitId: 'codex', limitName: null, primary: window(25, later), secondary: null, credits: null, planType: 'pro' },
            codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: spark, secondary: null, credits: null, planType: 'pro' },
          },
        }),
      };
    });
    const { marginMs } = LIMIT_RESUME;
    LIMIT_RESUME.marginMs = 0;
    try {
      process.env['CODEX_FAKE_LIMITED_MODEL'] = 'gpt-5.3-codex-spark';
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
      expect((await (await startTurn(client, threadId, 'Draft the plan')).finished).status).toBe('done');
      await client.call('threads.update', { threadId, accountId, model: 'default' });
      const limited = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Go on [usage-limited-once]' });
      const failed = await limited;
      expect(failed.status).toBe('error');
      await waitFor(() => core.threads.list({}).find(thread => thread.id === threadId)?.retry !== undefined);
      // Back on the spare account, Codex is configured on Spark, which has room: the resume runs it, and fails on it.
      await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
      await waitFor(() => core.journal.listTurns(threadId).at(-1)?.execution?.operation === 'resume' && core.journal.listTurns(threadId).at(-1)?.status === 'error', 10_000);
      expect(core.journal.listTurns(threadId).at(-1)?.error ?? '').not.toContain('withdrawn');
      await waitFor(() => starts().length === 3, 5_000);
      expect(starts()[2]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      const resumed = core.journal.listTurns(threadId).at(-1)!;
      expect(resumed.execution?.operation).toBe('resume');
      expect(resumed.switched?.to.model).toBe('default');
      // Its reset is Spark's: the plan resumes then, on the model it waited for.
      await waitFor(() => core.threads.resumes.entry(threadId)?.plan?.turnId === resumed.id, 10_000);
      expect(core.threads.resumes.entry(threadId)?.plan?.at).toBe(soon * 1000);
      await waitFor(() => starts().length === 4 && core.journal.listTurns(threadId).at(-1)?.status === 'done', 15_000);
      expect(starts()[3]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      expect(core.journal.turnRequest(threadId, `limit-resume_${resumed.id}`)).not.toBeNull();
      // The next turn of the user's runs on the selection the transcript last stated.
      const { finished } = await startTurn(client, threadId, 'And now?');
      const next = await finished;
      expect(next.status).toBe('done');
      expect(core.journal.getTurn(next.id)?.switched).toBeUndefined();
      expect(core.journal.listTurns(threadId).filter(turn => turn.switched !== undefined).map(turn => turn.switched?.to.model)).toEqual(['default', 'default']);
      expect(core.threads.require(threadId).model).toBe('default');
    } finally {
      LIMIT_RESUME.marginMs = marginMs;
    }
  }, 40_000);
  test('a queued quota resume rechecks the pinned Codex model after the account reconnects', async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'own model', model: 'default' });
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const later = Math.floor(Date.now() / 1000) + 3600;
    const window = (usedPercent: number) => ({ usedPercent, windowDurationMins: 300, resetsAt: later });
    const general = { limitId: 'codex', limitName: null, primary: window(100), secondary: null, credits: null, planType: 'pro' };
    const spark = { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(20), secondary: null, credits: null, planType: 'pro' };
    const reads = spyOn(core.quotas, 'readAccount').mockImplementation(async id => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: general, rateLimitsByLimitId: { codex: general, codex_bengalfox: spark },
      }),
    }));
    const release = holdAccountTurns(harness!, spare.id);
    try {
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
      const failed = await (await startTurn(client, threadId, 'Review [usage-limited-once]')).finished;
      expect(failed.status).toBe('error');
      await waitFor(() => core.threads.resumes.planned(threadId));
      await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
      const receipt = () => core.journal.turnRequest(threadId, `limit-resume_${failed.id}`);
      await waitFor(() => receipt() !== null);
      const id = receipt()!.turn_id;
      expect(core.journal.getTurn(id)).toMatchObject({
        status: 'queued', execution: { accountId: spare.id, effectiveModel: 'gpt-5.3-codex-spark' },
      });

      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
      const login = core.accounts.require(spare.id);
      core.journal.putAccount(login);
      core.bus.emit('accounts.updated', login);
      const finished = client.next('turn.finished', turn => turn.id === id);
      release();

      expect(await finished).toMatchObject({
        status: 'done', execution: { accountId: spare.id, effectiveModel: 'gpt-5.3-codex-spark' },
      });
      const starts = fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
      expect(starts).toHaveLength(2);
      expect(starts[1]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      expect(reads.mock.calls.filter(([account]) => account === spare.id)).toHaveLength(2);
      expect(receipt()?.turn_id).toBe(id);
      expect(core.journal.listTurns(threadId).map(turn => turn.id)).toEqual([failed.id, id]);
    } finally {
      release();
      reads.mockRestore();
    }
  }, 10_000);
  // A restart cuts the resume that runs the model the quota check confirmed: on that selection the handoff runs it again,
  // on another one it runs what that selection's own check confirms, or nothing without room.
  for (const target of ['the same selection', 'another account with room', 'another account without room'] as const) test(`a restart handoff of a quota resume on Codex's own model, cut on a saved session, runs the model confirmed for ${target}`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId: spare.id, title: 'own model', model: 'default' });
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const later = Math.floor(Date.now() / 1000) + 3600;
    const window = (usedPercent: number) => ({ usedPercent, windowDurationMins: 300, resetsAt: later });
    // Spark has room; the general bucket has room unless `general` says it is spent.
    const reading = (general: number) => async (id: string) => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready' as const, checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: { limitId: 'codex', limitName: null, primary: window(general), secondary: null, credits: null, planType: 'pro' },
        rateLimitsByLimitId: {
          codex: { limitId: 'codex', limitName: null, primary: window(general), secondary: null, credits: null, planType: 'pro' },
          codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(20), secondary: null, credits: null, planType: 'pro' },
        },
      }),
    });
    spyOn(core.quotas, 'readAccount').mockImplementation(reading(25));
    const starts = () => fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
    let next: Core | undefined;
    try {
      // The spare account's saved session, from Codex configured on Spark.
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
      expect((await (await startTurn(client, threadId, 'Draft the plan')).finished).status).toBe('done');
      await client.call('threads.update', { threadId, accountId, model: 'default' });
      const limited = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Go on [usage-limited-once] [slow]' });
      expect((await limited).status).toBe('error');
      await waitFor(() => core.threads.list({}).find(thread => thread.id === threadId)?.retry !== undefined);
      // Back on the spare account, the switch's check confirms Spark: the resume runs it until the restart cuts it.
      await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
      await waitFor(() => starts().length === 3 && fakeLog().split('\n').filter(line => line === 'waiting for interrupt').length === 1, 10_000);
      expect(starts()[2]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      const cut = core.journal.listTurns(threadId).at(-1)!;
      expect(cut.execution).toMatchObject({ operation: 'resume', model: 'default', effectiveModel: 'gpt-5.3-codex-spark' });
      await core.threads.handoff.begin(50);
      expect(core.journal.getTurn(cut.id)?.status).toBe('stopped');
      expect(core.threads.require(threadId).sessionId).not.toBeNull();
      if (target !== 'the same selection') await client.call('threads.update', { threadId, accountId, model: 'default' });
      client.close();
      await harness!.server.stop();
      await core.close();

      // Codex is configured on the general model by now.
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
      next = new Core({ dataDir: harness!.dataDir, token: harness!.token });
      const reads = spyOn(next.quotas, 'readAccount').mockImplementation(reading(target === 'another account without room' ? 100 : 25));
      next.threads.handoff.resume();
      if (target === 'another account without room') {
        const reopened = next;
        await waitFor(() => reads.mock.calls.length > 0 && reopened.threads.resumes.entry(threadId)?.recovery?.detail === LIMIT_SWITCH_NO_QUOTA, 10_000);
        expect(reopened.journal.turnRequest(threadId, `restart_${cut.id}`)).toBeNull();
        expect(starts()).toHaveLength(3);
        expect(reopened.journal.listTurns(threadId)).toHaveLength(3);
        return;
      }
      await waitFor(() => starts().length === 4, 10_000);
      const model = target === 'the same selection' ? 'gpt-5.3-codex-spark' : 'gpt-5.3-codex';
      expect(starts()[3]).toStartWith(`turn/start model=${model} `);
      const handed = next.journal.listTurns(threadId).at(-1)!;
      expect(handed.execution).toMatchObject({ operation: 'resume', model: 'default', effectiveModel: model });
      expect(next.journal.turnRequest(threadId, `restart_${cut.id}`)?.turn_id).toBe(handed.id);
      // The selection the transcript last stated is the one the turn keeps.
      if (target === 'the same selection') expect(handed.switched).toBeUndefined();
      // The receipt keeps it one turn.
      next.threads.handoff.resume();
      await Bun.sleep(50);
      expect(next.journal.listTurns(threadId)).toHaveLength(4);
      expect(reads.mock.calls.length > 0).toBe(target !== 'the same selection');
    } finally {
      if (next) {
        next.scheduler.stop(threadId);
        await next.close();
      }
    }
  }, 40_000);
  test('viewing prepares one session without a turn and reuses it with retention disabled', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await client.call('threads.focus', { threadId });
    await waitFor(() => fakeLog().includes('thread/start'));
    expect(countLines('initialize')).toBe(1);
    expect(fakeLog()).not.toContain('turn/start');
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    expect(harness!.core.journal.listMessages(threadId)).toHaveLength(0);
    for (const prompt of ['first', 'second']) {
      const { finished } = await startTurn(client, threadId, prompt);
      expect((await finished).status).toBe('done');
    }
    expect(countLines('initialize')).toBe(1);
    expect(harness!.core.procs.liveCount(threadId)).toBe(1);
    const other = await harness!.connect();
    await other.call('threads.focus', { threadId });
    await client.call('threads.focus', { threadId: null });
    const { finished } = await startTurn(other, threadId, 'another viewer');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(1);
    other.close();
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0, 35_000);
  }, 40_000);

  const predictions = (): number => fakeLog().split('\n').filter(line => line.startsWith('thread/prediction/request ')).length;

  test('a completed turn asks the composer prediction once and keeps it until the next message; a child or the setting off asks nothing', async () => {
    process.env['CODEX_FAKE_PREDICTION'] = 'completed';
    const { client, threadId } = await startThread();
    // The owner looks at the thread: its process stays for the prediction's answer.
    await client.call('threads.focus', { threadId });
    const events: RpcEvents['thread.suggestion'][] = [];
    harness!.core.bus.onCommitted((name, payload) => { if (name === 'thread.suggestion') events.push(payload as RpcEvents['thread.suggestion']); });
    const first = await startTurn(client, threadId, 'first');
    const turn = await first.finished;
    expect(turn.status).toBe('done');
    await waitFor(() => events.length === 1);
    expect(predictions()).toBe(1);
    expect(events[0]).toMatchObject({ threadId, suggestion: { turnId: turn.id, text: expect.stringMatching(/^next after codex-fake-turn-/) } });
    expect((await client.call('threads.get', { threadId })).suggestion).toMatchObject({ turnId: turn.id });
    // The owner sends the next message: the prediction no longer applies.
    const second = await startTurn(client, threadId, 'second');
    await waitFor(() => events.length >= 2);
    expect(events[1]).toEqual({ threadId, suggestion: null });
    await second.finished;
    await waitFor(() => predictions() === 2);

    // A delegated child is not a conversation the owner drives.
    const child = await codexThread(client);
    harness!.core.journal.putThread({ ...harness!.core.journal.getThread(child)!, parentThreadId: threadId });
    expect((await (await startTurn(client, child, 'child')).finished).status).toBe('done');
    // The child's result may wake the parent for a turn of its own: one request per finished parent turn, none for the child.
    const parentDone = (): number => harness!.core.journal.listTurns(threadId).filter(turn => turn.status === 'done').length;
    await waitFor(() => harness!.core.journal.getThread(threadId)?.status === 'idle' && predictions() === parentDone());
    await Bun.sleep(50);
    expect(predictions()).toBe(parentDone());
    const before = predictions();
    // Off: the next turn asks nothing either.
    await client.call('settings.set', { promptSuggestions: false });
    expect((await (await startTurn(client, threadId, 'third')).finished).status).toBe('done');
    await Bun.sleep(50);
    expect(predictions()).toBe(before);
  }, 30_000);

  test('a composer prediction the server refuses shows nothing, is asked once per session and logged once', async () => {
    delete process.env['CODEX_FAKE_PREDICTION'];
    const { client, threadId } = await startThread();
    await client.call('threads.focus', { threadId });
    for (const prompt of ['one', 'two']) expect((await (await startTurn(client, threadId, prompt)).finished).status).toBe('done');
    await Bun.sleep(50);
    expect(predictions()).toBe(1);
    expect((await client.call('threads.get', { threadId })).suggestion ?? null).toBeNull();
  }, 30_000);

  test('sending while preparation is opening waits for the same process', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_SLOW_START'] = '200';
    await client.call('threads.focus', { threadId });
    await waitFor(() => fakeLog().includes('thread/start'));
    const { finished } = await startTurn(client, threadId, 'during startup');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(1);
    expect(fakeLog().split('\n').filter(line => line.startsWith('turn/start'))).toHaveLength(1);
  });

  test('a viewed selection change replaces setup without creating a turn', async () => {
    const { client, threadId } = await startThread();
    await client.call('threads.focus', { threadId });
    await waitFor(() => fakeLog().includes('thread/start'));
    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    await waitFor(() => countLines('initialize') === 2);
    await waitFor(() => fakeLog().includes('sandbox=danger-full-access'));
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    const { finished } = await startTurn(client, threadId, 'new setup');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(2);
    await client.call('threads.archive', { threadId });
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
    await client.call('threads.focus', { threadId });
    expect(countLines('initialize')).toBe(2);
  });

  test('an unsuccessful preparation leaves a later prompt able to recover', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    process.env['CODEX_FAKE_INIT_ERROR'] = 'startup failed without a retryable SQLite error';
    const failed = client.next('core.log', entry => entry.message.includes('preparing the visible conversation failed'));
    await client.call('threads.focus', { threadId });
    await waitFor(() => countLines('initialize') === 1);
    await failed;
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    delete process.env['CODEX_FAKE_INIT_ERROR'];
    delete process.env['CODEX_FAKE_INIT_FAILURES'];
    const { finished } = await startTurn(client, threadId, 'recover');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(2);
  });

  test('an agent that exits before it answers initialize fails the turn with its exit code and last stderr line', async () => {
    const { client, threadId } = await startThread();
    const said = 'thread new: 1.8 GiB free on / under the 2.0 GiB reserve';
    process.env['CODEX_FAKE_INIT_EXIT'] = '125';
    process.env['CODEX_FAKE_INIT_ERROR'] = said;
    try {
      const { finished } = await startTurn(client, threadId, 'never answered', 20000);
      const turn = await finished;
      expect(turn.status).toBe('error');
      expect(turn.error).toBe(`the codex agent exited with code 125: ${said}`);
      expect(countLines('initialize')).toBe(1);
    } finally {
      delete process.env['CODEX_FAKE_INIT_EXIT'];
      delete process.env['CODEX_FAKE_INIT_ERROR'];
    }
  });

  test('archiving before lazy preparation starts cannot launch an abandoned process', async () => {
    const { client, threadId } = await startThread();
    const contexts = harness!.core.threads.contexts;
    const make = contexts.makeSessionContext.bind(contexts);
    let archived = false;
    const setup = spyOn(contexts, 'makeSessionContext').mockImplementation((...args) => {
      const context = make(...args);
      void harness!.core.threads.archive(threadId, true);
      archived = true;
      return context;
    });
    try {
      await client.call('threads.focus', { threadId });
      await waitFor(() => archived);
      // The next RPC follows archive and the resolved preparation microtasks.
      expect((await client.call('threads.get', { threadId })).archived).toBe(true);
      expect(countLines('initialize')).toBe(0);
      expect(harness!.core.procs.liveCount(threadId)).toBe(0);
      expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    } finally { setup.mockRestore(); }
  });

  test('preparation honors SQLite backoff without an active turn', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'exit';
    const procs = harness!.core.procs;
    const spawn = procs.spawnChild.bind(procs);
    const launches: number[] = [];
    const launch = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
      if (args[0] === threadId) launches.push(performance.now());
      return spawn(...args);
    });
    let retryAt = 0;
    const log = harness!.core.log.bind(harness!.core);
    const logging = spyOn(harness!.core, 'log').mockImplementation((level, message) => {
      if (message.includes('retrying SQLite initialization')) retryAt = performance.now();
      log(level, message);
    });
    try {
      await client.call('threads.focus', { threadId });
      await waitFor(() => fakeLog().includes('thread/start'));
      expect(launches).toHaveLength(2);
      expect(retryAt).toBeGreaterThan(0);
      expect(launches[1]! - retryAt).toBeGreaterThanOrEqual(450);
      expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
      const { finished } = await startTurn(client, threadId, 'after preparation recovered');
      expect((await finished).status).toBe('done');
      expect(countLines('initialize')).toBe(2);
    } finally { launch.mockRestore(); logging.mockRestore(); }
  });

  test('an initialize RPC error waits for late SQLite stderr and exit before retrying', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'exit';
    const { finished } = await startTurn(client, threadId, 'Sent once', 20000);
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(2);
    expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(1);
  });

  test('an initialize RPC error from a live process fails within a bounded wait', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'live';
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
    const failureLog = client.next('core.log', entry => entry.level === 'error' && entry.threadId === threadId, 20000);
    await client.call('turns.start', { threadId, prompt: 'Never sent' });
    await waitFor(() => fakeLog().includes('initialize RPC error'), 20000);
    const waiting = performance.now();
    expect((await finished).status).toBe('error');
    expect(performance.now() - waiting).toBeLessThan(4000);
    expect((await failureLog).message).toContain('failed:');
    expect(countLines('initialize')).toBe(1);
    expect(fakeLog()).not.toContain('turn/start');
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
  });

  test('late messages and close from a failed initialization cannot affect the recovered turn', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    const procs = harness!.core.procs;
    const spawn = procs.spawnChild.bind(procs);
    let releaseClose: (() => void) | undefined;
    let sendLateMessages: (() => void) | undefined;
    let first = true;
    const intercepted = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
      const child = spawn(...args);
      if (!first) return child;
      first = false;
      sendLateMessages = () => {
        child.stdout.emit('data', `${JSON.stringify({ id: 'stale-approval', method: 'item/commandExecution/requestApproval', params: { command: 'echo stale', reason: 'old startup' } })}\n`);
        child.stdout.emit('data', `${JSON.stringify({ method: 'item/agentMessage/delta', params: { itemId: 'stale-output', delta: 'stale startup output' } })}\n`);
      };
      const emit = child.emit.bind(child);
      child.emit = (event: string | symbol, ...values: unknown[]) => {
        if (event !== 'close') return emit(event, ...values);
        // The process has exited and stderr is drained, but another inherited
        // pipe can defer close after an initialize error response was received.
        releaseClose = () => { releaseClose = undefined; child.emit = emit; emit(event, ...values); };
        queueMicrotask(() => child.stdout.emit('data', '{"id":1,"error":{"code":-32603,"message":"SQLite initialization failed"}}\n'));
        return true;
      };
      return child;
    });
    try {
      const { finished } = await startTurn(client, threadId, '[slow]', 20000);
      await waitFor(() => fakeLog().includes('waiting for interrupt'), 20000);
      expect(releaseClose).toBeDefined();
      sendLateMessages!();
      expect(await client.call('permissions.list', { threadId })).toEqual([]);
      releaseClose!();
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      expect(countLines('initialize')).toBe(2);
      expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(1);
      expect(harness!.core.journal.listMessages(threadId).flatMap(message => message.parts).some(part => part.type === 'text' && part.text.includes('stale startup output'))).toBe(false);
    } finally {
      releaseClose?.();
      intercepted.mockRestore();
    }
  });

  test('SQLite initialization retries before sending a prompt and keeps the recovered session warm', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    const { finished } = await startTurn(client, threadId, 'First', 20000);
    expect((await finished).status).toBe('done');
    const { finished: second } = await startTurn(client, threadId, 'Second', 20000);
    expect((await second).status).toBe('done');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(2);
    expect(fakeLog().match(/^thread\/start /gm)).toHaveLength(1);
    expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(2);
    expect(harness!.core.journal.listMessages(threadId).filter(message => message.role === 'assistant').some(message => message.parts.some(part => part.type === 'error'))).toBe(false);
  });

  test.each(['close', 'RPC error'])('SQLite initialization gives up after three attempts without sending a prompt: %s', async failure => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    if (failure === 'RPC error') process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'exit';
    const { finished } = await startTurn(client, threadId, 'Never sent', 20000);
    const turn = await finished;
    expect(turn.status).toBe('error');
    expect(turn.error).toContain('database is locked');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(3);
    expect(fakeLog()).not.toContain('thread/start');
    expect(fakeLog()).not.toContain('turn/start');
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
  });

  test('other initialization failures are not retried', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    process.env['CODEX_FAKE_INIT_ERROR'] = 'invalid configuration';
    const { finished } = await startTurn(client, threadId, 'Never sent', 20000);
    expect((await finished).status).toBe('error');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(1);
    expect(fakeLog()).not.toContain('turn/start');
  });

  test('stopping during SQLite initialization backoff prevents another process and prompt', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    const core = harness!.core;
    let stopped = false;
    const unsubscribe = core.bus.onAny((name, payload) => {
      if (name === 'core.log' && (payload as RpcEvents['core.log']).message.includes('retrying SQLite initialization')) {
        stopped = core.threads.stopTurn(threadId);
      }
    });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
    try {
      await client.call('turns.start', { threadId, prompt: 'Never sent' });
      expect((await finished).status).toBe('stopped');
      expect(stopped).toBe(true);
      expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(1);
      expect(fakeLog()).not.toContain('turn/start');
    } finally {
      unsubscribe();
    }
  });

  test('a SQLite error after sending the prompt is not retried', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_CRASH_ERROR'] = 'failed to initialize sqlite state runtime under test-home';
    const { finished } = await startTurn(client, threadId, '[crash]', 20000);
    const turn = await finished;
    expect(turn.status).toBe('error');
    expect(turn.error).toContain('failed to initialize sqlite state runtime');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(1);
    expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(1);
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
  });

  test('a Codex killed in a command during a restart handoff stops its turn without an error, its output kept', async () => {
    const { client, threadId } = await startThread();
    const core = harness!.core;
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool' && event.part.status === 'running', 20000);
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
    await client.call('threads.subscribe', { threadId });
    await client.call('turns.start', { threadId, prompt: '[cut]' });
    await running;
    // The grace waits for the command; the agent dies in it, then settles its tool after its failure.
    void core.threads.handoff.begin(10_000);
    const turn = await finished;
    expect(turn.status).toBe('stopped');
    expect(turn.error).toBeNull();
    const parts = core.journal.listMessages(threadId).flatMap(message => message.state === 'error' ? [{ type: 'failed' }] : message.parts);
    expect(parts.filter(part => part.type === 'error' || part.type === 'failed')).toEqual([]);
    expect(parts.find(part => part.type === 'tool')).toMatchObject({ output: expect.stringContaining('half done') });
  });

  test('an asynchronous question draws a card without waiting, and its answer steers the running turn', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (q) => q.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'Build [async][slow]' });
    const question = await asked;
    expect(question).toMatchObject({ text: 'Which name?', async: true, allowText: true, multiple: false });
    expect(question.options.map((option) => option.label)).toEqual(['later.txt', 'extra.txt']);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    // Nothing waits on the card: the thread keeps running.
    expect(harness!.core.journal.getThread(threadId)?.status).toBe('running');
    // The question's own text is the card, not a line of the answer.
    const texts = harness!.core.journal.listMessages(threadId).flatMap((m) => m.parts).filter((p) => p.type === 'text' && p.text.includes('- later.txt'));
    expect(texts).toEqual([]);

    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: [question.options[0]!.id] });
    await waitFor(() => fakeLog().includes('turn/steer codex-fake-turn-1 > Which name?'));
    const card = harness!.core.journal.listMessages(threadId).flatMap((m) => m.parts).find((p) => p.type === 'question');
    expect(card).toMatchObject({ async: true, answer: { optionIds: [question.options[0]!.id] } });
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
    await client.call('turns.stop', { threadId });
  });

  test('an asynchronous question answered after its turn ended goes out as the next prompt', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (q) => q.threadId === threadId);
    const { finished } = await startTurn(client, threadId, 'Build [async]', 20000);
    const question = await asked;
    expect((await finished).status).toBe('done');
    // The card outlives its turn.
    expect(await client.call('questions.list', { threadId })).toHaveLength(1);

    const next = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: [], text: 'notes-2.txt' });
    expect((await next).status).toBe('done');
    const prompts = harness!.core.journal.listMessages(threadId).filter((m) => m.role === 'user').map((m) => m.parts[0]?.type === 'text' ? m.parts[0].text : '');
    expect(prompts).toEqual(['Build [async]', '> Which name?\n\nnotes-2.txt']);
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('a running command draws its output live, a sleep is a card, and both carry their times', async () => {
    const { client, threadId } = await startThread();
    const seen: MessagePart[] = [];
    client.on('message.part', (event) => { if (event.threadId === threadId) seen.push(event.part); });
    await runTurn(client, threadId, 'Run [stream] [flood]');
    const live = seen.find((part) => part.type === 'tool' && part.status === 'running' && part.output === 'line one\n');
    expect(live).toBeDefined();
    // 200 lines inside one beat: one running redraw carrying the last 4,000 characters.
    const flood = seen.filter((part) => part.type === 'tool' && part.status === 'running' && part.output?.includes('x'.repeat(95)));
    expect(flood).toHaveLength(1);
    const tail = flood[0]?.type === 'tool' ? flood[0].output ?? '' : '';
    expect(tail).toHaveLength(4_000);
    expect(tail.startsWith('0160')).toBe(true);
    expect(tail.endsWith(`0199${'x'.repeat(95)}\n`)).toBe(true);
    const parts = harness!.core.journal.listMessages(threadId).flatMap((m) => m.parts);
    const command = parts.find((part) => part.type === 'tool' && part.name === 'Bash');
    const sleep = parts.find((part) => part.type === 'tool' && part.name === 'Sleep');
    expect(command).toMatchObject({ status: 'done', output: 'line one\nline two\n' });
    expect(parts.filter((part) => part.type === 'tool' && part.output === 'flood done')).toHaveLength(1);
    expect(sleep).toMatchObject({ status: 'done', input: { durationMs: 50 } });
    for (const part of [command, sleep]) {
      if (part?.type !== 'tool') throw new Error('no tool part');
      expect(typeof part.startedAt).toBe('number');
      expect(part.finishedAt! - part.startedAt!).toBeGreaterThanOrEqual(400);
    }
  });

  test('a running session forwards its rolling rate-limit updates as quota readings, merged into one full read', async () => {
    const { client, threadId } = await startThread();
    const observed: { accountId: string; reading: QuotaReading }[] = [];
    spyOn(harness!.core.quotas, 'observe').mockImplementation((accountId, reading) => { observed.push({ accountId, reading }); });
    await runTurn(client, threadId, 'Check [limits]');
    const accountId = harness!.core.threads.require(threadId).accountId;
    // The first update asks the live process for the full reading; the second, sparse one is merged into it,
    // forwarded with the read or after it.
    expect(countLines('account/rateLimits/read {}')).toBe(1);
    expect(observed.length).toBeGreaterThan(0);
    expect(observed.every(({ accountId: id }) => id === accountId)).toBe(true);
    expect(observed.at(-1)!.reading).toMatchObject({
      windows: [{ id: 'primary', usedPercent: 100 }, { id: 'secondary', label: 'Weekly', usedPercent: 35, resetsAt: 1_900_000_000_000 }],
      resetCredits: { availableCount: 2 },
      credits: { kind: 'balance', remaining: 42.5 },
    });
  });

  test('a rolling update sent after the answer to the full read goes over it; one sent before fills only what the read lacks', async () => {
    // The answer and the updates around it can come in one chunk of stdout: each is handled
    // before the awaited answer lands, and only the answer's place among them tells which is newer.
    const live = () => {
      let answer: (raw: unknown) => void = () => undefined;
      const rpc = { request: (_method: string, _params: unknown, options?: { onAccepted?(): void }) => new Promise(resolve => {
        answer = raw => { options?.onAccepted?.(); resolve(raw); };
      }) } as unknown as CodexRpc;
      const readings: QuotaReading[] = [];
      const limits = new CodexRateLimits(() => rpc, () => ({ quota: reading => { readings.push(reading); }, log: () => undefined }));
      return { limits, readings, answer: (raw: unknown) => answer(raw) };
    };
    const window = (usedPercent: number, minutes: number) => ({ usedPercent, windowDurationMins: minutes, resetsAt: 1_900_000_000 });
    const update = (primary: number | null, secondary: number | null) => ({ rateLimits: { limitId: 'codex',
      primary: primary === null ? null : window(primary, 300), secondary: secondary === null ? null : window(secondary, 10080), credits: null } });
    const percents = (reading: QuotaReading) => reading.windows.map(w => [w.id, w.usedPercent]);

    // Before the answer: older than the read on what it carries. After it: newer.
    const both = live();
    both.limits.updated(update(10, 10));
    both.limits.updated(update(20, 20));
    both.answer({ rateLimits: { limitId: 'codex', primary: window(30, 300), secondary: window(30, 10080) } });
    both.limits.updated(update(null, 35));
    both.limits.updated(update(null, 40));
    await Bun.sleep(0);
    expect(both.readings.map(percents)).toEqual([[['primary', 30], ['secondary', 40]]]);

    // A read without the weekly window keeps the one an earlier update gave.
    const sparse = live();
    sparse.limits.updated(update(10, null));
    sparse.limits.updated(update(20, 77));
    sparse.answer({ rateLimits: { limitId: 'codex', primary: window(30, 300) } });
    await Bun.sleep(0);
    expect(sparse.readings.map(percents)).toEqual([[['primary', 30], ['secondary', 77]]]);
  });

  test('a retry reports live progress without failing the turn or accepting an older native turn', async () => {
    const { client, threadId } = await startThread();
    const details: (string | null)[] = [];
    client.on('thread.updated', thread => {
      if (thread.id === threadId && thread.progress?.phase === 'retrying') details.push(thread.progress.detail);
    });
    await runTurn(client, threadId, 'Continue [retry-progress]');
    expect(details).toEqual(['provider overloaded']);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.progress).toBeNull();
    expect(thread.messages.flatMap(message => message.parts).some(part => part.type === 'error')).toBe(false);
  });

  test('a turn Codex refuses at capacity tries again by itself and a usage limit plans a resume at the spent window', async () => {
    const delays = CAPACITY_RETRY.delaysMs;
    CAPACITY_RETRY.delaysMs = [20, 20, 20];
    try {
      const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
      await runTurn(client, threadId, 'Continue [at-capacity]');
      expect(fakeLog().match(/at-capacity refused/g)).toHaveLength(1);

      const { finished } = await startTurn(client, threadId, 'Go on [usage-limited]', 20000);
      const failed = await finished;
      expect(failed.status).toBe('error');
      expect(failed.error).toContain('usage limit');
      // The five-hour window is the spent one, in milliseconds; the weekly one is not spent.
      await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt === 4_102_444_800_000);
      expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
    } finally { CAPACITY_RETRY.delaysMs = delays; }
  });

  // A reset belongs to the login that reported it: another login signed in to the same account slot must show room, while a routine check of the same login keeps the reset.
  for (const relogin of ['another login', 'the same login'] as const) test(`a usage limit reset is resumed on ${relogin} in the same account slot only as it allows`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true, warmProcessMinutes: 0 });
    const { projectId, accountId, dataDir } = await codexAccount(client);
    const core = harness!.core;
    writeFileSync(join(dataDir, 'fake-login.json'), '{}');
    process.env['CODEX_FAKE_LOGIN_EMAIL'] = 'first@example.test';
    const first = await client.call('accounts.check', { accountId, refresh: true });
    expect(first).toMatchObject({ status: 'ok', identity: 'first@example.test' });
    const { id } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'same slot', model: 'fake-codex' });
    await keepTitle(client, id);
    await client.call('threads.subscribe', { threadId: id });
    expect((await (await startTurn(client, id, 'Draft the plan')).finished).status).toBe('done');
    const reset = Math.floor(Date.now() / 1000) + 4;
    process.env['CODEX_FAKE_BUCKET_RESETS'] = JSON.stringify({ spark: reset, codex: reset });
    const { marginMs } = LIMIT_RESUME;
    LIMIT_RESUME.marginMs = 0;
    try {
      const failed = await (await startTurn(client, id, 'Carry on [usage-limited-buckets]')).finished;
      expect(failed.status).toBe('error');
      await waitFor(() => core.threads.resumes.planned(id));
      const login = relogin === 'another login' ? 'second@example.test' : 'first@example.test';
      process.env['CODEX_FAKE_LOGIN_EMAIL'] = login;
      expect(await client.call('accounts.check', { accountId, refresh: true })).toMatchObject({ status: 'ok', identity: login, id: first.id });
      // The new login's general window is spent for an hour.
      const read = spyOn(core.quotas, 'readCurrent').mockResolvedValue({
        accountId, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
        windows: [{ id: 'five-hour', label: 'General', usedPercent: 100, resetsAt: Date.now() + 3_600_000 }],
      });
      await waitFor(() => !core.threads.resumes.planned(id), 8_000);
      const receipt = core.journal.turnRequest(id, `limit-resume_${failed.id}`);
      if (receipt) await waitFor(() => core.journal.getTurn(receipt.turn_id)?.finishedAt != null);
      const lines = fakeLog().split('\n');
      const actual = { checks: read.mock.calls.length, launches: lines.filter(line => line.startsWith('turn/start ')).length - 2,
        onNewLogin: lines.filter(line => line === 'turn/login second@example.test').length, basis: receipt ? core.journal.getTurn(receipt.turn_id)?.execution?.quotaBasis ?? null : null };
      read.mockRestore();
      if (relogin === 'another login') expect(actual).toEqual({ checks: 1, launches: 0, onNewLogin: 0, basis: null });
      else expect(actual).toEqual({ checks: 0, launches: 1, onNewLogin: 0, basis: 'reset' });
    } finally { LIMIT_RESUME.marginMs = marginMs; }
  }, 15_000);

  // A saved session on Codex's own model resumes Spark while config/read names the general model: the limit, its plan and its resume all go by Spark's bucket.
  for (const spent of ['general only', 'Spark only'] as const) test(`a usage limit on the model a resumed Codex session served is resumed by that model's bucket when ${spent} is spent`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true, warmProcessMinutes: 0 });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const { id } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'own model', model: 'default' });
    await keepTitle(client, id);
    await client.call('threads.subscribe', { threadId: id });
    expect((await (await startTurn(client, id, 'Initial task')).finished).status).toBe('done');
    const base = Math.floor(Date.now() / 1000);
    const spark = base + 3, general = base + 3600;
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
    process.env['CODEX_FAKE_RESUMED_MODEL'] = 'gpt-5.3-codex-spark';
    process.env['CODEX_FAKE_BUCKET_RESETS'] = JSON.stringify({ spark, codex: general });
    const { marginMs } = LIMIT_RESUME;
    LIMIT_RESUME.marginMs = 0;
    try {
      const failed = await (await startTurn(client, id, 'Carry on [usage-limited-buckets]')).finished;
      expect(failed.status).toBe('error');
      expect(fakeLog().split('\n').filter(line => line.startsWith('thread/resume '))).toHaveLength(1);
      await waitFor(() => core.threads.resumes.planned(id));
      expect(core.threads.resumes.entry(id)?.plan?.resetsAt).toBe(spark * 1000);
      const windows = [{ id: 'five-hour', label: 'General', usedPercent: spent === 'general only' ? 100 : 20, resetsAt: general * 1000 }];
      const scopedWindows = { spark: [{ id: 'five-hour', label: 'Spark', usedPercent: spent === 'Spark only' ? 100 : 20, resetsAt: general * 1000 }] };
      const cache = spyOn(core.quotas, 'cached').mockReturnValue([{
        accountId, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
        status: 'ready', checkedAt: Date.now(), error: null, windows, scopedWindows,
      }]);
      const receipt = () => core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id;
      await waitFor(() => receipt() !== undefined, 6000);
      await waitFor(() => core.journal.getTurn(receipt()!)?.finishedAt != null);
      cache.mockRestore();
      const resumed = core.journal.getTurn(receipt()!)!;
      const starts = fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
      expect({ effective: resumed.execution?.effectiveModel, launched: starts.length - 2, model: starts[2]?.split(' ')[1] ?? null })
        .toEqual(spent === 'general only'
          ? { effective: 'gpt-5.3-codex-spark', launched: 1, model: 'model=gpt-5.3-codex-spark' }
          : { effective: 'gpt-5.3-codex-spark', launched: 0, model: null });
    } finally { LIMIT_RESUME.marginMs = marginMs; }
  }, 12_000);

  // Codex reports Spark's bucket and the general one apart: a turn's limit resets with the bucket of the model it ran, whichever resets later.
  for (const model of ['gpt-5.3-codex-spark', 'fake-codex'] as const) test(`a live Codex usage limit on ${model} plans the resume at the reset of that model's bucket`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    harness!.core.providers.require('codex-fake').models.push({ id: 'gpt-5.3-codex-spark', name: 'GPT-5.3-Codex-Spark' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'buckets', model });
    await keepTitle(client, threadId);
    const soon = 4_102_444_800, later = soon + 7_200;
    const own = model === 'fake-codex' ? { codex: soon, spark: later } : { spark: soon, codex: later };
    process.env['CODEX_FAKE_BUCKET_RESETS'] = JSON.stringify(own);
    const { finished } = await startTurn(client, threadId, 'Go on [usage-limited-buckets]', 20000);
    expect((await finished).status).toBe('error');
    expect(fakeLog().split('\n').filter(line => line.startsWith('turn/start '))[0]).toStartWith(`turn/start model=${model} `);
    await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry != null);
    expect(harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt).toBe(soon * 1000);
  });

  test('spent Codex windows of a model Boite does not know read as the latest reset of any bucket', () => {
    const windows = new SpentWindows();
    const spent = (resetsAt: number) => ({ usedPercent: 100, windowDurationMins: 300, resetsAt });
    windows.note({ limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: spent(4_102_444_800), secondary: null });
    windows.note({ limitId: 'codex', primary: spent(4_102_448_400), secondary: null });
    expect(windows.latest()).toBe(4_102_448_400_000);
    expect(windows.latest(Date.now(), null)).toBe(4_102_448_400_000);
    expect(windows.latest(Date.now(), 'gpt-5.3-codex-spark')).toBe(4_102_444_800_000);
    expect(windows.latest(Date.now(), 'gpt-5.3-codex')).toBe(4_102_448_400_000);
  });

  test('a Codex usage limit parses reset text, ignores expired rate-limit snapshots and handles turn/start RPC rejections', async () => {
    const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
    const before = Date.now();
    const { finished: textDone } = await startTurn(client, threadId, 'Go on [usage-limited-text]', 20000);
    expect((await textDone).status).toBe('error');
    const expectedMin = before + (2 * 3600 + 14 * 60) * 1000;
    const expectedMax = before + (2 * 3600 + 16 * 60) * 1000;
    await waitFor(() => {
      const at = harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt;
      return typeof at === 'number' && at >= expectedMin && at <= expectedMax;
    }, 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });

    const beforeStale = Date.now();
    const { finished: staleDone } = await startTurn(client, threadId, 'Go on [usage-limited-stale-window]', 20000);
    expect((await staleDone).status).toBe('error');
    await waitFor(() => {
      const at = harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt;
      return typeof at === 'number' && at >= beforeStale + (2 * 3600 + 55 * 60) * 1000;
    }, 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });

    const { finished: rpcDone } = await startTurn(client, threadId, 'Go on [usage-limited-rpc]', 20000);
    expect((await rpcDone).status).toBe('error');
    const expectedRpc = Date.parse('2030-05-01T15:00:00Z');
    await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt === expectedRpc, 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
  });

  test.each([
    'apiKeySpendLimitExceeded', 'projectSpendLimitExceeded', 'organizationSpendLimitExceeded', 'gatewaySpendLimitExceeded',
  ])('%s stops the turn as a usage limit, with the words received and no try again', async code => {
    const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
    const { finished } = await startTurn(client, threadId, `Go on [spend-limit ${code}]`, 20000);
    expect(await finished).toMatchObject({ status: 'error', error: 'Request access at https://example.com/budget. Approvals take effect in 15 minutes.' });
    await waitFor(() => harness!.core.threads.resumes.entry(threadId)?.recovery?.detail != null, 3000);
    const { recovery, retry } = await client.call('threads.get', { threadId });
    expect(recovery).toMatchObject({ kind: 'usage-limit', resetsAt: null });
    expect(retry ?? null).toBeNull();
  });

  test('a rate limit that passes is no usage limit: the turn is tried again', async () => {
    const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
    const { finished } = await startTurn(client, threadId, 'Go on [rate-limited]', 20000);
    expect((await finished).status).toBe('error');
    await waitFor(() => harness!.core.threads.resumes.retryOf(threadId)?.kind === 'auto-continue', 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
  });

  test('a Douane pool exhaustion usage limit on Codex plans a resume at gatewayPoolReset', async () => {
    const earliestReset = Date.now() + 2 * 3600 * 1000;
    const laterReset = Date.now() + 6 * 3600 * 1000;
    const server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      fetch(request) {
        const url = new URL(request.url);
        if (url.pathname === '/v1/quotas') {
          return Response.json({
            updated_at: new Date().toISOString(),
            providers: [{
              provider: 'codex', name: 'Codex', display: 'accounts',
              entries: [
                { id: 'codex-a', label: 'Codex A', status: 'cooldown', windows: [{ id: 'five-hour', label: '5 hours', remaining_percent: 0, reset_at: new Date(laterReset).toISOString() }], credits: [] },
                { id: 'codex-b', label: 'Codex B', status: 'ready', windows: [{ id: 'five-hour', label: '5 hours', remaining_percent: 0, reset_at: new Date(earliestReset).toISOString() }], credits: [] },
              ],
            }],
          });
        }
        return new Response('not found', { status: 404 });
      },
    });
    try {
      const { client, threadId } = await startThread();
      await client.call('subscriptionProxy.configure', {
        subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `http://127.0.0.1:${server.port}/v1`, dashboardUrl: `http://127.0.0.1:${server.port}/admin/#quotas` },
        key: 'douane-codex-test-key',
      });

      for (const directive of ['[douane-503]', '[douane-ws-exhausted]', '[douane-429]']) {
        const { finished } = await startTurn(client, threadId, `Go on ${directive}`, 20000);
        expect((await finished).status).toBe('error');
        await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt === earliestReset, 3000);
        expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
      }

      const { finished: outageDone } = await startTurn(client, threadId, 'Go on [douane-503-outage]', 20000);
      expect((await outageDone).status).toBe('error');
      const { recovery } = await client.call('threads.get', { threadId });
      expect(recovery?.kind).toBe('interrupted');
    } finally {
      server.stop(true);
    }
  });

  test('service tiers are model-specific, persisted and sent on the frozen turn', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const models = (await client.call('providers.probe', { providerId: 'codex-fake', accountId })).models;
    expect(models.find(m => m.id === 'fake-smart')?.speeds?.map(s => s.id)).toEqual(['fast', 'ultrafast']);
    expect(models.find(m => m.id === 'fake-fast')?.speeds?.map(s => s.id)).toEqual(['fast', 'ultrafast']);
    expect(models.find(m => m.id === 'fake-plain')?.speeds).toBeUndefined();
    const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, model: 'fake-smart', speed: 'ultrafast' });
    expect((await client.call('threads.get', { threadId: thread.id })).speed).toBe('ultrafast');
    const finished = client.next('turn.finished', t => t.threadId === thread.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect(turn.execution?.speed).toBe('ultrafast');
    await client.call('threads.update', { threadId: thread.id, speed: null });
    expect((await finished).status).toBe('done');
    expect(fakeLog()).toContain('"serviceTier":"ultrafast"');
    const switched = await client.call('threads.update', { threadId: thread.id, model: 'fake-plain' });
    expect(switched.speed).toBeNull();
    expect(() => harness!.core.threads.update({ threadId: thread.id, speed: 'fast' })).toThrow(/does not offer this speed/);
  });

  test('manual compaction resumes the native session and waits for its completed turn', async () => {
    const { client, threadId } = await startThread();
    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'remember this' });
    await finished;
    const before = await client.call('threads.get', { threadId });
    const gauge = recordReadings(client, threadId);
    const readings: unknown[] = [];
    const order: string[] = [];
    client.on('thread.updated', (thread) => {
      if (thread.id !== threadId) return;
      readings.push(thread.context);
      if (thread.context?.tokens === 32000) order.push('dropped');
    });
    client.on('turn.finished', (turn) => { if (turn.threadId === threadId) order.push('finished'); });
    finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    const turn = await client.call('threads.compact', { threadId });
    expect(turn.execution?.operation).toBe('compact');
    expect((await finished).status).toBe('done');
    // The gauge drops before the compaction turn ends, to the count Codex gave of what is left.
    expect(order[0]).toBe('dropped');
    const after = await client.call('threads.get', { threadId });
    expect(after.sessionId).toBe(before.sessionId);
    expect(after.context).toMatchObject({ tokens: 32000, window: 200000 });
    expect(after.context?.pending).toBeUndefined();
    expect(readings).not.toContainEqual(expect.objectContaining({ pending: true }));
    expect(gauge).toEqual([95000, 32000]);
    const divider = after.messages.flatMap((m) => m.parts).find((p) => p.type === 'compaction');
    expect(divider).toMatchObject({ type: 'compaction', trigger: 'manual', preTokens: 95000, postTokens: 32000 });
    expect(fakeLog()).toContain('thread/compact/start');
    client.close();
  });

  test.each(['silent', 'summary', 'billed-zero', 'billed-zero-twice', 'billed-zero-new-turn'])('a compaction Codex does not count (%s) leaves the gauge pending until the next reading', async (mode) => {
    process.env['CODEX_FAKE_COMPACT'] = mode;
    const { client, threadId } = await startThread();
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    await waitFor(() => (harness!.core.journal.getThread(threadId)?.context?.tokens ?? 0) > 0);
    const gauge = recordReadings(client, threadId);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await finished).status).toBe('done');
    const compacted = await client.call('threads.get', { threadId });
    // Neither the summary request's cost nor the old conversation: nothing measured yet.
    expect(compacted.context).toMatchObject({ tokens: 0, window: 200000, pending: true });
    expect(compacted.messages.flatMap((m) => m.parts).find((p) => p.type === 'compaction')).toMatchObject({ postTokens: null });
    // The gauge empties when the compaction ends; a summary request's reading measured the old context and never shows.
    const compaction = gauge.slice(gauge.indexOf(95000), gauge.indexOf('pending') + 1);
    expect(compaction).toEqual([95000, 'pending']);
    // That request is still billed to the compaction's turn.
    if (mode === 'summary') expect(harness!.core.journal.lastTurn(threadId)?.usage?.inputTokens).toBeGreaterThan(0);
    const next = await startTurn(client, threadId, '[usage]');
    expect((await next.finished).status).toBe('done');
    const measured = await client.call('threads.get', { threadId });
    expect(measured.context?.pending).toBeUndefined();
    expect(measured.context?.tokens).toBeGreaterThan(0);
    client.close();
  });

  test.each([
    ['warm', 5, 'silent', '[usage]'],
    ['resumed in a new process', 0, 'silent', '[usage]'],
    ['after a late reading of an earlier turn', 5, 'silent-late', '[usage]'],
    ['resumed after a billed summary', 0, 'summary', '[usage]'],
    ['resumed after a billed summary with no count before the cut', 0, 'cold', 'hello'],
    ['resumed after a billed reading shaped like a recount', 0, 'billed-zero', '[usage]'],
    ['sent between the resume and the next turn', 0, 'summary', '[usage]'],
  ] as const)('token info Codex sends again after an uncounted compaction does not bring the old count back (%s)', async (name, warmProcessMinutes, mode, opening) => {
    process.env['CODEX_FAKE_COMPACT'] = mode;
    const { client, threadId } = await startThread({ warmProcessMinutes });
    expect((await (await startTurn(client, threadId, opening)).finished).status).toBe('done');
    const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await compacted).status).toBe('done');
    const between = name.startsWith('sent between');
    if (between) {
      // The reading comes while the turn still waits for the skills a leading `/name` may need, so before it starts.
      process.env['CODEX_FAKE_RESUME_USAGE'] = '1';
      process.env['CODEX_FAKE_SLOW_SKILLS'] = '400';
    }
    const gauge = recordReadings(client, threadId);
    expect((await (await startTurn(client, threadId, `${between ? '/fake ' : ''}[replay-last]`)).finished).status).toBe('done');
    if (between) expect(fakeLog().indexOf('resume usage sent')).toBeLessThan(fakeLog().lastIndexOf('turn/start'));
    expect(gauge.filter(reading => reading !== 'pending')).toEqual([]);
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });

  test.each([
    ['above that count, warm', 5, 'usage-big', 110000],
    ['above that count, resumed in a new process', 0, 'usage-big', 110000],
    ['equal to that count and naming no window, warm', 5, 'usage-same', 95000],
    ['equal to that count and naming no window, resumed in a new process', 0, 'usage-same', 95000],
    ['then another naming no window, warm', 5, 'usage-same][usage-after', 97000],
    ['then another naming no window, resumed in a new process', 0, 'usage-same][usage-after', 97000],
    ['above that count, then the reading before the cut sent again, warm', 5, 'usage-big][replay-last', 110000],
    ['above that count, then the reading before the cut sent again, resumed in a new process', 0, 'usage-big][replay-last', 110000],
  ] as const)('a request billed after an uncounted compaction is measured whatever the count before it (%s)', async (_, warmProcessMinutes, directive, tokens) => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread({ warmProcessMinutes });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await compacted).status).toBe('done');
    expect((await (await startTurn(client, threadId, `[${directive}]`)).finished).status).toBe('done');
    const context = (await client.call('threads.get', { threadId })).context;
    expect(context).toMatchObject({ tokens, window: 200000 });
    expect(context?.pending).toBeUndefined();
    client.close();
  });

  test('a new process compacting again takes no old billed reading shaped like a recount, sent again inside the item, for the count', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'billed-zero';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    for (const mode of ['billed-zero', 'silent-resend']) {
      process.env['CODEX_FAKE_COMPACT'] = mode;
      const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
      await client.call('threads.compact', { threadId });
      expect((await compacted).status).toBe('done');
    }
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.flatMap((m) => m.parts).filter((p) => p.type === 'compaction').at(-1)).toMatchObject({ postTokens: null });
    expect(thread.context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });

  test('a model change forgets the window, so a new process on the new model names none it did not report', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await compacted).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ window: 200000, pending: true });
    await client.call('threads.update', { threadId, model: 'fake-plain' });
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ window: null, pending: true });
    expect((await (await startTurn(client, threadId, '[usage-same][usage-after]')).finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 97000, window: null });
    client.close();
  });

  test('two uncounted compactions in a row keep the count Codex may send again after a restart', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    for (let i = 0; i < 2; i++) {
      const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
      await client.call('threads.compact', { threadId });
      expect((await compacted).status).toBe('done');
    }
    const gauge = recordReadings(client, threadId);
    expect((await (await startTurn(client, threadId, '[replay-last]')).finished).status).toBe('done');
    expect(gauge).not.toContain(95000);
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });

  test('a second recount in the same compaction is the size it names', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'recount-twice';
    const { client, threadId } = await startThread();
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await finished).status).toBe('done');
    const compacted = await client.call('threads.get', { threadId });
    expect(compacted.context).toMatchObject({ tokens: 10000, window: 200000 });
    expect(compacted.messages.flatMap((m) => m.parts).find((p) => p.type === 'compaction')).toMatchObject({ postTokens: 10000 });
    client.close();
  });

  test('after an uncounted compaction, the next one names no stale size and a summary request with no reading before it is not taken for the count', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread();
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await finished;
    process.env['CODEX_FAKE_COMPACT'] = 'cold';
    finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await finished;
    const thread = await client.call('threads.get', { threadId });
    const dividers = thread.messages.flatMap((m) => m.parts).filter((p) => p.type === 'compaction');
    expect(dividers).toMatchObject([{ preTokens: 95000, postTokens: null }, { preTokens: null, postTokens: null }]);
    expect(thread.context).toMatchObject({ tokens: 0, window: 200000, pending: true });
    client.close();
  });

  test('two uncounted compactions in one turn: the second names no size from before the first', () => {
    const context = { tokens: 95000, window: 200000, at: 1 };
    const turn = new CodexTurn({ thread: { context }, turn: { id: 't', startedAt: 1 } } as unknown as TurnContext);
    const reports = new CodexUsageReports();
    reports.compactionStarted(turn);
    expect(reports.compactionEnded(turn)).toEqual({ preTokens: 95000, postTokens: null });
    reports.compactionStarted(turn);
    expect(reports.compactionEnded(turn)).toEqual({ preTokens: null, postTokens: null });
  });

  test('a late reading from a turn begun before an uncounted compaction bills that turn but leaves the gauge pending', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const sendUsage = holdLateUsage();
    holdUsageDrain();
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const earlier = await startTurn(client, threadId, '[late-context]', 20000);
    const ended = await earlier.finished;
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await finished;
    expect((await client.call('threads.get', { threadId })).context?.pending).toBe(true);
    sendUsage();
    await waitFor(() => harness!.core.journal.getTurn(ended.id)?.usage?.outputTokens === 10);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });
  test('getDriver returns the codex driver', () => {
    expect(getDriver('codex-appserver').protocol).toBe('codex-appserver');
  });

  test('the independent compaction limit reaches Codex and a warm session reloads changed or disabled limits between turns', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] } });
    let sessionId: string | null = null;
    for (const tokens of [200_000, 250_000, null]) {
      await client.call('settings.set', { autoCompact: tokens === null ? null : { tokens, moments: [] } });
      const { finished } = await startTurn(client, threadId, 'keep working');
      expect((await finished).status).toBe('done');
      const thread = await client.call('threads.get', { threadId });
      if (sessionId === null) sessionId = thread.sessionId;
      expect(thread.sessionId).toBe(sessionId);
      const configs = fakeLog().split('\n').filter(line => /^config:thread\/(start|resume) /.test(line));
      const config = JSON.parse(configs.at(-1)!.slice(configs.at(-1)!.indexOf(' ') + 1));
      if (tokens === null) expect(config).not.toHaveProperty('model_auto_compact_token_limit');
      else expect(config.model_auto_compact_token_limit).toBe(tokens);
    }
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(3);
    expect(fakeLog()).not.toContain('turn/interrupt');
  });

  test('with background compaction on, Codex compacts in the background by itself and the switch reopens the session', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    const launched = () => fakeLog().split('\n').filter(line => line.startsWith('background-compaction'));
    const run = async () => expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    await run();
    // Until the window is known the core keeps its copy, even on a warm session.
    expect(launched()).toEqual([]);
    const owns = () => getDriver('codex-appserver').capabilities?.ownBackgroundCompaction?.(threadId);
    expect(owns()).toBe(false);
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    await run();
    // 80% of the 200 000 limit is 40% of a 400 000 window.
    const opened = 'background-compaction features.async_compaction.enabled=true features.async_compaction.model_async_compact_threshold_percent=40';
    expect(launched()).toEqual([opened]);
    expect(owns()).toBe(true);
    await run();
    expect(launched()).toEqual([opened]);
    await client.call('settings.set', { backgroundCompaction: false });
    await run();
    expect(owns()).toBe(false);
    await client.call('settings.set', { backgroundCompaction: true });
    await run();
    expect(launched()).toEqual([opened, opened]);
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(4);
  });

  for (const version of ['0.144.6', '0.162.1']) test(`Codex ${version} opens, titles and forks without the settings it refuses, and the core keeps its own compaction copy`, async () => {
    process.env['CODEX_FAKE_VERSION'] = version;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    expect(getDriver('codex-appserver').capabilities?.ownBackgroundCompaction?.(threadId)).toBe(false);
    await client.call('threads.retitle', { threadId });
    const answer = (await client.call('threads.get', { threadId })).messages.at(-1)!;
    expect((await client.call('threads.fork', { threadId, messageId: answer.id })).sessionId).toBeTruthy();
    const opened = fakeLog().split('\n').filter(line => /^config:thread\/(start|fork) /.test(line));
    expect(opened.length).toBeGreaterThanOrEqual(3);
    expect(opened.every(line => line.includes('"features.multi_agent":false') && line.includes('"agents.enabled":false') === (version === '0.162.1'))).toBe(true);
  });

  test('a provider selected in the Codex config keeps the core copy', async () => {
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model_provider: 'custom' });
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    expect(getDriver('codex-appserver').capabilities?.ownBackgroundCompaction?.(threadId)).toBe(false);
  });

  test('through the subscription proxy, Codex keeps its blocking compaction and the core its own copy', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    const provider = harness!.core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.env = { ...profile.env, BOITE_SUBSCRIPTION_PROXY_URL: 'http://127.0.0.1:9/v1' };
    expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    expect(fakeLog()).toContain('boite_subscription_proxy');
    expect(fakeLog()).not.toContain('remote_compaction');
    expect(fakeLog().split('\n').filter(line => line.startsWith('background-compaction'))).toEqual([]);
  });

  test('native plan tools are enabled on new and resumed sessions and populate activity', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    for (let i = 0; i < 2; i++) {
      harness!.core.activity.tasks(threadId, []);
      const { finished } = await startTurn(client, threadId, '[tasks]', 20000);
      expect((await finished).status).toBe('done');
      expect((await client.call('threads.get', { threadId })).activity?.tasks).toEqual([
        { id: '0', text: 'Inspect source', status: 'completed' },
        { id: '1', text: 'Run checks', status: 'in_progress' },
      ]);
    }
    expect(fakeLog()).toContain('thread/resume');
    // Slow MCP servers get the same grace on every open, so their tools reach the first turn.
    for (const open of ['thread/start', 'thread/resume']) {
      const config = fakeLog().split('\n').find(line => line.startsWith(`config:${open} `));
      expect(JSON.parse(config!.slice(`config:${open} `.length))).toEqual({ 'tools.update_plan.enabled': true, mcp_optional_startup_grace_ms: 10_000,
        'agents.enabled': false, 'features.multi_agent': false, 'features.multi_agent_v2': false, 'features.step_model_switching': true });
    }
  });

  test('a Codex silent on config/read still opens the thread, with the grace, once the read times out', async () => {
    process.env['CODEX_FAKE_CONFIG_READ_HANG'] = '1';
    CONFIG_READ.timeoutMs = 50;
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
      await runTurn(client, threadId, 'first');
      expect(fakeLog()).toContain('config:thread/start {"tools.update_plan.enabled":true,"mcp_optional_startup_grace_ms":10000,');
    } finally {
      CONFIG_READ.timeoutMs = 10_000;
    }
  });

  test('a startup grace the user set in config.toml, zero included, is left to stand', async () => {
    process.env['CODEX_FAKE_GRACE'] = '0';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'first');
    await runTurn(client, threadId, 'second');
    for (const open of ['thread/start', 'thread/resume']) {
      const config = fakeLog().split('\n').find(line => line.startsWith(`config:${open} `));
      expect(JSON.parse(config!.slice(`config:${open} `.length))).not.toHaveProperty('mcp_optional_startup_grace_ms');
    }
  });
});

test('connection checks refresh Codex auth and never mistake models for a login', async () => {
  const client = await startCore();
  const { accountId } = await codexAccount(client);
  const checked = await client.call('accounts.check', { accountId, refresh: true });
  expect(checked.status).toBe('unauthenticated');
  expect(checked.identity).toBeNull();
  expect(fakeLog()).toContain('account/read refresh=true');
  expect(fakeLog()).not.toContain('model/list');
});

test('a verification after Codex sign-in waits for the previous check to release the account process', async () => {
  const client = await startCore();
  const { accountId, dataDir } = await codexAccount(client);
  const core = harness!.core;
  writeFileSync(join(dataDir, 'fake-login.json'), '{}');
  const open = spyOn(core.accounts.operations, 'open');
  const before = core.accounts.verify(accountId);
  const signedIn = core.accounts.verify(accountId, true);
  const overlapping = open.mock.calls.filter(call => call[2] === `check:${accountId}`).length;
  try {
    const checks = await Promise.allSettled([before, signedIn]);
    expect(checks.map(check => check.status)).toEqual(['fulfilled', 'fulfilled']);
    expect(overlapping).toBe(1);
    expect(open.mock.calls.filter(call => call[2] === `check:${accountId}`)).toHaveLength(2);
  } finally { open.mockRestore(); }
});

test('Codex device login keeps its code, checks the completed login and returns the email', async () => {
  const client = await startCore();
  await codexAccount(client);
  harness!.core.providers.require('codex-fake').login = { command: ['unused-cli-login'] };
  const { id: accountId } = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Isolated' });
  const link = client.next('account.login', event => event.accountId === accountId && event.url !== null);
  const finished = client.next('account.login', event => event.accountId === accountId && event.state !== 'running');
  // The new login's models are read once it is done.
  const probed = client.next('providers.probed', event => event.accountId === accountId);
  await client.call('accounts.login', { accountId });
  expect((await link).output).toContain('TEST-CODE');
  expect((await client.call('accounts.logins', {}))[0]?.output).toContain('TEST-CODE');
  expect((await finished).state).toBe('done');
  expect(harness!.core.accounts.require(accountId)).toMatchObject({ status: 'ok', identity: 'work@example.com' });
  expect(fakeLog()).toContain('account/login/start chatgptDeviceCode');
  expect(fakeLog()).toContain('account/read refresh=true');
  expect((await probed).models.length).toBeGreaterThan(0);
  // Neither the login nor that read keeps the install leased.
  await waitFor(() => harness!.core.providers.installs.leaseCount('codex-fake') === 0);
  const core = harness!.core;
  const revision = accountLoginRevision(core, accountId);
  const quotaGeneration = core.quotas.generation(accountId);
  const signedInAgain = client.next('account.login', event => event.accountId === accountId && event.state !== 'running');
  await client.call('accounts.login', { accountId });
  expect((await signedInAgain).state).toBe('done');
  expect(accountLoginRevision(core, accountId)).not.toBe(revision);
  expect(core.quotas.generation(accountId)).not.toBe(quotaGeneration);
});

test('cancelling a Codex device login closes its process and releases the install', async () => {
  process.env['CODEX_FAKE_LOGIN_WAIT'] = '1';
  const client = await startCore();
  await codexAccount(client);
  harness!.core.providers.require('codex-fake').login = { command: ['unused-cli-login'] };
  const { id: accountId } = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Isolated' });
  const link = client.next('account.login', event => event.accountId === accountId && event.url !== null);
  await client.call('accounts.login', { accountId });
  await link;
  // On Windows the registry drops a pid when its Job Object reports the exit,
  // which a loaded runner delivered after Node's 'close' (codex.test.ts on CI,
  // 2026-10-18). Holding that event back reproduces it; elsewhere it never fires.
  const registry = harness!.core.procs as unknown as { onJobExited(...args: unknown[]): void };
  const onJobExited = registry.onJobExited;
  registry.onJobExited = (...args) => { setTimeout(() => onJobExited.apply(registry, args), 300); };
  try {
    await client.call('accounts.loginCancel', { accountId });
    expect(await client.call('accounts.logins', {})).toEqual([]);
    expect(harness!.core.procs.liveCount(`login:${accountId}`)).toBe(0);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  } finally {
    delete (registry as Partial<typeof registry>).onJobExited;
  }
});

test('a sign-in started again while the cancelled one leaves does not hold up the cancel', async () => {
  process.env['CODEX_FAKE_LOGIN_WAIT'] = '1';
  const client = await startCore();
  await codexAccount(client);
  harness!.core.providers.require('codex-fake').login = { command: ['unused-cli-login'] };
  const { id: accountId } = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Isolated' });
  const link = client.next('account.login', event => event.accountId === accountId && event.url !== null);
  await client.call('accounts.login', { accountId });
  await link;
  // The cancelled login reads as failed before Windows reports its exit, and the
  // client may sign in again at once: that new process is not the cancel's to wait for.
  const registry = harness!.core.procs as unknown as { onJobExited(...args: unknown[]): void };
  const onJobExited = registry.onJobExited;
  registry.onJobExited = (...args) => { setTimeout(() => onJobExited.apply(registry, args), 300); };
  try {
    const failed = client.next('account.login', event => event.accountId === accountId && event.state === 'failed');
    const cancel = client.call('accounts.loginCancel', { accountId });
    await failed;
    const again = client.next('account.login', event => event.accountId === accountId && event.url !== null);
    await client.call('accounts.login', { accountId });
    await again;
    expect(await cancel).toEqual({ ok: true });
    expect(harness!.core.procs.liveCount(`login:${accountId}`)).toBe(1);
  } finally {
    delete (registry as Partial<typeof registry>).onJobExited;
  }
  await client.call('accounts.loginCancel', { accountId });
  expect(harness!.core.procs.liveCount(`login:${accountId}`)).toBe(0);
});
