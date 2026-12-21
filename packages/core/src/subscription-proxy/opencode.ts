import { mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { subscriptionProxyName, type ModelFamily, type ModelInfo, type ProviderDescriptor, type SubscriptionProxy } from '@boite/contracts';
import type { Core } from '../core.ts';
import { OPENCODE_V2 } from '../providers/opencode.ts';
import { profileFor } from '../providers/resolve.ts';
import { effortLabel, modelCapabilities } from '../drivers/model-capabilities.ts';
import { PROXY_KEY_ENV, PROXY_PREFIX_ENV, proxyApiUrl } from './config.ts';
import type { CatalogRow } from './catalog.ts';
import { antigravityOnly } from './routes.ts';

const OPENCODE_MODELS_SETTING = 'subscription-proxy-opencode-models';

interface GatewayModel {
  id: string;
  name: string;
  reasoning?: true;
  /** The effort levels the gateway lists for the model, in its order. Empty: it takes none. Absent: the gateway did not say. */
  efforts?: string[];
  /** The speed tiers the gateway lists for the model (`priority`, `flex`), each offered to OpenCode as a twin model. */
  speeds?: string[];
  limit?: { context?: number; output?: number };
}

const EFFORT_ID = /^[a-zA-Z0-9_-]{1,40}$/;
const MAX_EFFORTS = 12;
/**
 * Joins a gateway model's id to one of its speed tiers in the key of its twin:
 * OpenCode 1.19.6 and 2.5.1 both take `<id>@<tier>` as a model key and list it,
 * and the twin sends the real id with `service_tier` (probed 2026-12-15).
 */
const SPEED_MARK = '@';
/** The levels OpenCode 1 gives a reasoning model by itself: the ones a model does not take are switched off by name. */
const OPENCODE_OWN_EFFORTS = ['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];

function storedEfforts(value: unknown): string[] | undefined {
  if (!Array.isArray(value)) return undefined;
  return [...new Set(value.filter((id): id is string => typeof id === 'string' && EFFORT_ID.test(id)))].slice(0, MAX_EFFORTS);
}

/**
 * A model's effort levels as each OpenCode reads them. OpenCode invents `low`,
 * `medium` and `high` for any OpenAI-compatible model, whatever the model
 * takes: the gateway's own scale replaces them. OpenCode 2 takes the whole
 * list (an empty one means no effort control); OpenCode 1 merges a map into
 * its own, so a level the model does not take is disabled there.
 */
function effortVariants(efforts: string[] | undefined, v2: boolean): Record<string, unknown> {
  if (efforts === undefined) return {};
  if (v2) return { variants: efforts.map(id => ({ id, settings: { reasoningEffort: id } })) };
  // OpenCode 1 gives a model that does not reason no level at all: nothing to switch off.
  if (!efforts.length) return {};
  return { variants: Object.fromEntries([
    ...efforts.map(id => [id, { reasoningEffort: id }] as const),
    ...OPENCODE_OWN_EFFORTS.filter(id => !efforts.includes(id)).map(id => [id, { disabled: true }] as const),
  ]) };
}

function positiveTokenLimit(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isSafeInteger(value) && value > 0 ? value : undefined;
}

function gatewayModelLimits(context: unknown, output: unknown): GatewayModel['limit'] {
  const contextLimit = positiveTokenLimit(context), outputLimit = positiveTokenLimit(output);
  if (contextLimit === undefined && outputLimit === undefined) return undefined;
  return { ...(contextLimit === undefined ? {} : { context: contextLimit }), ...(outputLimit === undefined ? {} : { output: outputLimit }) };
}

/**
 * The gateway models last offered to OpenCode, read back from the journal: a
 * bad row is dropped, not trusted, and so is one a catalog stored before
 * Antigravity's models were kept to their harness still holds.
 */
function openCodeGatewayModels(core: Core): GatewayModel[] {
  const stored = core.journal.getSetting(OPENCODE_MODELS_SETTING);
  if (!Array.isArray(stored)) return [];
  return stored.filter((row): row is GatewayModel =>
    row !== null && typeof row === 'object' && typeof (row as GatewayModel).id === 'string' && typeof (row as GatewayModel).name === 'string'
    && !antigravityOnly((row as GatewayModel).id))
    .map(row => {
      const limit = gatewayModelLimits(row.limit?.context, row.limit?.output);
      const efforts = storedEfforts(row.efforts);
      const speeds = storedEfforts(row.speeds);
      return { id: row.id, name: row.name, ...(row.reasoning === true ? { reasoning: true as const } : {}), ...(efforts ? { efforts } : {}),
        ...(speeds?.length ? { speeds } : {}), ...(limit ? { limit } : {}) };
    });
}

/**
 * Both OpenCode versions take the gateway as one more model provider, named after the
 * gateway's kind, beside the ones it already has. The provider is written into
 * the inline configuration the descriptor already sends, so what that carries
 * (the denial of OpenCode's own subagents) is kept. A custom provider lists
 * only the models its configuration names, hence the stored catalog. The key
 * goes by environment, where the provider block tells OpenCode to look.
 * `accountEnv`, the account's environment without the gateway, says where its
 * OpenCode reads its configuration, for a catalog too large to go inline.
 */
export function openCodeGatewayEnv(core: Core, provider: ProviderDescriptor, proxy: SubscriptionProxy, key: string, accountEnv: Record<string, string> = {}): Record<string, string> {
  let base: Record<string, unknown> = {};
  try {
    const declared: unknown = JSON.parse(profileFor(provider)?.env?.['OPENCODE_CONFIG_CONTENT'] ?? '{}');
    if (declared !== null && typeof declared === 'object' && !Array.isArray(declared)) base = declared as Record<string, unknown>;
  } catch {
    // A descriptor whose inline configuration is not JSON keeps the gateway and loses nothing it could have applied.
  }
  const collection = provider.id === OPENCODE_V2 ? 'providers' : 'provider';
  const declaredProviders = base[collection];
  const others = declaredProviders !== null && typeof declaredProviders === 'object' && !Array.isArray(declaredProviders) ? declaredProviders as Record<string, unknown> : {};
  const v2 = provider.id === OPENCODE_V2;
  const models = Object.fromEntries(openCodeGatewayModels(core).flatMap((model) => {
    const entry = {
      name: model.name,
      ...(model.limit && (v2 || (model.limit.context !== undefined && model.limit.output !== undefined)) ? { limit: model.limit } : {}),
      ...(model.reasoning ? v2
        ? { compatibility: { reasoningField: 'reasoning_content' } }
        : { reasoning: true, interleaved: { field: 'reasoning_content' } } : {}),
      ...effortVariants(model.efforts, v2),
    };
    // Each twin is the same model under another key, sending its tier with the real id.
    const twins = (model.speeds ?? []).map(tier => [`${model.id}${SPEED_MARK}${tier}`, v2
      ? { ...entry, modelID: model.id, body: { service_tier: tier } }
      : { ...entry, id: model.id, options: { service_tier: tier } }] as const);
    return [[model.id, entry] as const, ...twins];
  }));
  const connection = v2 ? {
    package: '@opencode/ai/providers/openai-compatible', name: subscriptionProxyName(proxy.kind),
    settings: { baseURL: proxyApiUrl(proxy) }, env: [PROXY_KEY_ENV],
  } : {
    npm: '@ai-sdk/openai-compatible', name: subscriptionProxyName(proxy.kind),
    options: { baseURL: proxyApiUrl(proxy), apiKey: `{env:${PROXY_KEY_ENV}}` },
  };
  const withGateway = (integration: Record<string, unknown>) => JSON.stringify({ ...base, [collection]: { ...others, [proxy.kind]: integration } });
  const env = { [PROXY_KEY_ENV]: key, [PROXY_PREFIX_ENV]: `${proxy.kind}/` };
  const inline = withGateway({ ...connection, models });
  if (Buffer.byteLength(inline) <= INLINE_CONFIG_LIMIT) return { OPENCODE_CONFIG_CONTENT: inline, ...env };
  // Only the models move: OpenCode merges them into the block, and the gateway's address keeps the inline precedence a project's opencode.json cannot override.
  const file = spilledGatewayConfig(core, provider, proxy, accountEnv, { [collection]: { [proxy.kind]: { models } } });
  if (file === null) return { OPENCODE_CONFIG_CONTENT: inline, ...env };
  return { OPENCODE_CONFIG_CONTENT: withGateway(connection), OPENCODE_CONFIG: file, ...env };
}

/**
 * Linux starts no program whose environment holds one string over 128 KiB
 * (`MAX_ARG_STRLEN`): the spawn fails with E2BIG before the agent runs.
 * Windows takes 32,767 characters per variable. A gateway catalog of a few
 * hundred models, each speed tier a twin, passes both in
 * `OPENCODE_CONFIG_CONTENT`. Over this many UTF-8 bytes, which leaves room for
 * what the drivers add later (MCP servers, compaction, context-mode switches),
 * the gateway's models go to a file OpenCode reads through `OPENCODE_CONFIG`
 * instead; the rest, the gateway's address and key included, stays inline and
 * keeps its precedence over the file and over a project's own configuration.
 */
export const INLINE_CONFIG_LIMIT = 24 * 1024;

/**
 * Writes `config` beside the account's own OpenCode configuration, a folder
 * every place its agent runs can read (BoiteOS maps it into a thread's
 * sandbox), under a name OpenCode never loads by itself. Returns its path, or
 * null when it cannot: a profile that names its own `OPENCODE_CONFIG` keeps
 * it, and an unwritable folder leaves the catalog inline.
 */
function spilledGatewayConfig(core: Core, provider: ProviderDescriptor, proxy: SubscriptionProxy, accountEnv: Record<string, string>, config: Record<string, unknown>): string | null {
  // The account's environment is laid over Boite's own when the agent starts, so a variable it leaves unset comes from there.
  const inherited = (name: string) => accountEnv[name] ?? process.env[name];
  if (inherited('OPENCODE_CONFIG') || profileFor(provider)?.env?.['OPENCODE_CONFIG']) {
    warnOnce(core, `${provider.id}:declared`, `subscription proxy: the ${provider.id} profile names its own OPENCODE_CONFIG, so the gateway catalog stays inline, where it may be too large to start the agent`);
    return null;
  }
  const folder = join(resolve(inherited('XDG_CONFIG_HOME') || join(inherited('HOME') || homedir(), '.config')), 'opencode');
  const file = join(folder, `boite-gateway-${provider.id}-${proxy.kind}.json`);
  const text = JSON.stringify(config);
  try {
    let current: string | null = null;
    try {
      current = readFileSync(file, 'utf8');
    } catch {
      // Not written yet.
    }
    if (current !== text) {
      mkdirSync(folder, { recursive: true });
      // Renamed into place: a process starting meanwhile reads the old catalog or the new one, never half of it.
      const temp = `${file}.${process.pid}.tmp`;
      writeFileSync(temp, text);
      try {
        renameSync(temp, file);
      } catch (error) {
        try { unlinkSync(temp); } catch { /* Already gone. */ }
        throw error;
      }
    }
    return file;
  } catch (error) {
    warnOnce(core, `${provider.id}:${folder}`, `subscription proxy: the gateway catalog could not be written to ${file}, so it stays inline, where it may be too large to start the agent: ${error instanceof Error ? error.message : String(error)}`);
    return null;
  }
}

const warned = new Set<string>();
function warnOnce(core: Core, key: string, message: string): void {
  if (warned.has(key)) return;
  warned.add(key);
  core.log('warn', message);
}

const OWN_HARNESS: ReadonlySet<ModelFamily> = new Set(['anthropic', 'openai', 'xai', 'google']);
const OPENCODE_MODEL_ID = /^[A-Za-z0-9][A-Za-z0-9._:@/-]{0,199}$/;

function injectedModel(row: CatalogRow): GatewayModel {
  const { raw, id, name } = row;
  const thinking = raw.thinking as Record<string, unknown> | null | undefined;
  const capabilities = modelCapabilities(raw);
  const budget = positiveTokenLimit(thinking?.min) !== undefined || positiveTokenLimit(thinking?.max) !== undefined || thinking?.dynamic_allowed === true;
  const levels = capabilities.effort?.levels.map(level => level.id).filter(level => level !== 'ultrathink');
  // A model that thinks on a token budget lists no level, yet may take the ones OpenCode sends: only a model with neither takes none.
  const efforts = storedEfforts(levels?.length ? levels : capabilities.capabilityRefusals?.effort && !budget ? [] : undefined);
  const reasoning = !!efforts?.length || budget;
  const limit = gatewayModelLimits(positiveTokenLimit(raw.context_length) ?? raw.context_window, raw.max_output_tokens);
  const speeds = storedEfforts(capabilities.speeds?.map(tier => tier.id));
  return { id, name, ...(reasoning ? { reasoning: true } : {}), ...(efforts ? { efforts } : {}), ...(speeds?.length ? { speeds } : {}), ...(limit ? { limit } : {}) };
}

function openCodeOffered(row: CatalogRow): boolean {
  return OPENCODE_MODEL_ID.test(row.id) && !row.antigravityOnly && (row.family === null || !OWN_HARNESS.has(row.family))
    && (row.endpoints === undefined || row.endpoints.includes('openai'));
}

export function openCodeModels(core: Core, proxy: SubscriptionProxy, rows: CatalogRow[]): ModelInfo[] {
  const catalog = rows.filter(openCodeOffered).map(injectedModel);
  if (JSON.stringify(catalog) !== JSON.stringify(openCodeGatewayModels(core))) core.journal.setSetting(OPENCODE_MODELS_SETTING, catalog);
  // The scale carries no default: with no level picked OpenCode sends none and the model keeps its own.
  return catalog.map(model => ({
    id: `${proxy.kind}/${model.id}`, name: model.name,
    ...(model.efforts?.length ? { effort: { levels: model.efforts.map(level => ({ id: level, label: effortLabel(level) })) } } : {}),
    ...(model.speeds?.length ? { speeds: model.speeds.map(tier => ({ id: tier, label: effortLabel(tier) })) } : {}),
  }));
}

/**
 * The model id an OpenCode session takes for a thread's model at its speed:
 * the twin the gateway's provider block names for that tier, read from the
 * configuration this account's process was given, or the model itself when
 * there is none (no gateway, no speed, or a tier the model does not offer).
 */
export function openCodeSpeedModel(env: Record<string, string>, model: string | null, speed: string | null): string | null {
  const prefix = env[PROXY_PREFIX_ENV];
  if (model === null || speed === null || !prefix || !model.startsWith(prefix)) return model;
  let config: unknown;
  try { config = JSON.parse(env['OPENCODE_CONFIG_CONTENT'] ?? 'null'); }
  catch { return model; }
  const kind = prefix.slice(0, -1);
  // A catalog too large for the environment sits in the file OPENCODE_CONFIG names.
  const models = gatewayModelsIn(config, kind) ?? (env['OPENCODE_CONFIG'] ? gatewayModelsIn(configFile(env['OPENCODE_CONFIG']), kind) : undefined);
  const twin = `${model.slice(prefix.length)}${SPEED_MARK}${speed}`;
  return models && Object.hasOwn(models, twin) ? `${prefix}${twin}` : model;
}

function gatewayModelsIn(config: unknown, kind: string): Record<string, unknown> | undefined {
  const root = config !== null && typeof config === 'object' ? config as Record<string, Record<string, { models?: Record<string, unknown> }> | undefined> : {};
  return (root['providers'] ?? root['provider'])?.[kind]?.models;
}

function configFile(path: string): unknown {
  try { return JSON.parse(readFileSync(path, 'utf8')); }
  catch { return null; }
}

/** The ids of the twins of `models` at their speeds: a picker shows each as its model's Speed row, not as a model. */
export function speedTwinIds(models: ModelInfo[]): Set<string> {
  return new Set(models.flatMap(model => (model.speeds ?? []).map(tier => `${model.id}${SPEED_MARK}${tier.id}`)));
}
