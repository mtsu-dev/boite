import { DSH_AUTO_MODEL, dshModel, dshModels, DSH_PROVIDER_ID, resolveModelSelection, type ModelInfo } from '@boite/contracts';
import { isNamedModel } from './model-order';

export interface ModelDefault { model: string; effort: string | null }
export type ModelDefaults = Record<string, ModelDefault>;
const level = (id: string, label: string) => ({ id, label });
const LOW_TO_XHIGH = [level('low', 'Low'), level('medium', 'Medium'), level('high', 'High'), level('xhigh', 'Extra high')];

/**
 * The model each provider starts on before the user picks one, with the
 * effort scale its agent reported. The composer shows this scale until the
 * account's catalog is read, so a new thread offers reasoning levels at once;
 * the catalog's own entry replaces it as soon as it arrives.
 */
export const BUILT_IN_MODELS: Readonly<Record<string, ModelInfo>> = {
  claude: { id: 'claude-opus-5-6', name: 'Opus 5.6', effort: { default: 'medium', levels: [...LOW_TO_XHIGH, level('max', 'Max'),
    { ...level('ultrathink', 'Ultrathink'), description: 'Extended thinking, asked for in the prompt' }] } },
  codex: { id: 'gpt-6.3-astra', name: 'GPT 6.3 Astra', effort: { default: 'medium', levels: [...LOW_TO_XHIGH, level('max', 'Max'), level('ultra', 'Ultra'), level('persistent', 'Persistent')] } },
  grok: { id: 'grok-4.7', name: 'Grok 4.7', effort: { default: 'high', levels: LOW_TO_XHIGH } },
  // Douane's Auto; the account's list replaces it when this Douane has none.
  [DSH_PROVIDER_ID]: dshModel(DSH_AUTO_MODEL, 'DeepSeek Flash')
};
/**
 * Earlier built-in models, on which a device may have saved its choice. Such a
 * choice keeps its model and level while the account lists that model, and
 * moves like the built-in one once it does not.
 */
export const FORMER_BUILT_IN_MODELS: Readonly<Record<string, readonly ModelInfo[]>> = {
  claude: [{ ...BUILT_IN_MODELS.claude!, id: 'claude-opus-5-5', name: 'Opus 5.5' }]
};
export const INITIAL_MODEL_DEFAULTS: ModelDefaults = Object.fromEntries(Object.entries(BUILT_IN_MODELS)
  .map(([providerId, model]) => [providerId, { model: model.id, effort: model.effort?.default ?? null }]));
export const DEFAULT_MODEL_NAMES: Record<string, string> = {
  ...Object.fromEntries([...Object.values(BUILT_IN_MODELS), ...Object.values(FORMER_BUILT_IN_MODELS).flat()].map((model) => [model.id, model.name])),
  // The names the small title models fall back on before a probe (`TITLE_MODEL_DEFAULTS`).
  ...Object.fromEntries(dshModels().map(model => [model.id, model.name])),
  'haiku': 'Haiku',
  'claude-haiku-5-5': 'Haiku 5.5',
  'claude-haiku-4-5': 'Haiku 4.5',
  'claude-haiku-4-5-20251001': 'Haiku 4.5',
  'gpt-6-luna': 'GPT 6 Luna',
  'gpt-5.6-luna': 'GPT 5.6 Luna',
  'gpt-5.4-mini': 'GPT 5.4 mini'
};

export function defaultEffortFor(model: ModelInfo, ...preferred: (string | null | undefined)[]): string | null {
  const scale = model.effort;
  if (!scale) return null;
  return preferred.find(effort => scale.levels.some(level => level.id === effort)) ?? scale.default ?? null;
}

/** Only choose ids the account's descriptor or probe actually offers. */
export function resolveModelDefault(providerId: string, models: ModelInfo[]): ModelDefault | null {
  const preferred = INITIAL_MODEL_DEFAULTS[providerId];
  const selection = resolveModelSelection(models, preferred?.model, preferred?.effort);
  const model = selection?.model ??
    models.find((m) => m.default) ?? models.find((m) => !m.legacy) ?? models[0];
  if (!model) return null;
  return { model: model.id, effort: defaultEffortFor(model, selection?.effort, selection?.alias?.effort) };
}

/**
 * What replaces a built-in default the account's catalog does not list, `saved`
 * naming the earlier one a choice still holds: a later revision of the same
 * model (`claude-opus-5-6` to `claude-opus-5-6-20270101`), else the catalog's
 * own default, its first current model, its first model. Claude's catalog names
 * the level each model starts on; the others start on the built-in one.
 */
export function fallbackModelDefault(providerId: string, models: ModelInfo[], saved?: string | null): ModelDefault | null {
  const named = models.filter(isNamedModel);
  const builtIn = INITIAL_MODEL_DEFAULTS[providerId];
  const listed = (id: string | null | undefined) => id ? named.find((m) => m.id === id) ?? named.find((m) => m.id.startsWith(`${id}-`)) : undefined;
  const model = listed(saved) ?? listed(builtIn?.model) ??
    named.find((m) => m.default) ?? named.find((m) => !m.legacy) ?? named[0];
  if (!model) return null;
  const preferred = providerId === 'claude' ? model.effort?.default : builtIn?.effort;
  return { model: model.id, effort: defaultEffortFor(model, preferred) };
}
