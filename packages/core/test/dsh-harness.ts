import { expect } from 'bun:test';
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE, type ContextRequest } from '@boite/contracts';
import { processPlatform } from '../src/platform/index.ts';
import { profileFor } from '../src/providers/resolve.ts';
import { removeDir, startTestCore, type TestCore } from './harness.ts';

/** Give only the fake driver a profile on a host without native isolation. */
export function fixtureDshProvider(h: TestCore) {
  const provider = h.core.providers.require('dsh');
  if (process.platform === 'win32') provider.profiles.windows = { ...provider.profiles.linux! };
  return provider;
}

/** Use only the explicitly supplied program. Never probe a developer's installation or login. */
export async function dshHarness(baseUrl: string, bin?: string, context?: ContextRequest) {
  const subscriptionProxy = { enabled: true, kind: 'douane' as const, baseUrl, dashboardUrl: new URL('/admin/#quotas', baseUrl).href };
  const h = await startTestCore({ settings: { subscriptionProxy, warmProcessMinutes: 5,
    autoCompact: { tokens: 100000, moments: [] }, backgroundCompaction: true } });
  const dir = mkdtempSync(join(tmpdir(), 'dsh-project-'));
  // The fake CLI is an in-repo fixture. It needs no OS sandbox on runners without
  // Landlock. The SDK test exercises the actual boundary with a private canary.
  const isolation = processPlatform.isolateAgent;
  if (!bin) processPlatform.isolateAgent = ({ executable, args }) => ({ command: executable, args });
  const close = async () => {
    if (isolation) processPlatform.isolateAgent = isolation;
    else delete processPlatform.isolateAgent;
    await h.stop();
    await removeDir(dir);
  };
  try {
    const os = profileFor(bin ? h.core.providers.require('dsh') : fixtureDshProvider(h));
    if (!os) throw Error('The installed dsh SDK requires an OS profile with credential isolation');
    os.executable = [{ kind: 'path', value: 'node' }];
    os.launch = { args: [bin ?? join(import.meta.dir, 'fixtures', 'dsh-agent.mjs')] };
    const client = await h.connect();
    await client.call('subscriptionProxy.configure', { subscriptionProxy, key: 'test-core-only' });
    const project = await client.call('projects.add', { path: dir, name: 'dsh' });
    const account = await client.call('accounts.add', { providerId: 'dsh', label: 'Go' });
    expect(account.status).toBe('ok');
    const probe = await client.call('providers.probe', { providerId: 'dsh', accountId: account.id });
    expect(probe.models.map(m => m.id).filter(id => id !== 'default')).toEqual([DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE]);
    expect(probe.models.find(m => m.id === DSH_GATEWAY_ROUTE)?.effort?.default).toBe('max');
    const thread = await client.call('threads.create', { projectId: project.id, accountId: account.id, providerId: 'dsh',
      title: 'DeepSeek test', model: DSH_GATEWAY_ROUTE, effort: 'max', permissionMode: 'default', ...(context ? { context } : {}) });
    const threadId = thread.id;
    await client.call('threads.update', { threadId, title: 'Test thread' });
    await client.call('threads.subscribe', { threadId });
    const last = async () => (await client.call('threads.get', { threadId })).messages.filter(m => m.role === 'assistant').at(-1)!;
    return { h, dir, account, client, threadId, last, close };
  } catch (error) {
    await close();
    throw error;
  }
}

export function gatewayFixture(chat: (request: Request) => Promise<Response>) {
  return Bun.serve({ port: 0, hostname: '127.0.0.1', idleTimeout: 0,
    fetch(req) {
      switch (new URL(req.url).pathname) {
        case '/v1/models': return Response.json({ data: [{ id: DSH_AUTO_MODEL }, { id: DSH_GATEWAY_ROUTE }] });
        case '/v1/chat/completions': return chat(req);
        default: return new Response(null, { status: 404 });
      }
    },
  });
}
