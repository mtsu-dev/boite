import type { GatewayQuotaProvider, QuotaReading, QuotaWindow } from './accounts';
import type { ProviderDescriptor } from './providers';
import { DSH_PROVIDER_ID, dshPools } from './dsh';
import { subscriptionProxyOnly, type SubscriptionProxy } from './subscription-proxy';

/**
 * Which subscription quota confirms a usage-limit resume after a switch, and
 * which spent window it waits for: the core's `threads/limit-resume.ts` and
 * the fake client read the same route.
 */

/** Set when the selected account or model has no confirmed quota after a switch; the client shows its own words. */
export const LIMIT_SWITCH_NO_QUOTA = 'the selected account or model has no confirmed quota left';

/** Codex Spark has a bucket of its own; Codex calls it `codex_bengalfox`. */
const SPARK = /(?:^|[^a-z0-9])(?:spark|bengalfox)(?:$|[^a-z0-9])/i;

/** Whether a Codex model, or the id or name of a Codex rate limit, is Spark's: its bucket is not the general one. */
export function codexSpark(name: string | null | undefined): boolean {
  return SPARK.test(name ?? '');
}

type RouteProvider = Pick<ProviderDescriptor, 'id' | 'protocol' | 'quirks'>;

/**
 * Where a selection's subscription quota is read: the Douane pool it routes
 * through or the account's own reading, with the windows that apply to the
 * model. Null when nothing Boite reads covers the route (CLIProxyAPI, or an
 * OpenCode model of another provider).
 */
export type LimitQuotaRoute =
  | { kind: 'gateway'; windows: (windows: QuotaWindow[]) => QuotaWindow[] }
  | { kind: 'account'; windows: (quota: QuotaReading) => QuotaWindow[] };

/** `proxy` is the enabled gateway that serves the provider (`subscriptionProxyOf`), `openCode` an OpenCode provider. */
export function limitQuotaRoute(provider: RouteProvider, model: string | null, proxy: Pick<SubscriptionProxy, 'kind'> | null, openCode: boolean): LimitQuotaRoute | null {
  // Only Codex models have a Spark bucket; a Muse model may be named Spark too.
  const codex = provider.protocol === 'codex-appserver' || /^(?:douane\/)?openai\//i.test(model ?? '');
  const spark = codex && SPARK.test(model ?? '');
  const applicable = (windows: QuotaWindow[]) => windows.filter(window => windowApplies(window.id.toLowerCase(), model, provider));
  const gateway: LimitQuotaRoute = { kind: 'gateway', windows: windows => applicable(codex ? windows.filter(window => SPARK.test(window.id) === spark) : windows) };
  if (openCode) {
    // OpenCode keeps its own providers beside the gateway: only its Go models read the OpenCode Go login.
    if (model?.startsWith('opencode-go/')) return { kind: 'account', windows: quota => applicable(quota.windows) };
    return proxy?.kind === 'douane' && model?.startsWith(`${proxy.kind}/`) ? gateway : null;
  }
  if (proxy) return proxy.kind === 'douane' ? gateway : null;
  // An agent that runs behind the gateway alone has no reading of its own to fall back to.
  if (subscriptionProxyOnly(provider)) return null;
  const scoped = spark && provider.protocol === 'codex-appserver';
  return { kind: 'account', windows: quota => applicable(scoped ? quota.scopedWindows?.['spark'] ?? [] : quota.windows) };
}

/** `windows` are the route's: only an unexpired one counts, and every one left has room. */
export function limitWindowsHaveRoom(windows: QuotaWindow[], now = Date.now()): boolean {
  const relevant = windows.filter(window => window.resetsAt === null || window.resetsAt > now);
  return relevant.length > 0 && relevant.every(window => window.usedPercent < 100);
}

/**
 * `windows` are the route's: one unexpired and spent, which no reset refilled
 * yet. An expired window, or none, says nothing either way.
 */
export function limitWindowsSpent(windows: QuotaWindow[], now = Date.now()): boolean {
  return windows.some(window => (window.resetsAt === null || window.resetsAt > now) && window.usedPercent >= 100);
}

/** A pool is spent once each of its entries is ready and has such a window: one unread, or with room, leaves it open. */
export function gatewayPoolSpent(pool: GatewayQuotaProvider | null, route: Extract<LimitQuotaRoute, { kind: 'gateway' }>, now = Date.now()): boolean {
  return pool !== null && pool.entries.length > 0 && pool.entries.every(entry => entry.status === 'ready' && entry.error === null && limitWindowsSpent(route.windows(entry.windows), now));
}

/** A pool confirms room through one ready single-account entry whose route windows have room. */
export function gatewayPoolHasRoom(pool: GatewayQuotaProvider | null, route: Extract<LimitQuotaRoute, { kind: 'gateway' }>, now = Date.now()): boolean {
  return pool?.entries.some(entry => entry.status === 'ready' && entry.error === null && entry.accounts === 1 &&
    limitWindowsHaveRoom(route.windows(entry.windows), now)) === true;
}

function modelFamily(model: string): string | undefined {
  const words = model.toLowerCase().split(/[^a-z0-9]+/);
  return words.find(word => /^(opus|sonnet|haiku|fable|gemini|gpt)$/.test(word)) ?? (words.includes('claude') ? 'claude' : undefined);
}

function windowApplies(id: string, model: string | null, provider: RouteProvider): boolean {
  const family = model === null ? undefined : modelFamily(model);
  const antigravity = provider.quirks?.includes('antigravity') === true;
  if (!family) return true;
  if (antigravity) {
    // Argon has a pool of its own, which the other Gemini models do not draw on.
    if (id.startsWith('gemini-argon-')) return /argon/i.test(model ?? '');
    if (id.startsWith('gemini-')) return family === 'gemini';
    if (id.startsWith('3p-')) return family !== 'gemini';
    const vendor = id.match(/^(claude|gpt)-/)?.[1];
    if (vendor) return vendor === (family === 'gemini' || family === 'gpt' ? family : 'claude');
  }
  const name = id.match(/^(?:five[-_]hour[-_]|seven[-_]day[-_]|model:)(.+)$/)?.[1];
  const scope = name && modelFamily(name);
  return !scope || scope === 'claude' || family === 'claude' || scope === family;
}

const GATEWAY_ALIAS: Record<string, string[]> = {
  grok: ['xai', 'grok'],
  anthropic: ['claude', 'anthropic'],
  openai: ['codex', 'openai'],
  // Douane reports Muse's native subscription as its Meta pool.
  muse: ['meta'],
};

function gatewayCandidates(provider: RouteProvider, model: string | null): string[] {
  const out: string[] = [];
  const add = (id: string | null | undefined): void => {
    if (!id) return;
    const lower = id.toLowerCase();
    if (!out.includes(lower)) out.push(lower);
    for (const alias of GATEWAY_ALIAS[lower] ?? []) if (!out.includes(alias)) out.push(alias);
  };
  if (model) {
    const stripped = model.replace(/^douane\//i, '');
    const slash = stripped.indexOf('/');
    if (slash > 0) add(stripped.slice(0, slash));
  }
  add(provider.id);
  if (provider.protocol === 'claude-sdk') add('claude');
  if (provider.protocol === 'codex-appserver') add('codex');
  return out;
}

/**
 * The Douane pool a selection draws from: the model's vendor prefix first, then the provider.
 * `sources` are the pools the model's own row lists (`ModelInfo.sources`).
 */
export function matchGatewayProvider(providers: GatewayQuotaProvider[], provider: RouteProvider, model: string | null, sources?: readonly string[]): GatewayQuotaProvider | null {
  if (provider.id === DSH_PROVIDER_ID) {
    // Auto moves between several pools, so their entries count as one: room in any is room.
    const pools = dshPools(model, sources).flatMap(id => providers.filter(entry => entry.providerId.toLowerCase() === id));
    return pools.length ? { ...pools[0]!, entries: pools.flatMap(pool => pool.entries) } : null;
  }
  for (const candidate of gatewayCandidates(provider, model)) {
    const found = providers.find((entry) => entry.providerId.toLowerCase() === candidate);
    if (found !== undefined) return found;
  }
  return null;
}
