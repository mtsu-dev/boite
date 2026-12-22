import type { ProviderDescriptor } from '@boite/contracts';
import { profileFor } from '../../providers/resolve.ts';
import { PROXY_URL_ENV } from '../../subscription-proxy/config.ts';
import type { SessionContext } from '../types.ts';

/**
 * Whether Codex compacts in the background by itself for this provider and
 * account environment (`features.async_compaction`, Codex 0.177). Codex runs
 * it only over remote compaction, its `v2` protocol, which the built-in
 * OpenAI provider has. Another provider named in the profile's launch
 * arguments may not, and the subscription proxy has not run it in a live
 * check (2026-12-14: no background compaction started through it before the
 * gateway answered 429), so the core keeps its own copy for both.
 */
function compactsInBackground(provider: ProviderDescriptor, accountEnv: Record<string, string>): boolean {
  if (accountEnv[PROXY_URL_ENV]) return false;
  return !(profileFor(provider)?.launch?.args ?? []).some(arg => /(^|\s|=|")model_provider\s*=/.test(arg));
}

/**
 * The share of the model's context window where Codex starts its background
 * compaction (`model_async_compact_threshold_percent`, 1 to 100), so it starts
 * at `startRatio` of the token limit as the core's own copy would. Codex reads
 * a share of the window, not of the limit. Until a turn reports the window
 * the core keeps making copies, since Codex's default may be past the limit.
 */
export function asyncThresholdPercent(ctx: SessionContext): number | null {
  const setting = ctx.backgroundCompaction?.();
  const window = ctx.thread.context?.window;
  if (!setting?.background || setting.tokens === null || window == null || window <= 0) return null;
  if (!compactsInBackground(ctx.provider, ctx.accountEnv)) return null;
  return Math.min(100, Math.max(1, Math.round(setting.ratios.startRatio * setting.tokens / window * 100)));
}

/**
 * Whether this Codex (`codexMinor`) takes the percentage: 0.163 and later. An
 * older one knows `features.async_compaction` as a plain switch at most, and
 * refuses to open a thread that gives it more.
 */
export const takesAsyncThreshold = (codex: number): boolean => codex >= 163;

/** Codex reads these once, as the thread opens. */
export function asyncCompactionConfig(percent: number): Record<string, unknown> {
  return {
    'features.async_compaction.enabled': true,
    'features.async_compaction.model_async_compact_threshold_percent': percent,
    suppress_unstable_features_warning: true,
  };
}
