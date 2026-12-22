import { createHash } from 'node:crypto';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, spyOn, test } from 'bun:test';
import type { ModelInfo } from '@boite/contracts';
import { getDriver, probedModelsOf, setDriver } from '../src/drivers/index.ts';
import { removeDir } from '../src/fs-retry.ts';
import { RETRY_CATALOG_MS, STALE_CATALOG_MS } from '../src/providers/probe.ts';
import { readSavedCatalog, saveCatalog } from '../src/providers/saved-catalogs.ts';
import type { CoreClient } from '../src/client.ts';
import { activeSubscriptionProxy } from '../src/subscription-proxy.ts';
import { startTestCore } from './harness.ts';

const before: ModelInfo[] = [{ id: 'saved', name: 'Saved', default: true, effort: { levels: [{ id: 'high', label: 'High' }], default: 'high' } }];
const after: ModelInfo[] = [{ id: 'fresh', name: 'Fresh', default: true }];

test.each(['claude/claude-fable-5-2', 'claude-fable-5-2'])('a saved Claude catalog retains the historical alias for %s and keeps foreign routes distinct', async id => {
  const core = await startTestCore();
  try {
    const client = await core.connect();
    const account = await client.call('accounts.add', { providerId: 'claude', label: 'Saved Claude routes' });
    saveCatalog(core.core, 'claude', account.id, { models: [
      { id, name: 'Fable' },
      { id: 'openrouter/claude-fable-5-2', name: 'OpenRouter Fable' },
    ], probedAt: 1 });
    expect(readSavedCatalog(core.core, 'claude', account.id)?.models).toEqual([
      { id: 'claude-fable-5-2', name: 'Fable', aliases: [{ id: 'claude/claude-fable-5-2' }] },
      { id: 'openrouter/claude-fable-5-2', name: 'OpenRouter Fable' },
    ]);
  } finally {
    await core.stop();
  }
});

test('another protocol\'s saved list keeps the key it was saved under before pi\'s folder joined it', async () => {
  const core = await startTestCore();
  try {
    const account = await (await core.connect()).call('accounts.add', { providerId: 'claude', label: 'Saved before the folder' });
    const provider = core.core.providers.require('claude');
    const stored = core.core.journal.getAccount(account.id)!;
    const executable = core.core.providers.list().loaded.find(summary => summary.id === 'claude')?.executable ?? null;
    const login = { status: stored.status, identity: stored.identity, isolationDir: stored.isolationDir };
    const context = createHash('sha256').update(JSON.stringify([provider, executable, activeSubscriptionProxy(core.core, provider), login])).digest('base64url');
    core.core.journal.setSetting(`model-catalog:${JSON.stringify(['claude', account.id])}`, { context, models: before, probedAt: 1 });
    expect(readSavedCatalog(core.core, 'claude', account.id)?.models).toEqual(before);
  } finally {
    await core.stop();
  }
});

/** The answer, or null when it did not arrive within `ms`. */
async function answered<T>(promise: Promise<T>, ms: number): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([promise, new Promise<null>(resolve => { timer = setTimeout(() => resolve(null), ms); })]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * A core that probed once, stopped, then a second core on the same data
 * directory whose agent answers when the test says. `held` is what its driver
 * already holds, as a sign-in's or a turn's own session leaves it.
 */
async function restarted(run: (ctx: { client: CoreClient; accountId: string; reads: () => number; answer: () => void }) => Promise<void>, held: ModelInfo[] | null = null): Promise<void> {
  const dataDir = mkdtempSync(join(tmpdir(), 'boite-core-'));
  const restore = setDriver('echo', { ...getDriver('echo'), probe: async () => ({ models: before, probedAt: 1 }) });
  try {
    const first = await startTestCore({ dataDir });
    const account = await (await first.connect()).call('accounts.add', { providerId: 'echo', label: 'Saved list' });
    try {
      expect((await (await first.connect()).call('providers.probe', { providerId: 'echo', accountId: account.id })).models).toEqual(before);
    } finally {
      await first.stop();
    }
    const agent = Promise.withResolvers<void>();
    let reads = 0;
    let read = held;
    // Kept the way every agent's driver keeps what it read.
    setDriver('echo', {
      ...getDriver('echo'),
      probe: async () => {
        if (read !== null) return { models: read, probedAt: 2 };
        reads++;
        await agent.promise;
        read = after;
        return { models: after, probedAt: 2 };
      },
      probedModels: () => read,
      forgetProbes: () => { read = null; },
    });
    const second = await startTestCore({ dataDir });
    try {
      await run({ client: await second.connect(), accountId: account.id, reads: () => reads, answer: () => agent.resolve() });
    } finally {
      agent.resolve();
      await second.stop();
    }
  } finally {
    restore();
    await removeDir(dataDir);
  }
}

test('a Codex or ACP list saved under the older reading of speeds and effort scales is read again', async () => {
  const core = await startTestCore();
  try {
    const client = await core.connect();
    await client.call('providers.setEnabled', { providerId: 'opencode-v2', enabled: true });
    for (const providerId of ['codex', 'opencode-v2']) {
      const account = await client.call('accounts.add', { providerId, label: 'Saved before the scales' });
      const provider = core.core.providers.require(providerId);
      const stored = core.core.journal.getAccount(account.id)!;
      const executable = core.core.providers.list().loaded.find(summary => summary.id === providerId)?.executable ?? null;
      const login = { status: stored.status, identity: stored.identity, isolationDir: stored.isolationDir };
      const context = createHash('sha256').update(JSON.stringify([provider, executable, activeSubscriptionProxy(core.core, provider), login])).digest('base64url');
      core.core.journal.setSetting(`model-catalog:${JSON.stringify([providerId, account.id])}`, { context, models: before, probedAt: 1 });
      expect(readSavedCatalog(core.core, providerId, account.id)).toBeNull();
    }
  } finally {
    await core.stop();
  }
});

test('a restarted core answers the saved model list at once and reads a fresh one behind it', () => restarted(async ({ client, accountId, reads, answer }) => {
  const fresh = client.next('providers.probed', event => event.accountId === accountId, 5000);
  const saved = await answered(client.call('providers.probe', { providerId: 'echo', accountId }), 2000);
  expect(saved?.models).toEqual(before);
  expect(reads()).toBe(1);
  // A resumed turn needs the driver's current effort scale, even if a picker loaded yesterday's list.
  const effort = client.call('providers.probe', { providerId: 'echo', accountId, model: 'saved' });
  // A second look while the agent still starts gets the same list, and no second agent.
  expect((await answered(client.call('providers.probe', { providerId: 'echo', accountId }), 2000))?.models).toEqual(before);
  expect(reads()).toBe(1);
  // A send in the meantime may name a model of the list on screen.
  expect(probedModelsOf('echo', 'echo', accountId)).toEqual(before);
  answer();
  expect((await fresh).models).toEqual(after);
  expect((await effort).models).toEqual(after);
  expect((await client.call('providers.probe', { providerId: 'echo', accountId })).models).toEqual(after);
  expect(reads()).toBe(1);
}));

test('a saved model list shown while a refresh reads is the one model checks accept', () => restarted(async ({ client, accountId, reads, answer }) => {
  // A client with rows of its own asks for a fresh list as the picker opens.
  const refresh = client.call('providers.probe', { providerId: 'echo', accountId, refresh: true });
  const saved = await answered(client.call('providers.probe', { providerId: 'echo', accountId }), 2000);
  expect(saved?.models).toEqual(before);
  expect(probedModelsOf('echo', 'echo', accountId)).toEqual(before);
  answer();
  expect((await refresh).models).toEqual(after);
  expect(reads()).toBe(1);
}));

test('a list the driver already holds after a restart wins over the saved one while one fresh read runs', () => restarted(async ({ client, accountId, reads, answer }) => {
  const session: ModelInfo[] = [{ id: 'session', name: 'From the sign-in', default: true }];
  const fresh = client.next('providers.probed', event => event.accountId === accountId && event.models.some(model => model.id === after[0]!.id), 5000);
  expect((await answered(client.call('providers.probe', { providerId: 'echo', accountId }), 2000))?.models).toEqual(session);
  answer();
  expect((await fresh).models).toEqual(after);
  expect((await client.call('providers.probe', { providerId: 'echo', accountId })).models).toEqual(after);
  expect(reads()).toBe(1);
}, [{ id: 'session', name: 'From the sign-in', default: true }]));

test('a refresh that fails after a restart leaves the saved model list answering at once', () => restarted(async ({ client, accountId }) => {
  const failed = Promise.withResolvers<void>();
  setDriver('echo', { ...getDriver('echo'), probe: async () => { failed.resolve(); throw new Error('the agent did not start'); }, probedModels: () => null });
  expect((await answered(client.call('providers.probe', { providerId: 'echo', accountId }), 2000))?.models).toEqual(before);
  await failed.promise;
  await new Promise(resolve => setTimeout(resolve, 50));
  expect((await answered(client.call('providers.probe', { providerId: 'echo', accountId }), 2000))?.models).toEqual(before);
  expect(probedModelsOf('echo', 'echo', accountId)).toEqual(before);
}));

test('a saved model list row that does not parse is read again from the agent', async () => {
  const restore = setDriver('echo', { ...getDriver('echo'), probe: async () => ({ models: after, probedAt: 1 }) });
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Broken row' });
    harness.core.journal.db.query('INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)').run(`model-catalog:${JSON.stringify(['echo', account.id])}`, '{not json');
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id })).models).toEqual(after);
  } finally {
    restore();
    await harness.stop();
  }
});

test.each(['descriptor', 'sign-in'] as const)('a saved model list read before a %s change waits for the agent', async change => {
  const agent = Promise.withResolvers<void>();
  let reads = 0;
  const restore = setDriver('echo', {
    ...getDriver('echo'),
    probe: async () => { if (++reads > 1) await agent.promise; return { models: reads > 1 ? after : before, probedAt: reads }; },
  });
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Changed descriptor' });
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id })).models).toEqual(before);
    if (change === 'descriptor') {
      // A descriptor change drops every list, the saved one no longer matches.
      harness.core.providers.require('echo').models = [...harness.core.providers.require('echo').models, { id: 'added', name: 'Added' }];
      harness.core.bus.emit('providers.updated', harness.core.providers.list());
    } else {
      // A sign-in under the same identity may still be another account.
      harness.core.accounts.check(account.id, true);
    }
    const probe = client.call('providers.probe', { providerId: 'echo', accountId: account.id });
    expect(await answered(probe, 300)).toBeNull();
    agent.resolve();
    expect((await probe).models).toEqual(after);
  } finally {
    agent.resolve();
    restore();
    await harness.stop();
  }
});

test.each(['age', 'picker'])('a cached list answers at once while a %s refresh reads the new models', async (trigger) => {
  let reads = 0;
  let read: ModelInfo[] | null = null;
  const restore = setDriver('echo', {
    ...getDriver('echo'),
    probe: async () => { reads++; read = reads > 1 ? after : before; return { models: read, probedAt: reads }; },
    probedModels: () => read,
    forgetProbes: () => { read = null; },
  });
  const harness = await startTestCore();
  const clock = spyOn(Date, 'now');
  try {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Old list' });
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id })).models).toEqual(before);
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id })).models).toEqual(before);
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id, model: 'saved' })).models).toEqual(before);
    expect(reads).toBe(1);
    const now = Date.now();
    clock.mockImplementation(() => now + (trigger === 'age' ? STALE_CATALOG_MS : 5 * 60_000) + 1000);
    const fresh = client.next('providers.probed', event => event.accountId === account.id, 5000);
    // The old list answers without waiting for the agent.
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id, revalidate: trigger === 'picker' })).models).toEqual(before);
    await fresh;
    expect(reads).toBe(2);
    expect((await client.call('providers.probe', { providerId: 'echo', accountId: account.id })).models).toEqual(after);
    expect(reads).toBe(2);
  } finally {
    clock.mockRestore();
    restore();
    await harness.stop();
  }
});

test('a background read that failed is not tried again on every answer, only after the retry delay', async () => {
  let reads = 0;
  let read: ModelInfo[] | null = null;
  const tried = Promise.withResolvers<void>();
  const restore = setDriver('echo', {
    ...getDriver('echo'),
    probe: async () => {
      reads++;
      if (reads > 1) { tried.resolve(); throw new Error('the agent did not start'); }
      read = before;
      return { models: before, probedAt: reads };
    },
    probedModels: () => read,
    forgetProbes: () => { read = null; },
  });
  const harness = await startTestCore();
  const clock = spyOn(Date, 'now');
  try {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Failing refresh' });
    const ask = () => client.call('providers.probe', { providerId: 'echo', accountId: account.id });
    expect((await ask()).models).toEqual(before);
    const now = Date.now();
    clock.mockImplementation(() => now + STALE_CATALOG_MS + 1000);
    expect((await ask()).models).toEqual(before);
    await tried.promise;
    await new Promise(resolve => setTimeout(resolve, 50));
    for (let i = 0; i < 3; i++) expect((await ask()).models).toEqual(before);
    expect(reads).toBe(2);
    clock.mockImplementation(() => now + STALE_CATALOG_MS + RETRY_CATALOG_MS + 2000);
    await ask();
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(reads).toBe(3);
  } finally {
    clock.mockRestore();
    restore();
    await harness.stop();
  }
});

test('a refresh asked while a plain read runs reads the agent again after it, never shares its answer', async () => {
  let reads = 0;
  const agent = Promise.withResolvers<void>();
  const restore = setDriver('echo', {
    ...getDriver('echo'),
    probe: async () => { reads++; if (reads === 1) await agent.promise; return { models: reads > 1 ? after : before, probedAt: reads }; },
  });
  const harness = await startTestCore();
  try {
    const client = await harness.connect();
    const account = await client.call('accounts.add', { providerId: 'echo', label: 'Refresh during a read' });
    const plain = client.call('providers.probe', { providerId: 'echo', accountId: account.id });
    const refresh = client.call('providers.probe', { providerId: 'echo', accountId: account.id, refresh: true });
    agent.resolve();
    expect((await plain).models).toEqual(before);
    expect((await refresh).models).toEqual(after);
    expect(reads).toBe(2);
  } finally {
    agent.resolve();
    restore();
    await harness.stop();
  }
});
