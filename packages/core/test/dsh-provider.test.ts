import { afterEach, expect, test } from 'bun:test';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { shareProfile } from '../src/profile-share.ts';
import type { GatewayQuotaProvider, QuotaWindow, SubscriptionProxy } from '@boite/contracts';
import { contextAbility, defaultTitleModel, DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE, dshModels, gatewayPoolHasRoom, gatewayPoolSpent, limitQuotaRoute, matchGatewayProvider, subscriptionProxyOnly, subscriptionProxyServes } from '@boite/contracts';
import { getDriver, setDriver } from '../src/drivers/index.ts';
import { botDefaultModel, needsModelDiscovery } from '../src/threads/selection.ts';
import { agentEnv } from '../src/providers/resolve.ts';
import { readNativeList } from '../src/providers/saved-catalogs.ts';
import { updaterEnv } from '../src/providers/update-program.ts';
import { PROXY_KEY_ENV, PROXY_URL_ENV } from '../src/subscription-proxy/config.ts';
import { subscriptionProxyEnv } from '../src/subscription-proxy.ts';
import { dshCatalog } from '../src/subscription-proxy/dsh-sources.ts';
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
      return Response.json({ data: ids().map(id => ({ id })) });
    }
    if (request.method === 'GET' && path === '/v1/quotas') return Response.json({ providers: [] });
    throw new Error(`Unexpected gateway request: ${request.method} ${path}`);
  } });
  return `http://127.0.0.1:${gateway.port}/v1`;
}

test('the shipped descriptor offers OpenCode Go, behind Douane alone, in a home of its own', async () => {
  harness = await startTestCore();
  const provider = harness.core.providers.require('dsh');
  expect(provider.protocol).toBe('dsh');
  expect(provider.models).toEqual(dshModels());
  expect(provider.models.map(model => [model.id, model.name, model.default, model.effort?.default])).toEqual([
    ['opencode_go/deepseek-v4.1-flash', 'DeepSeek V4.1 Flash 1214 · OpenCode Go', true, 'max'],
  ]);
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

test('behind Douane it lists the DeepSeek sources, whatever else the gateway and the agent add, and no child gets the gateway', async () => {
  let listed = [DSH_AUTO_MODEL, DSH_GATEWAY_ROUTE, 'mistral/deepseek-v4-1-flash-1017', 'opencode_go/kimi-k3', 'codex/gpt-6.2-sol', 'xai/grok-5'];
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
    expect((await owner.call('providers.probe', { providerId: 'dsh', accountId: account.id, refresh: true })).models.map(model => [model.id, model.name, model.default])).toEqual([
      ['auto/deepseek-flash', 'DeepSeek Flash · Auto', true],
      ['opencode_go/deepseek-v4.1-flash', 'DeepSeek V4.1 Flash · OpenCode Go', false],
      ['mistral/deepseek-v4-1-flash-1017', 'DeepSeek V4.1 Flash 1017 · Mistral', false],
    ]);
    expect(readNativeList(harness.core, provider.id, account.id)).toBeNull();
    // A mochi made without a model takes the gateway's default, not the descriptor's.
    expect(botDefaultModel(provider, account.id)).toBe(DSH_AUTO_MODEL);
    expect(botDefaultModel(provider, 'unread')).toBe(DSH_GATEWAY_ROUTE);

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

    // Its quota is the pool of the source it names, never another subscription's; Auto's is the first of its own.
    const route = limitQuotaRoute(provider, DSH_GATEWAY_ROUTE, { kind: 'douane' }, false);
    expect(route?.kind).toBe('gateway');
    const pools = ['xai', 'mistral', 'opencode_go'].map(providerId => ({ providerId, name: providerId, display: 'accounts' as const, entries: [] }));
    expect(matchGatewayProvider(pools, provider, DSH_GATEWAY_ROUTE)?.providerId).toBe('opencode_go');
    expect(matchGatewayProvider(pools.filter(pool => pool.providerId !== 'opencode_go'), provider, DSH_GATEWAY_ROUTE)).toBeNull();
    expect(matchGatewayProvider(pools, provider, 'opendesign/deepseek-v4.1-flash-1214')).toBeNull();
    expect(matchGatewayProvider(pools, provider, DSH_AUTO_MODEL)?.providerId).toBe('opencode_go');

    // Auto has room while any of its pools has some, and is spent once all are.
    const pool = (providerId: string, usedPercent: number): GatewayQuotaProvider => ({ providerId, name: providerId, entries: [{ id: providerId, label: 'plan', status: 'ready', accounts: 1, error: null,
      windows: [{ id: 'weekly', label: 'Weekly', usedPercent, resetsAt: null }] }] } as unknown as GatewayQuotaProvider);
    const all = { kind: 'gateway' as const, windows: (windows: QuotaWindow[]) => windows };
    const auto = (...used: number[]) => matchGatewayProvider([pool('opendesign', used[0]!), pool('opencode_go', used[1]!), pool('openrouter', 0)], provider, DSH_AUTO_MODEL);
    expect([gatewayPoolHasRoom(auto(100, 40), all), gatewayPoolSpent(auto(100, 40), all)]).toEqual([true, false]);
    expect([gatewayPoolHasRoom(auto(100, 100), all), gatewayPoolSpent(auto(100, 100), all)]).toEqual([false, true]);

    // One kept to a version has room only where that version is served.
    const mistral = [pool('opendesign', 0), pool('mistral', 100)];
    expect(gatewayPoolSpent(matchGatewayProvider(mistral, provider, 'auto/deepseek-v4.1-flash-1017', ['mistral']), all)).toBe(true);
    expect(gatewayPoolSpent(matchGatewayProvider(mistral, provider, 'auto/deepseek-v4.1-flash-1017'), all)).toBe(false);

    // After a restart nothing has read the list yet: a source named outside the picker asks for it.
    expect(needsModelDiscovery(provider, 'unread', 'mistral/deepseek-v4-1-flash-1017', null, null)).toBe(true);
    expect(needsModelDiscovery(provider, 'unread', DSH_AUTO_MODEL, 'max', null)).toBe(true);
    expect(needsModelDiscovery(provider, 'unread', DSH_GATEWAY_ROUTE, 'max', null)).toBe(false);

    // A Douane without a current DeepSeek model has nothing to offer it.
    listed = ['opencode_go/kimi-k3', 'openrouter/deepseek/deepseek-chat-v3-0324'];
    expect(await thrown(owner.call('providers.probe', { providerId: 'dsh', accountId: account.id, refresh: true }))).toThrow('serves no DeepSeek V4 model');
  } finally { restore(); }
});

test('the catalog names each source, keeps its newest checkpoint, and has Auto only when Douane serves it', () => {
  const row = (id: string, name = id, efforts?: string[]) => ({ id, name, raw: { id, ...(efforts ? { reasoning_efforts: efforts } : {}) } });
  const router = [row('openrouter/deepseek/deepseek-v3.2', 'DeepSeek: DeepSeek V3.2'),
    row('openrouter/deepseek/deepseek-v4-pro-0813', 'DeepSeek: DeepSeek V4 Pro 0813', ['max', 'high', 'low', 'none']),
    row('openrouter/deepseek/deepseek-v4-flash-0731', 'DeepSeek: DeepSeek V4 Flash 0731'),
    row('openrouter/deepseek/deepseek-v4.1-flash-1214', 'DeepSeek: DeepSeek V4.1 Flash 1214'),
    row('openrouter/deepseek/deepseek-v4.1-flash', 'DeepSeek: DeepSeek V4.1 Flash'),
    row('openrouter/deepseek/deepseek-v4.1-flash-1214:tee'), row('openrouter/~deepseek/deepseek-flash-latest')];
  const auto = (id: string, name: string, sources: unknown) => ({ id, name, raw: { id, sources } });
  const rows = [auto('auto/deepseek-v4.1-flash-1017', 'DeepSeek V4.1 Flash 1017', ['mistral/deepseek-v4-1-flash-1017']),
    auto(DSH_AUTO_MODEL, 'DeepSeek Flash', ['opendesign/a', 'nexus/a/b', 'nexus/a/c', 'mistral/a']),
    auto('auto/deepseek-v4.1-flash-1214', 'DeepSeek V4.1 Flash 1214', 'unreadable'), ...router, row('mistral/deepseek-v4-1-flash-1017', 'DeepSeek V4.1 Flash 1017'),
    row('opencode_go/deepseek-v4-pro', 'DeepSeek V4 Pro', ['max', 'high']), row('opencode_go/deepseek-v4.1-flash', 'DeepSeek V4.1 Flash 1214'),
    row('nexus/accounts/fireworks/models/deepseek-v4p1-flash-1214', 'DeepSeek V4.1 Flash 1214'),
    row('nexus/accounts/fireworks/routers/deepseek-v4p1-flash-1214-ultrafast', 'DeepSeek V4.1 Flash 1214 Ultra-fast'),
    row('opendesign/deepseek-v4.1-flash-eco'), row('opendesign/kimi-k3')];
  const models = dshCatalog(rows);
  expect(models.map(model => model.name)).toEqual([
    'DeepSeek Flash · Auto', 'DeepSeek V4.1 Flash 1214 · Auto', 'DeepSeek V4.1 Flash 1017 · Auto', 'DeepSeek V4.1 Flash Eco · OpenDesign', 'DeepSeek V4.1 Flash 1214 · Fireworks Nexus',
    'DeepSeek V4.1 Flash 1214 Ultra-fast · Fireworks Nexus', 'DeepSeek V4 Pro · OpenCode Go', 'DeepSeek V4.1 Flash 1214 · OpenCode Go',
    'DeepSeek V4.1 Flash 1017 · Mistral', 'DeepSeek V4 Pro 0813 · OpenRouter', 'DeepSeek V4.1 Flash 1214 · OpenRouter',
  ]);
  expect(models.slice(0, 3).map(model => model.sources)).toEqual([['opendesign', 'nexus', 'mistral'], undefined, ['mistral']]);
  expect(models[6]!.effort).toMatchObject({ levels: [{ id: 'off' }, { id: 'high' }, { id: 'max' }], default: 'max' });
  expect(models[3]!.effort?.levels).toHaveLength(4);
  expect(models.filter(model => model.default).map(model => model.id)).toEqual([DSH_AUTO_MODEL]);
  expect(dshCatalog([row('constructor/deepseek-v4.1-flash', 'DeepSeek V4.1 Flash')])[0]!.name).toBe('DeepSeek V4.1 Flash · Constructor');
  expect(dshCatalog(router).map(model => [model.id, model.default])).toEqual([
    ['openrouter/deepseek/deepseek-v4-pro-0813', false], ['openrouter/deepseek/deepseek-v4.1-flash-1214', true]]);
  // A Douane with dated Autos alone starts on the newest, titles too.
  const dated = dshCatalog([...router, row('auto/deepseek-v4.1-flash-1214'), row('auto/deepseek-v4.1-flash-1228'), row(DSH_GATEWAY_ROUTE)]);
  expect(dated.slice(0, 2).map(model => [model.name, model.default])).toEqual([['DeepSeek V4.1 Flash 1228 · Auto', true], ['DeepSeek V4.1 Flash 1214 · Auto', false]]);
  expect(defaultTitleModel({ id: 'dsh', protocol: 'dsh' }, dated)).toBe('auto/deepseek-v4.1-flash-1228');
  // Without Auto, the default is a Flash of the first source that has one, its plain one if listed, and never a Pro.
  const start = (...ids: string[]) => dshCatalog([...router, ...ids.map(id => row(id))]).find(model => model.default)?.id;
  expect(start('nexus/accounts/fireworks/routers/deepseek-v4p1-flash-1214-ultrafast')).toBe('nexus/accounts/fireworks/routers/deepseek-v4p1-flash-1214-ultrafast');
  expect(start('opencode_go/deepseek-v4.1-flash-fast', DSH_GATEWAY_ROUTE)).toBe(DSH_GATEWAY_ROUTE);
  expect(dshCatalog([row('opencode_go/deepseek-v4-pro')]).some(model => model.default)).toBe(false);

  // Titles follow: Auto, else the Flash of a subscription, never one billed per token.
  const title = (listed: readonly { id: string }[]) => defaultTitleModel({ id: 'dsh', protocol: 'dsh' }, listed);
  expect(title(models)).toBe(DSH_AUTO_MODEL);
  expect(title(dshCatalog([...router, row('mistral/deepseek-v4-1-flash-1017')]))).toBe('mistral/deepseek-v4-1-flash-1017');
  expect(title(dshCatalog(router))).toBe(DSH_GATEWAY_ROUTE);
});
