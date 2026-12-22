import { afterEach, expect, test } from 'bun:test';
import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { ModelInfo, SubscriptionProxy } from '@boite/contracts';
import { checkSettingsPatch, subscriptionProxyServes } from '@boite/contracts';
import { connect } from '../src/client.ts';
import { getDriver, probedModelsOf, setDriver } from '../src/drivers/index.ts';
import { readNativeList, saveCatalog } from '../src/providers/saved-catalogs.ts';
import { childEnv } from '../src/drivers/claude/query.ts';
import { agentEnv } from '../src/providers/resolve.ts';
import { mergeProxyModels, proxyKeyRevision, readSubscriptionProxyModels, subscriptionProxyCodexArgs, subscriptionProxyEnv } from '../src/subscription-proxy.ts';
import { fillModelCapabilities, modelCapabilities } from '../src/drivers/model-capabilities.ts';
import { openCodeSpeedModel } from '../src/subscription-proxy/opencode.ts';
import { startTestCore, waitFor, type TestCore } from './harness.ts';
import { thrown } from './settle.ts';
import { countEvents } from './event-count.ts';

let harness: TestCore | undefined;
let gateway: ReturnType<typeof Bun.serve> | undefined;
afterEach(async () => { gateway?.stop(true); gateway = undefined; await harness?.stop(); harness = undefined; });

function config(baseUrl: string, kind: SubscriptionProxy['kind'] = 'douane'): SubscriptionProxy {
  return { enabled: true, kind, baseUrl, dashboardUrl: `${baseUrl.replace(/\/v1\/?$/, '')}/admin/#quotas` };
}

test('proxy URLs reject credential channels and retain the dashboard route', () => {
  for (const baseUrl of ['https://name:password@proxy.test', 'https://proxy.test?key=secret', 'file:///C:/proxy', 'https://proxy.test/#token']) {
    expect(checkSettingsPatch({ subscriptionProxy: config(baseUrl) }).ok).toBe(false);
  }
  expect(checkSettingsPatch({ subscriptionProxy: config('http://127.0.0.1:8317/v1/') })).toMatchObject({ ok: true, patch: { subscriptionProxy: { baseUrl: 'http://127.0.0.1:8317/v1', dashboardUrl: 'http://127.0.0.1:8317/admin/#quotas' } } });
  expect(checkSettingsPatch({ subscriptionProxy: config('http://gateway.lan:8787') }).ok).toBe(true);
});

test('Muse uses only an observed native Meta subscription and restores its own login otherwise', async () => {
  let meta = false;
  let routes: 'missing' | 'html' | 'error' | 'catalog-only' | 'native' = 'missing';
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/muse-code/models') {
      if (routes === 'missing') return new Response('Missing', { status: 404 });
      if (routes === 'html') return new Response('<html>Dashboard</html>');
      if (routes === 'error') return new Response('Temporary failure', { status: 503 });
      return Response.json({ data: [{ id: 'muse-spark-1.3', metadata: { 'muse-code': { name: 'Muse Spark 1.3' } } }] });
    }
    if (path === '/muse-code/responses') return new Response(null, { status: routes === 'native' ? 405 : 404, headers: routes === 'native' ? { Allow: 'POST' } : {} });
    return Response.json({ providers: [{ provider: meta ? 'meta' : 'opencode_go', name: 'Muse', entries: [
      { id: 'seat', label: 'Subscription', accounts: 1, status: 'ready', windows: [], credits: [] },
    ] }] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const owner = await harness.connect();
  const account = await owner.call('accounts.add', { providerId: 'muse', label: 'Native Muse' });
  const provider = harness.core.providers.require('muse');
  const nativeEnv = harness.core.accounts.accountEnv(account, provider);
  expect(account.status).toBe('unauthenticated');
  await owner.call('subscriptionProxy.quotas', { refresh: true });
  expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  meta = true;
  for (const mode of ['missing', 'html', 'error', 'catalog-only'] as const) {
    routes = mode;
    await owner.call('subscriptionProxy.quotas', { refresh: true });
    expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('unauthenticated');
    expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  }
  routes = 'native';
  await owner.call('subscriptionProxy.quotas', { refresh: true });
  expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('ok');
  const env = harness.core.accounts.accountEnv(account, provider);
  expect(env.META_API_KEY).toBe('boite-subscription-proxy');
  expect(env.XDG_CONFIG_HOME).not.toBe(nativeEnv.XDG_CONFIG_HOME);
  const settings = JSON.parse(await Bun.file(join(env.XDG_CONFIG_HOME!, 'muse', 'settings.json')).text());
  expect(settings).toEqual({ schema_version: 1, endpoint_transport: { base_url: `http://127.0.0.1:${gateway.port}/muse-code`, auth: 'bearer' } });
  expect(JSON.stringify(settings)).not.toContain(env.META_API_KEY!);
  expect(agentEnv(provider, env).META_API_KEY).toBe(env.META_API_KEY);
  expect(existsSync(join(account.isolationDir!, 'muse', 'auth.json'))).toBe(false);
  expect(await readSubscriptionProxyModels(harness.core, provider)).toBeNull();
  meta = false;
  await owner.call('subscriptionProxy.quotas', { refresh: true });
  expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('unauthenticated');
  expect(harness.core.accounts.accountEnv(account, provider)).toEqual(nativeEnv);
  meta = true;
  await owner.call('subscriptionProxy.quotas', { refresh: true });
  await owner.call('subscriptionProxy.setEnabled', { enabled: false });
  expect(harness.core.accounts.accountEnv(account, provider)).toEqual(nativeEnv);
});

test('the first Muse probe discovers Meta before capturing its account revision', async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    if (new URL(request.url).pathname === '/muse-code/models') return Response.json({ data: [{ id: 'muse-spark-1.3', metadata: { 'muse-code': { name: 'Muse Spark 1.3' } } }] });
    if (new URL(request.url).pathname === '/muse-code/responses') return new Response(null, { status: 405, headers: { Allow: 'POST' } });
    return Response.json({ providers: [{ provider: 'meta', entries: [
      { id: 'native', label: 'Native subscription', status: 'ready', windows: [], credits: [] },
    ] }] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const owner = await harness.connect();
  const provider = harness.core.providers.require('muse');
  for (const profile of Object.values(provider.profiles)) {
    profile.executable = [{ kind: 'file', value: process.execPath }];
    profile.launch = { args: [join(import.meta.dir, 'fixtures', 'muse-server.ts')] };
  }
  const account = await owner.call('accounts.add', { providerId: 'muse', label: 'Gateway Muse' });
  expect(account.status).toBe('unauthenticated');
  const { models } = await owner.call('providers.probe', { providerId: 'muse', accountId: account.id });
  expect(models.some(model => model.id === 'muse-spark-1.3')).toBe(true);
  expect(harness.core.accounts.require(account.id).status).toBe('ok');
});

test('configuration and private key roll back together without leaking to events, snapshots, errors or logs', async () => {
  const previous = config('http://gateway.lan:8787');
  const next = config('https://gateway.test');
  const oldKey = 'previous-private-proxy-token', newKey = 'replacement-private-proxy-token';
  harness = await startTestCore({ settings: { subscriptionProxy: previous } });
  const owner = await harness.connect();
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: previous, key: oldKey });
  const broadcasts: unknown[] = [];
  const errors: unknown[] = [];
  const off = owner.on('settings.updated', value => broadcasts.push(value));
  const db = harness.core.journal.db;
  const envKey = () => subscriptionProxyEnv(harness!.core, harness!.core.providers.require('claude')).ANTHROPIC_AUTH_TOKEN;
  const events = countEvents(harness.core.journal, 'settings.changed');
  const revision = () => proxyKeyRevision(harness!.core);
  const first = revision();
  try {
    for (const [name, operation, condition, key] of [
      ['config', 'INSERT', "NEW.key = 'settings'", newKey],
      ['config_clear', 'INSERT', "NEW.key = 'settings'", null],
      ['key', 'INSERT', "NEW.key = 'subscription-proxy-key'", newKey],
      ['clear', 'DELETE', "OLD.key = 'subscription-proxy-key'", null],
    ] as const) {
      db.exec(`CREATE TRIGGER refuse_proxy_${name} BEFORE ${operation} ON settings WHEN ${condition} BEGIN SELECT RAISE(ABORT, 'forced persistence refusal'); END`);
      let failure: Error | undefined;
      try { await owner.call('subscriptionProxy.configure', { subscriptionProxy: next, key }); }
      catch (error) { failure = error as Error; errors.push({ ...error as object, message: failure.message }); }
      expect(failure?.message).toBe('Subscription proxy configuration could not be saved');
      expect((await owner.call('settings.get', {})).subscriptionProxy).toEqual(previous);
      expect(envKey()).toBe(oldKey);
      expect(revision()).toBe(first);
      expect(countEvents(harness.core.journal, 'settings.changed')).toBe(events);
      expect(broadcasts).toEqual([]);
      db.exec(`DROP TRIGGER refuse_proxy_${name}`);
    }
    const saved = await owner.call('subscriptionProxy.configure', { subscriptionProxy: next, key: newKey });
    expect(saved.subscriptionProxy).toEqual(next);
    expect(envKey()).toBe(newKey);
    // The key's revision moves with the key in use, and only then.
    const second = revision();
    expect(second === null || second === first).toBe(false);
    await owner.call('subscriptionProxy.configure', { subscriptionProxy: next });
    await owner.call('subscriptionProxy.configure', { subscriptionProxy: next, key: newKey });
    expect(envKey()).toBe(newKey);
    expect(revision()).toBe(second);
    expect(await thrown(owner.call('subscriptionProxy.configure', { subscriptionProxy: next, key: `${newKey}\n` }))).toThrow('without whitespace');
    expect(envKey()).toBe(newKey);
    const publicData = JSON.stringify({ saved, settings: await owner.call('settings.get', {}), broadcasts, errors,
      events: db.query('SELECT payload FROM events').all(), logs: await owner.call('core.logs', {}) });
    for (const key of [oldKey, newKey]) expect(publicData).not.toContain(key);
    await owner.call('subscriptionProxy.configure', { subscriptionProxy: next, key: null });
    expect(envKey()).toBe('boite-subscription-proxy');
    expect(revision()).not.toBe(second);
  } finally { off(); }
});

test('real RPC discovers gateway models, separates the key and restores native accounts when disabled', async () => {
  const auth: string[] = [], paths: string[] = [];
  let nativeCatalog = false;
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    auth.push(request.headers.get('authorization') ?? ''); paths.push(new URL(request.url).pathname);
    if (paths.at(-1) === '/v1/codex/models') {
      expect(request.method).toBe('HEAD');
      return nativeCatalog ? Response.json({ models: [] }) : new Response(null, { status: 404 });
    }
    return Response.json({ data: [
      { id: 'pooled-claude', name: 'Claude pool', supported_endpoint_types: ['anthropic'] },
      { id: 'codex/gpt-6.1-sol', name: 'Codex pool', supported_endpoint_types: ['openai-response'],
        thinking: { levels: ['low', 'high', 'xhigh'] }, defaultReasoningEffort: 'xhigh' },
      { id: 'pooled-claude', supported_endpoint_types: ['anthropic'] },
    ] });
  } });
  harness = await startTestCore();
  const owner = await harness.connect();
  // A switch with nothing behind it would route agents to an empty address.
  expect(await thrown(owner.call('subscriptionProxy.setEnabled', { enabled: true }))).toThrow('no subscription proxy is configured');
  const claude = await owner.call('accounts.add', { providerId: 'claude', label: 'Proxy Claude' });
  const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Proxy Codex' });
  // Native login detection differs by platform; disabling restores the original status.
  const nativeClaudeStatus = harness.core.accounts.require(claude.id).status;
  const key = 'subscription-proxy-test-token';
  const proxy = config(`http://127.0.0.1:${gateway.port}/v1`);
  const saved = await owner.call('subscriptionProxy.configure', { subscriptionProxy: proxy, key });
  expect(JSON.stringify(saved)).not.toContain(key);
  expect(JSON.stringify(await owner.call('settings.get', {}))).not.toContain(key);
  expect(harness.core.accounts.require(claude.id).status).toBe('ok');
  const a = await owner.call('providers.probe', { providerId: 'claude', accountId: claude.id });
  const b = await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id });
  expect(a.models).toEqual([{ id: 'pooled-claude', name: 'Claude pool', default: true }]);
  expect(b.models).toEqual([{ id: 'codex/gpt-6.1-sol', name: 'Codex pool', default: true,
    effort: { levels: [{ id: 'low', label: 'Low' }, { id: 'high', label: 'High' }, { id: 'xhigh', label: 'Extra high' }], default: 'xhigh' } }]);
  expect(paths).toEqual(['/v1/models', '/v1/models']);
  expect(auth).toEqual([`Bearer ${key}`, `Bearer ${key}`]);
  const claudeEnv = subscriptionProxyEnv(harness.core, harness.core.providers.require('claude'));
  expect(claudeEnv.ANTHROPIC_BASE_URL).toBe(`http://127.0.0.1:${gateway.port}`);
  expect(claudeEnv.ANTHROPIC_AUTH_TOKEN).toBe(key);
  expect(claudeEnv.ANTHROPIC_API_KEY).toBe('');
  // Through the gateway, Claude Code keeps its subscription behavior: tool search, 1h cache, fast mode.
  expect(claudeEnv).toMatchObject({ _CLAUDE_CODE_ASSUME_FIRST_PARTY_BASE_URL: '1', CLAUDE_CODE_PROMPT_CACHE_TTL: '1h', CLAUDE_CODE_SKIP_FAST_MODE_ORG_CHECK: '1' });
  expect(childEnv(claudeEnv).CLAUDE_CODE_PROMPT_CACHE_TTL).toBe('1h');
  const codexEnv = subscriptionProxyEnv(harness.core, harness.core.providers.require('codex'));
  const catalogArg = `model_providers.boite_subscription_proxy.model_catalog_url="http://127.0.0.1:${gateway.port}/v1/codex/models"`;
  const routeArg = 'model_providers.boite_subscription_proxy.http_headers={"x-douane-model-catalog"="codex"}';
  expect(await subscriptionProxyCodexArgs(['app-server'], codexEnv)).not.toContain(catalogArg);
  nativeCatalog = true;
  const args = await subscriptionProxyCodexArgs(['app-server'], codexEnv);
  expect(args.join(' ')).not.toContain(key);
  expect(args).toContain('model_providers.boite_subscription_proxy.wire_api="responses"');
  expect(args).toContain('model_providers.boite_subscription_proxy.supports_websockets=true');
  expect(args).toContain(catalogArg);
  expect(args).toContain(routeArg);
  expect(paths.slice(-2)).toEqual(['/v1/codex/models', '/v1/codex/models']);
  expect(auth.slice(-2)).toEqual([`Bearer ${key}`, `Bearer ${key}`]);
  // Douane answers for the limits; this machine's own logins are not listed beside it.
  const quotas = await owner.call('quotas.list', { refresh: true });
  expect(quotas.some(row => row.accountId === claude.id || row.accountId === codex.id)).toBe(false);
  expect(paths).toContain('/v1/quotas');
  const { grant } = await owner.call('pairing.grant', {});
  const phone = await connect(harness.url, '', { grant, client: { name: 'pwa', version: 'test' } });
  try {
    expect((await phone.call('settings.get', {})).subscriptionProxy).toEqual(proxy);
    expect(await thrown(phone.call('subscriptionProxy.configure', { subscriptionProxy: proxy, key: null }))).toThrow('owner');
    expect((await phone.call('providers.probe', { providerId: 'codex', accountId: codex.id })).models).toEqual(b.models);
    // The phone switches the owner's gateway off, and only that: the address and key stay.
    expect(await thrown(phone.call('subscriptionProxy.setEnabled', { enabled: 'no' as unknown as boolean }))).toThrow('boolean');
    expect((await phone.call('subscriptionProxy.setEnabled', { enabled: false })).subscriptionProxy).toEqual({ ...proxy, enabled: false });
  } finally { phone.close(); }
  expect(subscriptionProxyEnv(harness.core, harness.core.providers.require('codex'))).toEqual({});
  expect(probedModelsOf('codex-appserver', 'codex', codex.id)).toBeNull();
  expect(harness.core.accounts.require(claude.id).status).toBe(nativeClaudeStatus);
  expect((await owner.call('quotas.list', {})).some(row => row.accountId === claude.id)).toBe(true);
  // Back on with the key the owner saved.
  await owner.call('subscriptionProxy.setEnabled', { enabled: true });
  expect(subscriptionProxyEnv(harness.core, harness.core.providers.require('claude')).ANTHROPIC_AUTH_TOKEN).toBe(key);
});

test('a gateway that translates every model keeps proprietary models in their own harness', async () => {
  const anyApi = ['anthropic', 'openai', 'openai-response'];
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: ['claude/claude-opus-5-5', 'codex/gpt-6-sol', 'codex/codex-auto-review', 'antigravity/claude-sonnet-5-5-high',
      'antigravity/gemini-3-flash', 'antigravity/gpt-oss-120b-medium', 'xai/grok-5', 'muse/muse-code', 'kimi/kimi-k2',
      'qwen/qwen3-gptq', 'codex/o5', 'codex/computer-use-preview', 'claude/default', 'claude/kimi-k2', 'codex/qwen3-coder',
      'meta/llama-4-maverick']
      .map(id => ({ id, supported_endpoint_types: anyApi })) });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const owner = await harness.connect();
  const claude = await owner.call('accounts.add', { providerId: 'claude', label: 'Gateway Claude' });
  const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway Codex' });
  const ids = async (providerId: 'claude' | 'codex', accountId: string) =>
    (await owner.call('providers.probe', { providerId, accountId })).models.map(model => model.id);
  expect(await ids('claude', claude.id)).toEqual(['claude-opus-5-5', 'kimi/kimi-k2', 'qwen/qwen3-gptq', 'claude/default',
    'claude/kimi-k2', 'codex/qwen3-coder', 'meta/llama-4-maverick']);
  expect(await ids('codex', codex.id)).toEqual(['codex/gpt-6-sol', 'codex/codex-auto-review', 'kimi/kimi-k2', 'qwen/qwen3-gptq', 'codex/o5',
    'codex/computer-use-preview', 'claude/kimi-k2', 'codex/qwen3-coder', 'meta/llama-4-maverick']);
});

test("Antigravity's models, Claude's routed there included, and Gemini are offered to no harness but Antigravity", async () => {
  // Google bans an account used outside Antigravity: a gateway that translates them to every API still keeps them there.
  const anyApi = ['anthropic', 'openai', 'openai-response'];
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [
      ...['antigravity/claude-opus-5-5-high', 'antigravity/gemini-3-flash', 'gemini/gemini-3-pro', 'google/gemini-3-flash-lite',
        'claude/claude-opus-5-5', 'codex/gpt-6-sol', 'kimi/kimi-k2'].map(id => ({ id, supported_endpoint_types: anyApi })),
      // An older catalog without endpoint metadata does not carry them across either.
      { id: 'antigravity/claude-sonnet-5' }, { id: 'antigravity/gemini-legacy' },
    ] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const owner = await harness.connect();
  const offered = async (providerId: 'claude' | 'codex' | 'opencode' | 'opencode-v2') => {
    if (providerId.startsWith('opencode')) await owner.call('providers.setEnabled', { providerId, enabled: true });
    const account = await owner.call('accounts.add', { providerId, label: `Gateway ${providerId}` });
    return (await owner.call('providers.probe', { providerId, accountId: account.id })).models.map(model => model.id);
  };
  expect(await offered('claude')).toEqual(['claude-opus-5-5', 'kimi/kimi-k2']);
  expect(await offered('codex')).toEqual(['codex/gpt-6-sol', 'kimi/kimi-k2']);
  for (const providerId of ['opencode', 'opencode-v2'] as const) {
    expect(await offered(providerId)).toEqual(['douane/kimi/kimi-k2']);
    // Nor does a catalog OpenCode was offered before, still stored for its next spawn.
    harness.core.journal.setSetting('subscription-proxy-opencode-models', [{ id: 'antigravity/gemini-3-flash', name: 'Gemini' }, { id: 'kimi/kimi-k2', name: 'Kimi' }]);
    const injected = JSON.parse(subscriptionProxyEnv(harness.core, harness.core.providers.require(providerId))['OPENCODE_CONFIG_CONTENT']!);
    expect(Object.keys(injected[providerId === 'opencode' ? 'provider' : 'providers'].douane.models)).toEqual(['kimi/kimi-k2']);
  }
});

for (const providerId of ['opencode', 'opencode-v2'] as const) test(`${providerId} takes the gateway with its own config schema and none of Antigravity's models`, async () => {
  const anyApi = ['anthropic', 'openai', 'openai-response'];
  const sent: { key: string | null } = { key: null };
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    sent.key = request.headers.get('authorization');
    return Response.json({ data: [
      ...['claude/claude-opus-5-5', 'codex/gpt-6-sol', 'antigravity/claude-sonnet-5-5-high', 'antigravity/gemini-3-flash',
        'antigravity/gpt-oss-120b-medium', 'xai/grok-5', 'opencode_go/grok-code-fast', 'muse/muse-code', 'opencode_go/kimi-k3',
        'codex/o5', 'claude/default', 'codex/qwen3-coder'].map(id => ({ id, name: `Name of ${id}`, supported_endpoint_types: anyApi })),
      // A model the gateway only answers over Messages has no Chat Completions route for OpenCode to call.
      { id: 'kimi/messages-only', supported_endpoint_types: ['anthropic'] },
      // A legacy catalog that says nothing of its APIs is taken at its word, Antigravity's models aside.
      { id: 'kimi/kimi-legacy' },
      { id: 'antigravity/claude-unadvertised' },
      { id: 'antigravity/gemini-legacy' },
      // An id that could not be a key of OpenCode's configuration is left out rather than written into it.
      { id: 'bad id"}', supported_endpoint_types: anyApi },
    ] });
  } });
  const url = `http://127.0.0.1:${gateway.port}/v1`;
  harness = await startTestCore({ settings: { subscriptionProxy: config(url) } });
  const owner = await harness.connect();
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(url), key: 'gateway-key' });
  await owner.call('providers.setEnabled', { providerId, enabled: true });
  // The gateway is the login: no sign-in of OpenCode's own is asked for.
  const account = await owner.call('accounts.add', { providerId, label: 'Gateway OpenCode' });
  expect(account.status).toBe('ok');

  // No OpenCode on a test machine: its own list is missing, the gateway's stands alone.
  const { models } = await owner.call('providers.probe', { providerId, accountId: account.id });
  expect(sent.key).toBe('Bearer gateway-key');
  // Antigravity's models, whatever their family, stay in Antigravity.
  expect(models.map(model => model.id)).toEqual(['douane/muse/muse-code', 'douane/opencode_go/kimi-k3', 'douane/codex/qwen3-coder',
    'douane/kimi/kimi-legacy']);
  expect(models[0]).toEqual({ id: 'douane/muse/muse-code', name: 'Name of muse/muse-code' });

  const provider = harness.core.providers.require(providerId);
  const collection = providerId === 'opencode' ? 'provider' : 'providers';
  const original = JSON.parse(Object.values(provider.profiles)[0]!.env!['OPENCODE_CONFIG_CONTENT']!);
  expect(original).toEqual(providerId === 'opencode'
    ? { permission: { task: 'deny' } }
    : { permissions: [{ action: 'subagent', resource: '*', effect: 'deny' }] });
  const base = { ...original, [collection]: { existing: { name: 'Existing provider' } } };
  for (const profile of Object.values(provider.profiles)) profile.env = { ...profile.env, OPENCODE_CONFIG_CONTENT: JSON.stringify(base) };
  const env = subscriptionProxyEnv(harness.core, provider);
  expect(Object.keys(env).sort()).toEqual(['BOITE_SUBSCRIPTION_PROXY_KEY', 'BOITE_SUBSCRIPTION_PROXY_PREFIX', 'OPENCODE_CONFIG_CONTENT']);
  expect(env['BOITE_SUBSCRIPTION_PROXY_KEY']).toBe('gateway-key');
  expect(env['BOITE_SUBSCRIPTION_PROXY_PREFIX']).toBe('douane/');
  // The key is named, never written: OpenCode reads it from its environment.
  expect(env['OPENCODE_CONFIG_CONTENT']).not.toContain('gateway-key');
  const catalog = {
    'muse/muse-code': { name: 'Name of muse/muse-code' },
    'opencode_go/kimi-k3': { name: 'Name of opencode_go/kimi-k3' },
    'codex/qwen3-coder': { name: 'Name of codex/qwen3-coder' },
    'kimi/kimi-legacy': { name: 'kimi/kimi-legacy' },
  };
  const integration = providerId === 'opencode' ? {
    npm: '@ai-sdk/openai-compatible', name: 'Douane',
    options: { baseURL: url, apiKey: '{env:BOITE_SUBSCRIPTION_PROXY_KEY}' }, models: catalog,
  } : {
    package: '@opencode/ai/providers/openai-compatible', name: 'Douane',
    settings: { baseURL: url }, env: ['BOITE_SUBSCRIPTION_PROXY_KEY'], models: catalog,
  };
  expect(JSON.parse(env['OPENCODE_CONFIG_CONTENT']!)).toEqual({
    ...base, [collection]: { existing: { name: 'Existing provider' }, douane: integration },
  });
  // OpenCode 2's own background compaction follows the setting, beside the gateway, and is written off too; version 1 has none.
  const withBackground = (on: boolean) => providerId === 'opencode'
    ? JSON.parse(env['OPENCODE_CONFIG_CONTENT']!)
    : { ...JSON.parse(env['OPENCODE_CONFIG_CONTENT']!), experimental: { background_compaction: on } };
  // The account's whole environment carries it, over the descriptor's own inline configuration.
  expect(JSON.parse(harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider)['OPENCODE_CONFIG_CONTENT']!)).toEqual(withBackground(false));
  await owner.call('settings.set', { backgroundCompaction: true });
  expect(JSON.parse(harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider)['OPENCODE_CONFIG_CONTENT']!)).toEqual(withBackground(true));
  await owner.call('settings.set', { compactionByType: {
    subagent: { autoCompact: null, backgroundCompaction: false },
    bot: { autoCompact: null, backgroundCompaction: true },
  } });
  const accounts = harness.core.accounts;
  const accountEnv = (thread: { parentThreadId?: string; agentSessionId?: string }) =>
    JSON.parse(accounts.accountEnv(accounts.require(account.id), provider, thread)['OPENCODE_CONFIG_CONTENT']!);
  expect(accountEnv({ parentThreadId: 'parent' })).toEqual(withBackground(false));
  expect(accountEnv({ agentSessionId: 'bot' })).toEqual(withBackground(true));
  // A bot's delegated child uses the child policy even if both markers are present.
  expect(accountEnv({ agentSessionId: 'bot', parentThreadId: 'parent' })).toEqual(withBackground(false));
  await owner.call('settings.set', { backgroundCompaction: false, compactionByType: {} });

  // Off, the descriptor's configuration is all that is left, and the account answers for itself again.
  await owner.call('settings.set', { subscriptionProxy: { ...config(url), enabled: false } });
  expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  expect(JSON.parse(harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider)['OPENCODE_CONFIG_CONTENT']!))
    .toEqual(providerId === 'opencode' ? base : { ...base, experimental: { background_compaction: false } });
  // No login of its own: it still runs OpenCode's free models.
  expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('unknown');
  // Sharing ACP does not opt other agents into OpenCode's gateway configuration.
  await owner.call('settings.set', { subscriptionProxy: config(url, 'cliproxyapi') });
  const switched = JSON.parse(subscriptionProxyEnv(harness.core, provider)['OPENCODE_CONFIG_CONTENT']!);
  expect(switched[collection].cliproxyapi.models).toEqual(catalog);
  expect(switched[collection].douane).toBeUndefined();
  expect(subscriptionProxyEnv(harness.core, harness.core.providers.require('antigravity'))).toEqual({});
});

for (const providerId of ['opencode', 'opencode-v2'] as const) test(`${providerId} reads a gateway catalog too large for one environment string from a file`, async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => Response.json({ data: [] }) });
  const url = `http://127.0.0.1:${gateway.port}/v1`;
  harness = await startTestCore({ settings: { subscriptionProxy: config(url) } });
  const owner = await harness.connect();
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(url), key: 'gateway-key' });
  await owner.call('providers.setEnabled', { providerId, enabled: true });
  const account = await owner.call('accounts.add', { providerId, label: 'Gateway OpenCode' });
  const provider = harness.core.providers.require(providerId);
  const collection = providerId === 'opencode' ? 'provider' : 'providers';
  const original = JSON.parse(Object.values(provider.profiles)[0]!.env!['OPENCODE_CONFIG_CONTENT']!);
  // A real gateway's size: hundreds of models, each with its efforts and a twin per speed tier.
  harness.core.journal.setSetting('subscription-proxy-opencode-models', Array.from({ length: 800 }, (_, i) => ({
    id: `openrouter/vendor-${i}/model-${i}`, name: `Model ${i}`, reasoning: true, efforts: ['low', 'medium', 'high'],
    speeds: ['priority', 'flex'], limit: { context: 200_000, output: 32_000 },
  })));
  const env = harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider);
  // Linux refuses to start a program with one environment string over 128 KiB (E2BIG).
  for (const value of Object.values(env)) expect(value.length).toBeLessThan(128 * 1024);
  if (process.platform !== 'win32') expect(Bun.spawnSync(['true'], { env }).exitCode).toBe(0);
  // The catalog sits where the account's OpenCode reads its configuration, under a name it never loads unasked.
  const file = env['OPENCODE_CONFIG']!;
  expect(env['XDG_CONFIG_HOME']).toStartWith(harness.core.dataDir);
  expect(file).toBe(join(env['XDG_CONFIG_HOME']!, 'opencode', `boite-gateway-${providerId}-douane.json`));
  const text = readFileSync(file, 'utf8');
  expect(text).not.toContain('gateway-key');
  // Only the models move: OpenCode merges them into the gateway's block.
  const spilled = JSON.parse(text);
  expect(Object.keys(spilled)).toEqual([collection]);
  expect(Object.keys(spilled[collection])).toEqual(['douane']);
  expect(Object.keys(spilled[collection].douane)).toEqual(['models']);
  const models = spilled[collection].douane.models;
  expect(Object.keys(models)).toHaveLength(2400);
  expect(models['openrouter/vendor-7/model-7@flex']).toMatchObject(providerId === 'opencode'
    ? { id: 'openrouter/vendor-7/model-7', options: { service_tier: 'flex' } }
    : { modelID: 'openrouter/vendor-7/model-7', body: { service_tier: 'flex' } });
  // The gateway's address and key stay inline, above anything a project's opencode.json could set, with the rest the drivers still edit.
  const inline = JSON.parse(env['OPENCODE_CONFIG_CONTENT']!);
  expect(inline[collection].douane).toEqual(providerId === 'opencode'
    ? { npm: '@ai-sdk/openai-compatible', name: 'Douane', options: { baseURL: url, apiKey: '{env:BOITE_SUBSCRIPTION_PROXY_KEY}' } }
    : { package: '@opencode/ai/providers/openai-compatible', name: 'Douane', settings: { baseURL: url }, env: ['BOITE_SUBSCRIPTION_PROXY_KEY'] });
  const { [collection]: gatewayless, ...rest } = inline;
  const { [collection]: declared, ...declaredRest } = original;
  expect(rest).toEqual(providerId === 'opencode' ? declaredRest : { ...declaredRest, experimental: { background_compaction: false } });
  expect(Object.keys(gatewayless).filter(name => name !== 'douane')).toEqual(Object.keys(declared ?? {}));
  // A thread's speed still finds its twin in the file.
  expect(openCodeSpeedModel(env, 'douane/openrouter/vendor-7/model-7', 'flex')).toBe('douane/openrouter/vendor-7/model-7@flex');
  // An unchanged catalog is not written again.
  const written = statSync(file).mtimeMs;
  await Bun.sleep(20);
  expect(harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider)['OPENCODE_CONFIG']).toBe(file);
  expect(statSync(file).mtimeMs).toBe(written);
});

for (const providerId of ['opencode', 'opencode-v2'] as const) test(`${providerId} preserves gateway thinking and token limits without inventing legacy capabilities`, async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [
      { id: 'opencode_go/kimi-k3-thinking', name: 'Kimi thinking', supported_endpoint_types: ['openai'],
        context_length: 200_000, max_output_tokens: 64_000,
        thinking: { min: 1024, max: 32_768, zero_allowed: false, dynamic_allowed: true, levels: [] } },
      { id: 'qwen/qwen-alias', supported_endpoint_types: ['openai'], context_window: 8192, max_output_tokens: 4096, thinking: null },
      { id: 'qwen/qwen-invalid', context_length: '200000', max_output_tokens: -1, thinking: { min: -1, max: '32000', levels: [] } },
      { id: 'qwen/qwen-effort-only', supported_endpoint_types: ['openai'],
        supportedReasoningEfforts: [{ reasoningEffort: 'high' }] },
      { id: 'qwen/qwen-context-only', supported_endpoint_types: ['openai'], context_length: 8192 },
      { id: 'qwen/qwen-output-only', supported_endpoint_types: ['openai'], max_output_tokens: 4096 },
      { id: 'qwen/qwen-invalid-output', supported_endpoint_types: ['openai'], context_length: 8192, max_output_tokens: -1 },
      { id: 'qwen/qwen-invalid-context', supported_endpoint_types: ['openai'], context_length: '8192', max_output_tokens: 4096 },
    ] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const provider = harness.core.providers.require(providerId);
  const models = await readSubscriptionProxyModels(harness.core, provider);
  expect(models?.[0]?.id).toBe('douane/opencode_go/kimi-k3-thinking');
  // The inline config is rebuilt from the persisted catalog, including after later spawns.
  const injected = JSON.parse(subscriptionProxyEnv(harness.core, provider)['OPENCODE_CONFIG_CONTENT']!);
  const catalog = injected[providerId === 'opencode' ? 'provider' : 'providers'].douane.models;
  expect(catalog['opencode_go/kimi-k3-thinking']).toEqual({
    name: 'Kimi thinking', limit: { context: 200_000, output: 64_000 },
    ...(providerId === 'opencode'
      ? { reasoning: true, interleaved: { field: 'reasoning_content' } }
      : { compatibility: { reasoningField: 'reasoning_content' } }),
  });
  expect(catalog['qwen/qwen-alias']).toEqual({ name: 'qwen/qwen-alias', limit: { context: 8192, output: 4096 } });
  // An empty level list with no valid budget is a model that takes no effort: OpenCode 2 loses the levels it invents.
  expect(catalog['qwen/qwen-invalid']).toEqual({ name: 'qwen/qwen-invalid', ...(providerId === 'opencode' ? {} : { variants: [] }) });
  expect(catalog['qwen/qwen-effort-only']).toEqual({ name: 'qwen/qwen-effort-only',
    ...(providerId === 'opencode'
      ? { reasoning: true, interleaved: { field: 'reasoning_content' }, variants: {
        high: { reasoningEffort: 'high' },
        none: { disabled: true }, minimal: { disabled: true }, low: { disabled: true }, medium: { disabled: true }, xhigh: { disabled: true }, max: { disabled: true },
      } }
      : { compatibility: { reasoningField: 'reasoning_content' }, variants: [{ id: 'high', settings: { reasoningEffort: 'high' } }] }),
  });
  // OpenCode 1 requires both limits when the block is present; OpenCode 2 accepts each independently.
  for (const [id, limit] of [
    ['qwen/qwen-context-only', { context: 8192 }],
    ['qwen/qwen-output-only', { output: 4096 }],
    ['qwen/qwen-invalid-output', { context: 8192 }],
    ['qwen/qwen-invalid-context', { output: 4096 }],
  ] as const) {
    expect(catalog[id]).toEqual({ name: id, ...(providerId === 'opencode-v2' ? { limit } : {}) });
  }
});

test('Grok runs through Douane by its environment alone, and keeps its own sign-in behind CLIProxyAPI', async () => {
  let listed = 0;
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (request.method === 'GET' && path === '/v1/quotas') {
      expect(request.headers.get('Authorization')).toBe('Bearer gateway-key');
      return Response.json({ providers: [{ provider: 'xai', name: 'Grok', entries: [
        { id: 'grok-seat', label: 'Gateway Grok', status: 'ready', accounts: 1, windows: [{ id: 'weekly', used_percent: 25 }] },
      ] }] });
    }
    if (request.method === 'GET' && path.endsWith('/models')) {
      listed += 1;
      return Response.json({ data: [{ id: 'xai/grok-5' }] });
    }
    throw new Error(`Unexpected provider request: ${request.method} ${path}`);
  } });
  const url = `http://127.0.0.1:${gateway.port}/v1`;
  harness = await startTestCore({ settings: { subscriptionProxy: config(url) } });
  const owner = await harness.connect();
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(url), key: 'gateway-key' });
  const provider = harness.core.providers.require('grok');
  // The gateway is the login: no sign-in of Grok's own is asked for.
  const account = await owner.call('accounts.add', { providerId: 'grok', label: 'Gateway Grok' });
  expect(account.status).toBe('ok');

  const env = subscriptionProxyEnv(harness.core, provider);
  expect(env).toEqual({
    XAI_API_KEY: 'gateway-key',
    GROK_MODELS_BASE_URL: url,
    // The gateway's Grok models alone, under xAI's ids and in xAI's order.
    GROK_MODELS_LIST_URL: `${url}/models?provider=xai&ids=upstream`,
    // The key check and the chat proxy follow, so the key reaches no other host.
    GROK_XAI_API_BASE_URL: url,
    GROK_CLI_CHAT_PROXY_BASE_URL: url,
    GROK_AUTH_PATH: join(harness.core.dataDir, 'subscription-proxy', 'grok-auth.json'),
    GROK_CONFIG: '{"models":{"extra_headers":{"x-douane-provider":"xai"}}}',
  });
  // A stored sign-in outranks a key: the CLI is pointed at a file that does not exist.
  expect(existsSync(env['GROK_AUTH_PATH']!)).toBe(false);
  // The descriptor unsets what the core inherited under these names; the account's own values come after.
  const spawned = agentEnv(provider, harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider),
    { XAI_API_KEY: 'inherited-key', GROK_MODELS_BASE_URL: 'https://inherited.test/v1' });
  expect(spawned['XAI_API_KEY']).toBe('gateway-key');
  expect(spawned['GROK_MODELS_BASE_URL']).toBe(url);
  const route = JSON.parse(spawned['GROK_CONFIG']!).models.extra_headers['x-douane-provider'];
  const quotas = await owner.call('quotas.list', {});
  expect(quotas.find(row => row.providerId === route && row.gateway)).toMatchObject({
    accountId: 'proxy:xai:grok-seat', windows: [{ id: 'weekly', usedPercent: 25 }], gateway: { kind: 'douane', entryId: 'grok-seat' },
  });
  expect(quotas.some(row => row.accountId === account.id)).toBe(false);
  // The CLI lists the gateway's models itself: the core reads no catalog to merge into its answer.
  expect(await readSubscriptionProxyModels(harness.core, provider)).toBeNull();
  expect(listed).toBe(0);

  // CLIProxyAPI does not write the list Grok's CLI reads: there the account answers for itself.
  await owner.call('settings.set', { subscriptionProxy: config(url, 'cliproxyapi') });
  expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('unauthenticated');
  expect(subscriptionProxyEnv(harness.core, harness.core.providers.require('claude'))['ANTHROPIC_AUTH_TOKEN']).toBe('gateway-key');

  // A sign-in of Grok's own that xAI refused stays refused whatever a proxy that
  // does not serve Grok is told: its session file must not read as a login again.
  writeFileSync(join(account.isolationDir!, 'auth.json'), '{}');
  expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('ok');
  harness.core.accounts.authenticationFailed(account.id);
  await owner.call('settings.set', { subscriptionProxy: { ...config(url, 'cliproxyapi'), enabled: false } });
  await owner.call('settings.set', { subscriptionProxy: config(url, 'cliproxyapi') });
  expect(harness.core.accounts.require(account.id).status).toBe('unauthenticated');
  // Douane answers for the account from then on, and leaving it gives the sign-in a fresh reading.
  await owner.call('settings.set', { subscriptionProxy: config(url) });
  expect(harness.core.accounts.require(account.id).status).toBe('ok');
  await owner.call('settings.set', { subscriptionProxy: config(url, 'cliproxyapi') });
  expect(harness.core.accounts.require(account.id).status).toBe('ok');
});

test('Antigravity runs through Douane in a gateway home of its own, and keeps its own sign-in behind CLIProxyAPI', async () => {
  const antigravity = { id: 'antigravity', protocol: 'acp' } as const;
  expect(subscriptionProxyServes(antigravity, 'douane')).toBe(true);
  expect(subscriptionProxyServes(antigravity, 'cliproxyapi')).toBe(false);
  let listed = 0;
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() { listed += 1; return Response.json({ data: [] }); } });
  const origin = `http://127.0.0.1:${gateway.port}`;
  harness = await startTestCore({ settings: { subscriptionProxy: config(`${origin}/v1`) } });
  const owner = await harness.connect();
  await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(`${origin}/v1`), key: 'gateway-key' });
  const provider = harness.core.providers.require('antigravity');
  // The gateway is the login: no Google sign-in of the account is asked for.
  const account = await owner.call('accounts.add', { providerId: 'antigravity', label: 'Gateway Antigravity' });
  expect(account.status).toBe('ok');
  const own = join(account.isolationDir!, 'antigravity-acp', 'settings.json');

  const spawned = agentEnv(provider, harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider),
    { AGY_LLM_GATEWAY_URL: 'https://inherited.test', AGY_LLM_GATEWAY_API_KEY: 'inherited-key', GEMINI_HOME: '/inherited' });
  const home = spawned['GEMINI_HOME']!;
  expect(home).toMatch(/subscription-proxy[\\/]antigravity[\\/][0-9a-f]{24}$/);
  expect(home.startsWith(harness.core.dataDir)).toBe(true);
  // The origin, without /v1: the agent calls /v1beta under it.
  expect(spawned['AGY_LLM_GATEWAY_URL']).toBe(origin);
  expect(spawned['AGY_LLM_GATEWAY_API_KEY']).toBe('gateway-key');
  expect(JSON.parse(readFileSync(join(home, 'antigravity-acp', 'settings.json'), 'utf8'))).toEqual({ auth: { type: 'gateway' } });
  // The account's home keeps its own sign-in settings.
  expect(JSON.parse(readFileSync(own, 'utf8'))).toEqual({ auth: { type: 'oauth-personal' } });
  // A settings file the agent rewrote with another auth type is put back on gateway, its other keys kept.
  writeFileSync(join(home, 'antigravity-acp', 'settings.json'), '{"auth":{"type":"oauth-personal"},"theme":"dark"}');
  subscriptionProxyEnv(harness.core, provider);
  expect(JSON.parse(readFileSync(join(home, 'antigravity-acp', 'settings.json'), 'utf8'))).toEqual({ auth: { type: 'gateway' }, theme: 'dark' });
  // The agent lists the gateway's Gemini API models itself: the core reads no OpenAI catalog.
  expect(await readSubscriptionProxyModels(harness.core, provider)).toBeNull();
  expect(listed).toBe(0);

  // CLIProxyAPI serves no Gemini API: the account answers for itself, in its own home.
  await owner.call('settings.set', { subscriptionProxy: config(`${origin}/v1`, 'cliproxyapi') });
  expect(subscriptionProxyEnv(harness.core, provider)).toEqual({});
  const native = agentEnv(provider, harness.core.accounts.accountEnv(harness.core.accounts.require(account.id), provider),
    { AGY_LLM_GATEWAY_URL: 'https://inherited.test', AGY_LLM_GATEWAY_API_KEY: 'inherited-key' });
  expect(native['GEMINI_HOME']).toBe(account.isolationDir!);
  expect(native['AGY_LLM_GATEWAY_URL']).toBeUndefined();
  expect(native['AGY_LLM_GATEWAY_API_KEY']).toBeUndefined();
  expect(JSON.parse(readFileSync(own, 'utf8'))).toEqual({ auth: { type: 'oauth-personal' } });
  expect((await owner.call('accounts.check', { accountId: account.id })).status).toBe('unauthenticated');
});

test('legacy CLIProxy catalogs select native families and malformed gateway errors cannot echo the key', async () => {
  let fail = false;
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return fail ? new Response('private-token-in-body', { status: 401 }) : Response.json({ data: [
      { id: 'claude/claude-sonnet-4-5' }, { id: 'codex/gpt-5.4', display_name: 'Codex GPT 5.4',
        supportedReasoningEfforts: [{ reasoningEffort: 'high', description: 'More reasoning' }, { reasoningEffort: 'xhigh' }, { reasoningEffort: 'xhigh' }] },
      { id: 'gemini-3-pro' }, { id: 'antigravity/gpt-oss-120b-medium' }, { id: 'opencode_go/gpt-oss-120b-medium' }, { id: 'codex/o5-mini' },
    ] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}`, 'cliproxyapi') } });
  const owner = await harness.connect();
  const account = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway' });
  expect((await owner.call('providers.probe', { providerId: 'codex', accountId: account.id })).models).toEqual([{ id: 'codex/gpt-5.4', name: 'Codex GPT 5.4', default: true,
    effort: { levels: [{ id: 'high', label: 'High', description: 'More reasoning' }, { id: 'xhigh', label: 'Extra high' }], default: 'high' } },
    { id: 'opencode_go/gpt-oss-120b-medium', name: 'opencode_go/gpt-oss-120b-medium', default: false },
    { id: 'codex/o5-mini', name: 'codex/o5-mini', default: false }]);
  fail = true;
  expect(await thrown(owner.call('providers.probe', { providerId: 'codex', accountId: account.id, refresh: true }))).toThrow('HTTP 401');
  expect(JSON.stringify(await owner.call('core.logs', {}))).not.toContain('private-token-in-body');
});

test('native discovery describes the models and the gateway adds only what it routes beyond them', () => {
  const native = [{ id: 'claude-opus-5-5', name: 'Opus 5.5', default: true, speeds: [{ id: 'fast', label: 'Fast' }] }];
  const proxy = [{ id: 'claude-opus-5-5', name: 'Claude Opus 5.5', default: true }, { id: 'antigravity/claude-sonnet-5', name: 'Sonnet', default: false }];
  expect(mergeProxyModels(native, proxy)).toEqual([native[0]!, proxy[1]!]);
  expect(mergeProxyModels([], proxy)).toBe(proxy);
});

test('a Claude model starts where Claude Code starts it, unless its row announces a level or lacks that one', () => {
  const start = (id: string, row: Record<string, unknown> = {}, scale = ['low', 'medium', 'high', 'xhigh', 'max']) =>
    modelCapabilities({ id, supportedReasoningEfforts: scale, ...row }, { claude: true }).effort?.default;
  for (const id of ['claude-opus-5-6', 'claude-sonnet-5-6', 'claude-fable-5-2', 'claude-haiku-5-5', 'claude-opus-5-5', 'claude-sonnet-5-5',
    'claude/claude-opus-5-6', 'claude-opus-5-6[1m]', 'claude-opus-5.6', 'claude-opus-6', 'claude-next', 'opus']) expect([id, start(id)]).toEqual([id, 'medium']);
  for (const id of ['claude-opus-5-4', 'claude-opus-5', 'claude-opus-4-20250514', 'claude-opus-4-1-20250805', 'claude-sonnet-5', 'claude-sonnet-4-6',
    'claude-fable-5-1', 'claude-fable-5', 'claude-haiku-4-5-20251001']) expect([id, start(id)]).toEqual([id, 'high']);
  expect(start('claude-opus-5-6', { defaultReasoningEffort: 'xhigh' })).toBe('xhigh');
  expect(start('claude-opus-5-6', { capabilities: { effort: { default: 'high' } } })).toBe('high');
  expect(start('claude-opus-5-6', { reasoning_efforts: [{ id: 'low' }, { id: 'high', default: true }] }, undefined)).toBe('high');
  expect(start('claude-opus-5-6', {}, ['low', 'high'])).toBe('high');
  expect(start('claude-opus-5-6', {}, ['low', 'max'])).toBe('low');
  expect(start('claude-opus-5-6', {}, [])).toBeUndefined();
  // The CLI's own row announces none: the gateway's wins there too, and a scale of its own without one says nothing.
  const listed = (scale: string[], row = {}): ModelInfo => ({ id: 'claude-opus-5-6', name: 'Opus 5.6', ...modelCapabilities({ id: 'claude-opus-5-6', supportedReasoningEfforts: scale, ...row }, { claude: true }) });
  const merged = (gateway: ModelInfo) => mergeProxyModels([listed(['low', 'medium', 'high'])], [gateway], 'claude-sdk')[0]!.effort;
  expect(merged(listed(['low', 'high'], { defaultReasoningEffort: 'low' }))).toMatchObject({ levels: [{ id: 'low' }, { id: 'medium' }, { id: 'high' }], default: 'low' });
  expect(merged(listed(['low', 'high']))?.default).toBe('medium');
  expect(merged(listed(['low', 'max'], { defaultReasoningEffort: 'max' }))?.default).toBe('medium');
  // A model the CLI's list dropped keeps its levels, and is no older model where the gateway lists it.
  const former = (gateway: ModelInfo[]) => mergeProxyModels([listed(['low', 'high']), { ...listed(['low', 'medium']), id: 'claude-opus-5-5', legacy: true }], gateway, 'claude-sdk')[1]!;
  expect([former([listed(['low'])]).legacy, former([{ id: 'claude-opus-5-5', name: 'Opus 5.5' }]).legacy]).toEqual([true, undefined]);
  expect(former([{ id: 'claude-opus-5-5', name: 'Opus 5.5' }]).effort?.default).toBe('medium');
  // Another agent's row without a default keeps its first level.
  expect(modelCapabilities({ id: 'gpt-6.3-astra', supportedReasoningEfforts: ['low', 'medium'] }).effort?.default).toBe('low');
});

test('the sounds and videos a catalog row lists become the model\'s media; a native row without them takes the gateway\'s', () => {
  expect(modelCapabilities({ inputModalities: ['text', 'image', 'AUDIO'] }).media).toEqual(['audio']);
  expect(modelCapabilities({ input_modalities: ['video', 'text', 'audio', 7] }).media).toEqual(['audio', 'video']);
  expect(modelCapabilities({ inputModalities: ['text', 'image'] }).media).toBeUndefined();
  expect(modelCapabilities({}).media).toBeUndefined();
  const native = { id: 'gpt-6.3-astra', name: 'GPT 6.3 Astra' };
  expect(fillModelCapabilities(native, { ...native, media: ['audio'] }).media).toEqual(['audio']);
  expect(fillModelCapabilities({ ...native, media: ['video'] }, { ...native, media: ['audio'] }).media).toEqual(['video']);
  expect(fillModelCapabilities(native, native)).not.toHaveProperty('media');
});

test('a model the gateway names after its subscription is the native one, not a second entry', () => {
  const native = [{ id: 'gpt-6.1-sol', name: 'GPT-6.1-Sol', default: true, speeds: [{ id: 'priority', label: 'Fast' }] }];
  const proxy = [{ id: 'codex/gpt-6.1-sol', name: 'GPT 6.1 Sol', default: true }, { id: 'codex/codex-auto-review', name: 'Auto review', default: false },
    { id: 'antigravity/gpt-6.1-sol', name: 'Other pool', default: false }];
  expect(mergeProxyModels(native, proxy)).toEqual([native[0]!, proxy[1]!, proxy[2]!]);
});

test('a Claude child drops the parent session markers and keeps the account variables', () => {
  const saved = process.env.CLAUDE_CODE_ENTRYPOINT;
  process.env.CLAUDE_CODE_ENTRYPOINT = 'parent-session';
  try {
    const env = childEnv({ CLAUDE_CODE_PROMPT_CACHE_TTL: '1h' });
    expect(env.CLAUDE_CODE_ENTRYPOINT).toBeUndefined();
    expect(env.CLAUDE_CODE_PROMPT_CACHE_TTL).toBe('1h');
  } finally {
    if (saved === undefined) delete process.env.CLAUDE_CODE_ENTRYPOINT; else process.env.CLAUDE_CODE_ENTRYPOINT = saved;
  }
});

test('a refresh whose agent fails behind a gateway that answers keeps the agent\'s last list and its speed tiers', async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [{ id: 'codex/gpt-6.2-sol', name: 'GPT-6.2-Sol', supported_endpoint_types: ['openai-response'] }] });
  } });
  const sol = { id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol', default: true, speeds: [{ id: 'priority', label: 'Fast' }, { id: 'ultrafast', label: 'Ultrafast' }] };
  let reads = 0;
  const restore = setDriver('codex-appserver', { ...getDriver('codex-appserver'), probe: async () => {
    if (++reads > 1) throw new Error('codex app-server did not start');
    return { models: [sol], probedAt: 1 };
  } });
  try {
    harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
    const owner = await harness.connect();
    const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway Codex' });
    expect((await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id })).models).toEqual([sol]);
    expect((await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id, refresh: true })).models).toEqual([sol]);
    expect(reads).toBe(2);
    // Still the list a spawn checks, and a read right after starts no agent.
    await waitFor(() => probedModelsOf('codex-appserver', 'codex', codex.id)?.some(row => row.id === 'gpt-6.2-sol') === true);
    expect((await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id })).models).toEqual([sol]);
    expect(reads).toBe(2);
    // The agent's part is saved apart from the gateway rows, for the next start.
    expect(readNativeList(harness.core, 'codex', codex.id)).toEqual([sol]);
  } finally { restore(); }
});

test('an agent that never answered behind the gateway leaves the gateway\'s new list, not an older gateway-only one', async () => {
  let id = 'codex/gpt-old';
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [{ id, name: id, supported_endpoint_types: ['openai-response'] }] });
  } });
  const restore = setDriver('codex-appserver', { ...getDriver('codex-appserver'), probe: async () => { throw new Error('codex app-server did not start'); } });
  try {
    harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
    const owner = await harness.connect();
    const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway Codex' });
    const ids = async (refresh: boolean) => (await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id, refresh })).models.map(model => model.id);
    expect(await ids(false)).toEqual(['codex/gpt-old']);
    id = 'codex/gpt-new';
    expect(await ids(true)).toEqual(['codex/gpt-new']);
  } finally { restore(); }
});

test('a list saved before the agent\'s rows were kept apart still gives its rows with speed tiers when the agent fails', async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [{ id: 'codex/gpt-new', name: 'GPT new', supported_endpoint_types: ['openai-response'] }] });
  } });
  const sol = { id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol', default: true, speeds: [{ id: 'priority', label: 'Fast' }] };
  const restore = setDriver('codex-appserver', { ...getDriver('codex-appserver'), probe: async () => { throw new Error('codex app-server did not start'); } });
  try {
    harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
    const owner = await harness.connect();
    const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway Codex' });
    // What an earlier version saved: the merged list, with an old gateway row.
    saveCatalog(harness.core, 'codex', codex.id, { models: [sol, { id: 'codex/gpt-old', name: 'GPT old' }], probedAt: 1 });
    expect((await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id, refresh: true })).models.map(model => model.id))
      .toEqual(['gpt-6.2-sol', 'codex/gpt-new']);
  } finally { restore(); }
});

test('a list saved before Antigravity\'s models were kept to their harness answers a picker without them', async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() { return new Response('down', { status: 503 }); } });
  const sol = { id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol', default: true };
  const restore = setDriver('codex-appserver', { ...getDriver('codex-appserver'), probe: async () => { throw new Error('codex app-server did not start'); } });
  try {
    harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
    const owner = await harness.connect();
    const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway Codex' });
    saveCatalog(harness.core, 'codex', codex.id, { models: [sol, { id: 'antigravity/claude-opus-5-5-high', name: 'Opus' },
      { id: 'antigravity/gpt-oss-120b-medium', name: 'GPT-OSS' }, { id: 'gemini-3-pro', name: 'Gemini' }, { id: 'codex/gpt-new', name: 'GPT new' }], probedAt: 1 });
    expect((await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id })).models.map(model => model.id))
      .toEqual(['gpt-6.2-sol', 'codex/gpt-new']);
  } finally { restore(); }
});

test('an agent list read under a gateway that changed meanwhile is never kept for the new one', async () => {
  const serve = (id: string) => Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [{ id, name: id, supported_endpoint_types: ['openai-response'] }] });
  } });
  gateway = serve('codex/old-row');
  const other = serve('codex/new-row');
  const stale = { id: 'stale-native', name: 'Stale', default: true };
  const agent = Promise.withResolvers<void>();
  let reads = 0;
  const restore = setDriver('codex-appserver', { ...getDriver('codex-appserver'), probe: async () => {
    if (++reads === 1) { await agent.promise; return { models: [stale], probedAt: 1 }; }
    throw new Error('codex app-server did not start');
  } });
  try {
    harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
    const owner = await harness.connect();
    const codex = await owner.call('accounts.add', { providerId: 'codex', label: 'Gateway Codex' });
    const read = owner.call('providers.probe', { providerId: 'codex', accountId: codex.id });
    await waitFor(() => reads === 1);
    await owner.call('subscriptionProxy.configure', { subscriptionProxy: config(`http://127.0.0.1:${other.port}/v1`) });
    agent.resolve();
    expect(await thrown(read)).toThrow('changed during discovery');
    const models = (await owner.call('providers.probe', { providerId: 'codex', accountId: codex.id, refresh: true })).models.map(model => model.id);
    expect(models).not.toContain('stale-native');
  } finally { restore(); other.stop(true); agent.resolve(); }
});

test('Claude gateway models retain Fable capabilities and only fold the Claude route', async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => Response.json({ data: [
    { id: 'claude/claude-fable-5-2',
      reasoning_efforts: [{ id: 'high', default: true }], capabilities: {
        adaptive_thinking: true,
        speed: { default: 'standard', options: ['standard', { id: 'fast', label: 'Fast', description: 'Claude Fast mode' }] },
        effort: { levels: ['low', 'high'], default: 'high' },
      },
      service_tiers: [{ id: 'with spaces' }, { name: 'Missing ID' }, null] },
    { id: 'claude-fable-5-2', service_tiers: ['default'], additional_speed_tiers: ['standard', { id: 'fast', name: 'Fast' }] },
    { id: 'openrouter/claude-fable-5-2' },
  ] }) });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}`) } });
  const provider = harness.core.providers.require('claude');
  const rows = await readSubscriptionProxyModels(harness.core, provider);
  expect(rows?.map(row => row.id)).toEqual(['claude-fable-5-2', 'openrouter/claude-fable-5-2']);
  expect(rows?.[0]).toMatchObject({
    aliases: [{ id: 'claude/claude-fable-5-2' }],
    effort: { default: 'high', levels: [{ id: 'low' }, { id: 'high' }, { id: 'ultrathink' }] },
    speeds: [{ id: 'fast', label: 'Fast', description: 'Claude Fast mode' }],
  });
  expect(subscriptionProxyEnv(harness.core, provider).ANTHROPIC_CUSTOM_HEADERS).toContain('x-douane-model-catalog: claude');
  const native = { id: 'claude-fable-5-2', name: 'Fable 5.2', ...modelCapabilities({
    capabilities: { speed: false, adaptive_thinking: false },
  }, { claude: true }) };
  const [merged] = mergeProxyModels([native], rows ?? [], 'claude-sdk');
  expect(merged?.speeds).toBeUndefined();
  expect(merged?.effort?.levels.map(level => level.id)).toEqual(['low', 'high']);
  expect(merged?.aliases).toEqual([{ id: 'claude/claude-fable-5-2' }]);
});

for (const providerId of ['opencode', 'opencode-v2'] as const) test(`${providerId} offers the effort levels the gateway lists instead of its own generic ones`, async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [
      { id: 'opencode_go/deepseek-v4.1-flash', name: 'DeepSeek V4.1 Flash', supported_endpoint_types: ['openai'],
        thinking: { levels: ['none', 'low', 'high', 'xhigh', 'max'] } },
      { id: 'mistral/mistral-small', supported_endpoint_types: ['openai'], capabilities: { effort: false } },
      { id: 'openrouter/unknown', supported_endpoint_types: ['openai'], thinking: null, reasoning_efforts: null },
    ] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const provider = harness.core.providers.require(providerId);
  const models = await readSubscriptionProxyModels(harness.core, provider);
  // The picker knows the scale before any session opens, and no level is preset: the model keeps its own.
  expect(models).toEqual([
    { id: 'douane/opencode_go/deepseek-v4.1-flash', name: 'DeepSeek V4.1 Flash', effort: { levels: [
      { id: 'none', label: 'None' }, { id: 'low', label: 'Low' }, { id: 'high', label: 'High' }, { id: 'xhigh', label: 'Extra high' }, { id: 'max', label: 'Max' },
    ] } },
    { id: 'douane/mistral/mistral-small', name: 'mistral/mistral-small' },
    { id: 'douane/openrouter/unknown', name: 'openrouter/unknown' },
  ]);
  const injected = JSON.parse(subscriptionProxyEnv(harness.core, provider)['OPENCODE_CONFIG_CONTENT']!);
  const catalog = injected[providerId === 'opencode' ? 'provider' : 'providers'].douane.models;
  if (providerId === 'opencode-v2') {
    expect(catalog['opencode_go/deepseek-v4.1-flash'].variants).toEqual(['none', 'low', 'high', 'xhigh', 'max'].map(id => ({ id, settings: { reasoningEffort: id } })));
    expect(catalog['mistral/mistral-small']).toEqual({ name: 'mistral/mistral-small', variants: [] });
  } else {
    expect(catalog['opencode_go/deepseek-v4.1-flash']).toMatchObject({ reasoning: true, variants: {
      none: { reasoningEffort: 'none' }, low: { reasoningEffort: 'low' }, high: { reasoningEffort: 'high' }, xhigh: { reasoningEffort: 'xhigh' }, max: { reasoningEffort: 'max' },
      minimal: { disabled: true }, medium: { disabled: true },
    } });
    expect(catalog['mistral/mistral-small']).toEqual({ name: 'mistral/mistral-small' });
  }
  // A model the gateway says nothing about keeps what OpenCode gives it.
  expect(catalog['openrouter/unknown']).toEqual({ name: 'openrouter/unknown' });
});

for (const providerId of ['opencode', 'opencode-v2'] as const) test(`${providerId} runs a gateway model's speed tier as a twin that sends the tier`, async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return Response.json({ data: [
      { id: 'openrouter/moonshotai/kimi-k3', name: 'Kimi K3', supported_endpoint_types: ['openai'], thinking: { levels: ['low', 'high'] },
        capabilities: { speed: { options: [{ id: 'priority', label: 'Fastest providers first' }, { id: 'flex', label: 'Cheapest providers first' }] } } },
      { id: 'mistral/mistral-small', supported_endpoint_types: ['openai'] },
    ] });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}/v1`) } });
  const provider = harness.core.providers.require(providerId);
  const models = await readSubscriptionProxyModels(harness.core, provider);
  expect(models?.[0]?.speeds).toEqual([{ id: 'priority', label: 'Priority' }, { id: 'flex', label: 'Flex' }]);
  expect(models?.[1]?.speeds).toBeUndefined();
  const env = subscriptionProxyEnv(harness.core, provider);
  const catalog = JSON.parse(env['OPENCODE_CONFIG_CONTENT']!)[providerId === 'opencode' ? 'provider' : 'providers'].douane.models;
  const base = catalog['openrouter/moonshotai/kimi-k3'];
  // The twin is the model under another key: same scale, the real id and its tier on the wire.
  expect(catalog['openrouter/moonshotai/kimi-k3@priority']).toEqual(providerId === 'opencode'
    ? { ...base, id: 'openrouter/moonshotai/kimi-k3', options: { service_tier: 'priority' } }
    : { ...base, modelID: 'openrouter/moonshotai/kimi-k3', body: { service_tier: 'priority' } });
  expect(catalog['openrouter/moonshotai/kimi-k3@flex']).toBeDefined();
  expect(Object.keys(catalog).filter(id => id.startsWith('mistral/'))).toEqual(['mistral/mistral-small']);
  expect(openCodeSpeedModel(env, 'douane/openrouter/moonshotai/kimi-k3', 'priority')).toBe('douane/openrouter/moonshotai/kimi-k3@priority');
  expect(openCodeSpeedModel(env, 'douane/openrouter/moonshotai/kimi-k3', null)).toBe('douane/openrouter/moonshotai/kimi-k3');
  // A tier the model has no twin for, or a model off the gateway, is sent as it is.
  expect(openCodeSpeedModel(env, 'douane/mistral/mistral-small', 'priority')).toBe('douane/mistral/mistral-small');
  expect(openCodeSpeedModel(env, 'opencode/big-pickle', 'priority')).toBe('opencode/big-pickle');
  // OpenCode lists the twins it was given; the picker shows them as the model's Speed row, not as models.
  const native = ['douane/openrouter/moonshotai/kimi-k3', 'douane/openrouter/moonshotai/kimi-k3@priority', 'douane/openrouter/moonshotai/kimi-k3@flex', 'opencode/big-pickle']
    .map(id => ({ id, name: id }));
  expect(mergeProxyModels(native, models ?? [], provider.protocol).map(model => model.id))
    .toEqual(['douane/openrouter/moonshotai/kimi-k3', 'opencode/big-pickle', 'douane/mistral/mistral-small']);
});

test('a catalog that names its speed tiers twice, under their old ids too, offers each tier once', () => {
  const tiers = (row: Record<string, unknown>) => modelCapabilities(row).speeds?.map(tier => `${tier.id}:${tier.label}`);
  // Codex 0.177 `model/list`: the tiers, and the same ones as the older list spelled them.
  expect(tiers({ serviceTiers: [{ id: 'priority', name: 'Fast' }, { id: 'ultrafast', name: 'Ultrafast' }], additionalSpeedTiers: ['fast', 'ultrafast'] }))
    .toEqual(['priority:Fast', 'ultrafast:Ultrafast']);
  expect(tiers({ serviceTiers: [{ id: 'priority', name: 'Fast' }], additionalSpeedTiers: ['fast'] })).toEqual(['priority:Fast']);
  // A gateway that declares both spellings of the one tier.
  expect(tiers({ capabilities: { speed: { options: [{ id: 'priority', label: 'Fast' }, { id: 'fast', label: 'Fast' }] } }, service_tiers: [{ id: 'priority', name: 'Fast' }] }))
    .toEqual(['priority:Fast']);
  // An older catalog lists only the extra tiers, and a service tier list that names none leaves them standing.
  expect(tiers({ additionalSpeedTiers: ['fast'] })).toEqual(['fast:Fast']);
  expect(tiers({ service_tiers: ['default'], additional_speed_tiers: ['standard', 'fast'] })).toEqual(['fast:Fast']);
});

test('malformed speed metadata leaves the field unknown while an empty tier list refuses proxy fallback', () => {
  const model = { id: 'claude-fable-5-2', name: 'Fable 5.2' };
  const proxy = [{ ...model, speeds: [{ id: 'fast', label: 'Fast' }] }];
  const merge = (service_tiers: unknown[]) => mergeProxyModels([{ ...model, ...modelCapabilities({ service_tiers }) }], proxy, 'claude-sdk')[0]?.speeds;
  expect(merge([null, {}, { id: 'invalid tier' }])).toEqual(proxy[0]?.speeds);
  expect(merge([])).toBeUndefined();
});

test('model discovery refuses an oversized gateway response before parsing', async () => {
  gateway = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch() {
    return new Response('x'.repeat((4 << 20) + 64), { headers: { 'content-type': 'application/json' } });
  } });
  harness = await startTestCore({ settings: { subscriptionProxy: config(`http://127.0.0.1:${gateway.port}`) } });
  const provider = harness.core.providers.require('claude');
  const failed = await readSubscriptionProxyModels(harness.core, provider).catch((error: unknown) => error);
  expect(failed).toBeInstanceOf(Error);
  expect((failed as Error).message).toContain('bounded response');
});
