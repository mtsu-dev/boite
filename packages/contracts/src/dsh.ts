import type { EffortLevel, ModelInfo } from './providers';
import type { ProviderId } from './ids';

/**
 * DeepSeek Harness (`dsh`, npm `@deepseek-ai/dsh`) runs in Boite behind Douane
 * alone. It has no sign-in of its own in Boite and never reaches an API
 * directly: every request goes to the one Douane route below, through a relay
 * the core runs, and the agent holds no credential (docs/providers.md, dsh).
 */
export const DSH_PROVIDER_ID: ProviderId = 'dsh';

/** The one gateway route a dsh turn may spend: Douane's OpenCode Go subscription, its DeepSeek model. */
export const DSH_GATEWAY_ROUTE = 'opencode_go/deepseek-v4.1-flash';

/** The Douane pool that route draws from, as `/v1/quotas` names it. */
export const DSH_GATEWAY_POOL = 'opencode_go';

/** The context window of that model, in tokens. */
export const DSH_CONTEXT_WINDOW = 1_000_000;

/** The reasoning efforts that model takes, lowest first; `max` when none is picked. */
export const DSH_EFFORT_LEVELS: readonly EffortLevel[] = [
  { id: 'off', label: 'Off' },
  { id: 'low', label: 'Low' },
  { id: 'high', label: 'High' },
  { id: 'max', label: 'Max' },
];
export const DSH_DEFAULT_EFFORT = 'max';

/**
 * The only model dsh offers. Static: a probe answers this list and never adds
 * another model the gateway serves, and the shipped descriptor carries the same.
 */
export const DSH_MODEL: Readonly<ModelInfo> = {
  id: DSH_GATEWAY_ROUTE,
  name: 'DeepSeek V4.1 Flash 1214',
  default: true,
  effort: { levels: DSH_EFFORT_LEVELS.map(level => ({ ...level })), default: DSH_DEFAULT_EFFORT },
};

/** A fresh copy of the model list, for a caller that may hand it on. */
export function dshModels(): ModelInfo[] {
  return [{ ...DSH_MODEL, effort: { levels: DSH_EFFORT_LEVELS.map(level => ({ ...level })), default: DSH_DEFAULT_EFFORT } }];
}
