import { afterEach, expect, test } from 'bun:test';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { shareProfile } from '../src/profile-share.ts';
import type { SubscriptionProxy } from '@boite/contracts';
import { contextAbility, DSH_GATEWAY_ROUTE, dshModels, limitQuotaRoute, matchGatewayProvider, subscriptionProxyOnly, subscriptionProxyServes } from '@boite/contracts';
import { getDriver, setDriver } from '../src/drivers/index.ts';
import { agentEnv } from '../src/providers/resolve.ts';
import { readNativeList } from '../src/providers/saved-catalogs.ts';
import { updaterEnv } from '../src/providers/update-program.ts';
import { PROXY_KEY_ENV, PROXY_URL_ENV } from '../src/subscription-proxy/config.ts';
import { subscriptionProxyEnv } from '../src/subscription-proxy.ts';
import { fixtureDshProvider } from './dsh-harness.ts';
import { startTestCore, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';

let harness: TestCore | undefined;
let gateway: ReturnType<typeof Bun.serve> | undefined;
afterEach(async () => { gateway?.stop(true); gateway = undefined; await harness?.stop(); harness = undefined; });

function config(baseUrl: string, kind: SubscriptionProxy['kind'] = 'douane'): SubscriptionProxy {
  return { enabled: true, kind, baseUrl, dashboardUrl: `${baseUrl.replace(/\/v1\/?$/, '')}/admin/#quotas` };
}

/** A Douane whose `/v1/models` lists `ids`, every other model of the gateway beside the one DeepSeek Harness runs on. */
function douane(ids: () => string[]): string {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (request.method === 'GET' && path === '/v1/models') {
      expect(request.headers.get('Authorization')).toBe('Bearer gateway-key');
      return Response.json({ data: ids().map(id => ({ id, name: `${id} as the gateway names it` })) });
    }
    if (request.method === 'GET' && path === '/v1/quotas') return Response.json({ providers: [] });
    throw new Error(`Unexpected gateway request: ${request.method} ${path}`);
  } });
  return `http://127.0.0.1:${gateway.port}/v1`;
}

test('the shipped descriptor runs one fixed model, behind Douane alone, in a home of its own', async () => {
  harness = await startTestCore();
  const provider = harness.core.providers.require('dsh');
  expect(provider.protocol).toBe('dsh');
  expect(provider.models).toEqual(dshModels());
  expect(provider.models).toEqual([{ id: 'opencode_go/deepseek-v4.1-flash', name: 'DeepSeek V4.1 Flash 1214', default: true,
    effort: { levels: [{ id: 'off', label: 'Off' }, { id: 'low', label: 'Low' }, { id: 'high', label: 'High' }, { id: 'max', label: 'Max' }], default: 'max' } }]);
  expect(provider.isolation?.alwaysIsolated).toBe(true);
  expect(subscriptionProxyOnly(provider)).toBe(true);
  expect(subscriptionProxyServes(provider, 'douane')).toBe(true);
  expect(subscriptionProxyServes(provider, 'cliproxyapi')).toBe(false);
  // An empty executable list advertises an in-process provider, even without a CLI.
  expect(provider.profiles.windows).toBeUndefined();
  // The relay's two variables are unset like every key the CLI would read on its own.
  const linux = provider.profiles.linux!;
  for (const name of ['DEEPSEEK_API_KEY', 'DEEPSEEK_BASE_URL', 'OPENAI_API_KEY', PROXY_URL_ENV, PROXY_KEY_ENV]) expect(linux.unsetEnv).toContain(name);
  expect(linux.isolation).toEqual({ DSH_HOME: '{isolationDir}' });
  expect(provider.hookSources?.map(source => source.path)).toEqual(['hooks/claude.json', 'hooks/codex.json']);
  const source = join(harness.dataDir, 'owner'), account = join(harness.dataDir, 'account');
  mkdirSync(join(source, 'hooks'), { recursive: true });
  mkdirSync(account);
  for (const file of ['claude.json', 'codex.json', 'private']) writeFileSync(join(source, 'hooks', file), '{}');
  expect(shareProfile(account, { ...linux, env: { DSH_HOME: source } }, provider.shared!)).toEqual([]);
  expect(existsSync(join(account, 'hooks', 'private'))).toBe(false);
  for (const file of ['claude.json', 'codex.json']) expect(existsSync(join(account, 'hooks', file))).toBe(true);
  expect(contextAbility(provider)).toMatchObject({ instructions: 'all', mcp: 'all', hooks: 'all', tools: 'subset' });
});

test('without Douane the account is signed out, lists nothing and reads no quota of its own', async () => {
  const url = douane(() => [DSH_GATEWAY_ROUTE]);
  harness = await startTestCore();
  const owner = await harness.connect();
  const provider = fixtureDshProvider(harness);
  const account = await owner.call('accounts.add', { providerId: 'dsh', label: 'DeepSeek' });
  expect(account.status).toBe('unauthenticated');
  expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  expect(await thrown(owner.call('providers.probe', { providerId: 'dsh', accountId: account.id }))).toThrow('runs only through Douane');
  expect(limitQuotaRoute(provider, DSH_GATEWAY_ROUTE, null, false)).toBeNull();

  // CLIProxyAPI does not serve it: the same as no gateway at all.
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(url, 'cliproxyapi'), key: 'gateway-key' });
  expect(harness.core.accounts.require(account.id).status).toBe('unauthenticated');
  expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  expect(await thrown(owner.call('providers.probe', { providerId: 'dsh', accountId: account.id }))).toThrow('runs only through Douane');
});

test('behind Douane it lists its one route, whatever the gateway and the agent add, and no child gets the gateway', async () => {
  let listed = [DSH_GATEWAY_ROUTE, 'opencode_go/kimi-k3', 'codex/gpt-6.2-sol', 'xai/grok-5'];
  const url = douane(() => listed);
  const restore = setDriver('dsh', { ...getDriver('dsh'), probe: async () => ({
    models: [{ id: 'opencode_go/glm-6', name: 'GLM 6' }, { ...dshModels()[0]!, name: 'renamed by the agent' }], probedAt: 1,
  }) });
  try {
    harness = await startTestCore({ settings: { subscriptionProxy: config(url) } });
    const owner = await harness.connect();
    await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(url), key: 'gateway-key' });
    const provider = fixtureDshProvider(harness);
    const account = await owner.call('accounts.add', { providerId: 'dsh', label: 'DeepSeek' });
    expect(account.status).toBe('ok');
    expect((await owner.call('providers.probe', { providerId: 'dsh', accountId: account.id, refresh: true })).models).toEqual(dshModels());
    expect(readNativeList(harness.core, provider.id, account.id)).toBeNull();

    // The two values are for the relay in the core, and nothing else.
    const env = subscriptionProxyEnv(harness.core, provider);
    expect(env).toEqual({ [PROXY_URL_ENV]: url, [PROXY_KEY_ENV]: 'gateway-key' });
    const accountEnv = harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider);
    expect(accountEnv[PROXY_URL_ENV]).toBe(url);
    expect(accountEnv[PROXY_KEY_ENV]).toBe('gateway-key');
    const inherited = { PATH: '/usr/bin', [PROXY_URL_ENV]: 'http://inherited.test/v1', [PROXY_KEY_ENV.toLowerCase()]: 'inherited-key', DEEPSEEK_API_KEY: 'paid-key' };
    const spawned = agentEnv(provider, accountEnv, inherited);
    expect(Object.keys(spawned).filter(name => /SUBSCRIPTION_PROXY|DEEPSEEK_API_KEY/i.test(name))).toEqual([]);
    expect(Object.values(spawned)).not.toContain('gateway-key');
    expect(spawned['PATH']).toBe('/usr/bin');
    expect(spawned['DSH_HOME']).toBe(account.isolationDir!);
    // Another agent still gets them where its own descriptor asks for them.
    const claude = harness.core.providers.require('claude');
    expect(agentEnv(claude, { [PROXY_KEY_ENV]: 'k' }, {})[PROXY_KEY_ENV]).toBe('k');
    // An updater or version read never inherits them from the core's own environment.
    const saved = { url: process.env[PROXY_URL_ENV], key: process.env[PROXY_KEY_ENV] };
    process.env[PROXY_URL_ENV] = 'http://inherited.test/v1';
    process.env[PROXY_KEY_ENV] = 'inherited-key';
    try {
      const updater = updaterEnv('/nonexistent/dsh', {});
      expect(updater[PROXY_URL_ENV]).toBeUndefined();
      expect(updater[PROXY_KEY_ENV]).toBeUndefined();
    } finally {
      for (const [name, value] of [[PROXY_URL_ENV, saved.url], [PROXY_KEY_ENV, saved.key]] as const) {
        if (value === undefined) delete process.env[name];
        else process.env[name] = value;
      }
    }

    // Its quota is Douane's OpenCode Go pool, never the gateway's other subscriptions.
    const route = limitQuotaRoute(provider, DSH_GATEWAY_ROUTE, { kind: 'douane' }, false);
    expect(route?.kind).toBe('gateway');
    const pools = ['xai', 'deepseek', 'opencode_go'].map(providerId => ({ providerId, name: providerId, display: 'accounts' as const, entries: [] }));
    expect(matchGatewayProvider(pools, provider, DSH_GATEWAY_ROUTE)?.providerId).toBe('opencode_go');
    expect(matchGatewayProvider(pools.filter(pool => pool.providerId !== 'opencode_go'), provider, DSH_GATEWAY_ROUTE)).toBeNull();

    // A Douane that stops serving the exact route has nothing to offer it.
    listed = ['opencode_go/deepseek-v4.1', 'deepseek/deepseek-v4.1-flash'];
    expect(await thrown(owner.call('providers.probe', { providerId: 'dsh', accountId: account.id, refresh: true }))).toThrow(DSH_GATEWAY_ROUTE);
  } finally { restore(); }
});
