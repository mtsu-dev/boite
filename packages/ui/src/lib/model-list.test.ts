import { expect, test } from 'vitest';
import { dshModel, type ModelInfo } from '@boite/contracts';
import { FIRST_MODELS, favoriteIds, firstModels, groupLabel, groupModels, nameInGroup, pickerModels } from './model-list';
import { isNamedModel, orderedModels, readFavorites, FAVORITES_KEY } from './model-order';

const models = (count: number): ModelInfo[] =>
  Array.from({ length: count }, (_, index) => ({ id: `vendor${index % 3}/model-${index}`, name: `Model ${index}` }) as ModelInfo);

test('a long list keeps its first rows and the current model wherever it sits', () => {
  const all = models(534);
  expect(firstModels(all, () => false)).toHaveLength(FIRST_MODELS);
  const kept = firstModels(all, (model) => model.id === 'vendor1/model-400');
  expect(kept).toHaveLength(FIRST_MODELS + 1);
  expect(kept.at(-1)?.id).toBe('vendor1/model-400');
  // Already among the first rows: nothing is added twice.
  expect(firstModels(all, (model) => model.id === 'vendor0/model-3')).toHaveLength(FIRST_MODELS);
  const short = models(22);
  expect(firstModels(short, () => false)).toBe(short);
});

test('models group by the prefix of their id in first-seen order', () => {
  const groups = groupModels([...models(4), { id: 'bare', name: 'Bare' } as ModelInfo]);
  expect(groups.map((group) => [group.key, group.models.length])).toEqual([['vendor0', 2], ['vendor1', 1], ['vendor2', 1], ['', 1]]);
});

test('gateway groups keep the upstream provider and leave slashes in model names alone', () => {
  const all = [
    { id: 'douane/opencode/minimax-m3.1-flash-free', name: 'MiniMax' },
    { id: 'douane/openrouter/minimax/minimax-m3.1-flash:free', name: 'MiniMax' },
    { id: 'douane/openrouter/cohere/north-mini:free', name: 'North Mini' },
    { id: 'cliproxyapi/opencode_go/kimi-k3', name: 'Kimi' },
    { id: 'openrouter/minimax/minimax-m3.1-flash:free', name: 'Native MiniMax' },
    { id: 'douane/legacy-model', name: 'Legacy' },
  ];
  expect(groupModels(all).map(group => [group.key, group.models.length])).toEqual([
    ['douane/opencode', 1], ['douane/openrouter', 2], ['cliproxyapi/opencode_go', 1], ['openrouter', 1], ['douane', 1],
  ]);
});

test('favorite ids are the ones of this provider account only', () => {
  const model = (id: string) => ({ id, name: id }) as ModelInfo;
  const ids = favoriteIds([
    { providerId: 'opencode', accountId: 'a', model: model('x') },
    { providerId: 'opencode', accountId: 'b', model: model('y') },
    { providerId: 'claude', accountId: 'a', model: model('z') },
  ], 'opencode', 'a');
  expect([...ids]).toEqual(['x']);
});

test('default aliases are hidden even when their ids resolve to a named model', () => {
  expect(orderedModels([{ id: 'claude-opus-5', name: 'Default (recommended)' }, { id: 'auto', name: 'Automatic' }])).toEqual([]);
});
test('only named models are listed, with frontier models ahead of lightweight and legacy ones', () => {
  const models = ['default', 'gpt-6-mini', 'gpt-5.5', 'gpt-6-astra', 'gpt-5.6'].map((id) => ({ id, name: id }));
  expect(orderedModels(models).map((m) => m.id)).toEqual(['gpt-6-astra', 'gpt-5.6', 'gpt-5.5', 'gpt-6-mini']);
});
test('a model that Douane makes is named by its id alone, whatever its name', () => {
  const named = (id: string, name = id) => isNamedModel({ id, name });
  expect([named('auto/deepseek-flash'), named('auto/quick', 'DeepSeek Auto · Auto')]).toEqual([true, true]);
  expect([named('auto'), named('default[1m]'), named('openrouter/auto', 'Auto')]).toEqual([false, false, false]);
});
test('favorites survive reload and malformed storage is ignored', () => {
  localStorage.setItem(FAVORITES_KEY, JSON.stringify([{ providerId: 'codex', accountId: 'a', model: { id: 'gpt-6-astra', name: 'Astra' } }, null]));
  expect(readFavorites()).toHaveLength(1);
  localStorage.setItem(FAVORITES_KEY, '{');
  expect(readFavorites()).toEqual([]);
  localStorage.removeItem(FAVORITES_KEY);
});

test('DeepSeek Harness keeps its Auto first and its sources in order, each group under the name of who serves it', () => {
  const models = [dshModel('auto/deepseek-flash', 'DeepSeek Flash'), dshModel('auto/quick', 'My Auto'), dshModel('opendesign/deepseek-v4.1-flash-eco', 'DeepSeek V4.1 Flash Eco'),
    dshModel('opencode_go/deepseek-v4-pro', 'DeepSeek V4 Pro')];
  expect(pickerModels('dsh', models)).toEqual(models);
  const groups = groupModels(models).map(({ key, models: rows }) => { const label = groupLabel('dsh', key); return [label, rows.map(row => nameInGroup(row, label))]; });
  expect(groups).toEqual([['Auto', ['DeepSeek Flash', 'My Auto']], ['OpenDesign', ['DeepSeek V4.1 Flash Eco']], ['OpenCode Go', ['DeepSeek V4 Pro']]]);
  expect(groupLabel('opencode', 'opencode_go')).toBe('opencode_go');
});
