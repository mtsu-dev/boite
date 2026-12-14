import type { ProviderDescriptor } from '@boite/contracts';
import { profileFor } from '../../providers/resolve.ts';
import { PROXY_URL_ENV } from '../../subscription-proxy/config.ts';
import type { BackgroundCompactionSetting } from '../types.ts';

/**
 * Whether Codex compacts in the background by itself for this provider and
 * account environment (`features.async_compaction`, Codex 0.177). Codex runs
 * it only over remote compaction, its `v2` protocol, which the built-in
 * OpenAI provider has. Another provider named in the profile's launch
 * arguments may not, and the subscription proxy has not run it in a live
 * check (2026-12-14: no background compaction started through it before the
 * gateway answered 429), so the core keeps its own copy for both.
 */
export function compactsInBackground(provider: ProviderDescriptor, accountEnv: Record<string, string>): boolean {
  if (accountEnv[PROXY_URL_ENV]) return false;
  return !(profileFor(provider)?.launch?.args ?? []).some(arg => /(^|\s|=|")model_provider\s*=/.test(arg));
}

/**
 * The share of the model's context window where Codex starts its background
 * compaction (`model_async_compact_threshold_percent`, 1 to 100), so it starts
 * at `startRatio` of the token limit as the core's own copy would. Codex reads
 * a share of the window, not of the limit; null when the window is unknown,
 * which keeps Codex's own default (65%).
 */
export function asyncThresholdPercent(setting: BackgroundCompactionSetting, window: number | null): number | null {
  if (setting.tokens === null || window === null || window <= 0) return null;
  return Math.min(100, Math.max(1, Math.round(setting.ratios.startRatio * setting.tokens / window * 100)));
}

/**
 * The launch arguments that turn Codex's background compaction on for a
 * thread whose `backgroundCompaction` setting is on with a token limit. Empty
 * otherwise, or where Codex cannot run it (`compactsInBackground`).
 */
export function asyncCompactionArgs(provider: ProviderDescriptor, accountEnv: Record<string, string>, setting: BackgroundCompactionSetting | undefined, window: number | null): string[] {
  if (setting === undefined || !setting.background || setting.tokens === null || !compactsInBackground(provider, accountEnv)) return [];
  const percent = asyncThresholdPercent(setting, window);
  return [
    '--config', 'features.async_compaction.enabled=true',
    ...(percent === null ? [] : ['--config', `features.async_compaction.model_async_compact_threshold_percent=${percent}`]),
    '--config', 'suppress_unstable_features_warning=true',
  ];
}
