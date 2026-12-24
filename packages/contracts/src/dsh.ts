import type { EffortLevel, ModelInfo } from './providers';
import type { ProviderId } from './ids';

/**
 * DeepSeek Harness (`dsh`, npm `@deepseek-ai/dsh`) runs in Boite behind Douane
 * alone. It has no sign-in of its own in Boite and never reaches an API
 * directly: every request goes to a DeepSeek route of Douane, through a relay
 * the core runs, and the agent holds no credential (docs/providers.md, dsh).
 */
export const DSH_PROVIDER_ID: ProviderId = 'dsh';

/** The DeepSeek model of Douane's OpenCode Go subscription, the one source every version of this agent has offered. */
export const DSH_GATEWAY_ROUTE = 'opencode_go/deepseek-v4.1-flash';

/** Not a gateway route: the relay sends each request to a subscription that still has quota. */
export const DSH_AUTO_MODEL = 'auto/deepseek-flash';

/**
 * The Douane pools Auto draws from, in the order it tries them: subscriptions
 * alone, never one billed per token (OpenRouter, Refuseless), which the user
 * picks by name. Mistral is last: it serves an older checkpoint.
 */
export const DSH_AUTO_POOLS: readonly string[] = ['opendesign', 'nexus', 'opencode_go', 'mistral'];

/** The context window of these models, in tokens. */
export const DSH_CONTEXT_WINDOW = 1_000_000;

/** The reasoning efforts these models take, lowest first; `max` when none is picked. */
export const DSH_EFFORT_LEVELS: readonly EffortLevel[] = [
  { id: 'off', label: 'Off' },
  { id: 'low', label: 'Low' },
  { id: 'high', label: 'High' },
  { id: 'max', label: 'Max' },
];
export const DSH_DEFAULT_EFFORT = 'max';

const SOURCE_NAMES: Readonly<Record<string, string>> = {
  auto: 'Auto', opencode_go: 'OpenCode Go', opendesign: 'OpenDesign', openrouter: 'OpenRouter',
  nexus: 'Fireworks Nexus', mistral: 'Mistral', refuseless: 'Refuseless', deepseek: 'DeepSeek',
};

/** Who serves a DeepSeek model, by the first segment of its id: `opencode_go/...` is OpenCode Go. */
export function dshSourceName(id: string): string {
  const pool = id.split('/', 1)[0]!;
  return Object.hasOwn(SOURCE_NAMES, pool) ? SOURCE_NAMES[pool]! : pool.split(/[-_]+/).filter(Boolean).map(word => word[0]!.toUpperCase() + word.slice(1)).join(' ');
}

/** One row of the list. Its name carries the source, since several sources serve the same model. */
export function dshModel(id: string, name: string, efforts?: readonly string[]): ModelInfo {
  const levels = DSH_EFFORT_LEVELS.filter(level => !efforts || efforts.includes(level.id)).map(level => ({ ...level }));
  return { id, name: `${name} · ${dshSourceName(id)}`, default: id === DSH_AUTO_MODEL,
    effort: { levels, default: levels.at(-1)!.id } };
}

/** What dsh offers before a probe read the gateway's own list, as its shipped descriptor carries it. */
export function dshModels(): ModelInfo[] {
  return [dshModel(DSH_AUTO_MODEL, 'DeepSeek Flash'), dshModel(DSH_GATEWAY_ROUTE, 'DeepSeek V4.1 Flash 1214')];
}

/** The Douane pools a selection draws from, as `/v1/quotas` names them. */
export function dshPools(model: string | null): readonly string[] {
  return !model || model === DSH_AUTO_MODEL ? DSH_AUTO_POOLS : [model.split('/', 1)[0]!.toLowerCase()];
}
