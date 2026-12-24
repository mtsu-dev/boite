import { DSH_PROVIDER_ID, dshSourceName, type ModelInfo } from '@boite/contracts';
import { isNamedModel, orderedModels, type FavoriteModel } from './model-order';

/**
 * Rows the model column draws before its show-all row while nothing is typed.
 * An ACP agent can list hundreds (OpenCode answered 534), each row a button, a
 * favorite button and an icon; typing narrows the list, so a query shows all.
 */
export const FIRST_MODELS = 60;

export interface ModelGroup {
  /** The provider route, including the upstream provider behind a gateway. */
  key: string;
  models: ModelInfo[];
}

/** OpenCode wraps gateway routes once; model ids after the upstream provider may themselves contain slashes. */
export function modelSource(model: ModelInfo): string {
  const slash = model.id.indexOf('/');
  if (slash <= 0) return '';
  const provider = model.id.slice(0, slash);
  if (provider !== 'douane' && provider !== 'cliproxyapi') return provider;
  const upstream = model.id.indexOf('/', slash + 1);
  return upstream > slash + 1 ? model.id.slice(0, upstream) : provider;
}

/** The rows of one provider's column. DeepSeek Harness's come sorted by source, Auto first. */
export function pickerModels(providerId: string, models: ModelInfo[]): ModelInfo[] {
  return providerId === DSH_PROVIDER_ID ? models.filter(isNamedModel) : orderedModels(models);
}

/** The words over a group: the route as the agent writes it, or who serves a DeepSeek model. */
export function groupLabel(providerId: string | undefined, key: string): string {
  return providerId === DSH_PROVIDER_ID ? dshSourceName(key) : key;
}

/** A row under its group's label, which its name (`dshModel`) need not repeat. */
export function nameInGroup(model: ModelInfo, label: string): string {
  const suffix = ` · ${label}`;
  return model.name.endsWith(suffix) ? model.name.slice(0, -suffix.length) : model.name;
}

/** One label per prefix, the groups in the order the agent first mentioned each. */
export function groupModels(models: ModelInfo[]): ModelGroup[] {
  const byKey = new Map<string, ModelGroup>();
  for (const model of models) {
    const key = modelSource(model);
    const group = byKey.get(key);
    if (group) group.models.push(model);
    else byKey.set(key, { key, models: [model] });
  }
  return [...byKey.values()];
}

/** The first rows of a long list, plus the current model wherever it sits. */
export function firstModels(models: ModelInfo[], current: (model: ModelInfo) => boolean): ModelInfo[] {
  if (models.length <= FIRST_MODELS) return models;
  const first = models.slice(0, FIRST_MODELS);
  const chosen = models.slice(FIRST_MODELS).find(current);
  return chosen ? [...first, chosen] : first;
}

/** The favorite model ids of one provider account, read once per list instead of once per row. */
export function favoriteIds(favorites: FavoriteModel[], providerId: string | undefined, accountId: string | null | undefined): Set<string> {
  return new Set(favorites.filter((f) => f.providerId === providerId && f.accountId === accountId).map((f) => f.model.id));
}

/** Search the displayed family and every historical ID it replaced. */
export function modelMatches(model: ModelInfo, words: readonly string[]): boolean {
  const searchable = [model.id, model.name, ...(model.aliases ?? []).map(alias => alias.id)].join(' ').toLowerCase();
  return words.every(word => searchable.includes(word));
}
