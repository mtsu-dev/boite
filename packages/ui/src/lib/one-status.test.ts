import { expect, test } from 'vitest';
import type { AgentSettingAsk, QuestionRequest, SettingCardAsk } from '@boite/contracts';
import { asksDocked } from './one-status';
import type { Store } from './store.svelte';

const store = (asks: Partial<QuestionRequest>[]) => ({ openThread: { id: 't1' }, pendingQuestions: asks.map((ask, at) => ({ id: `q${at}`, threadId: 't1', ...ask })) }) as unknown as Store;

test('only asynchronous settings requests join ordinary questions at the open composer', () => {
  const setting: SettingCardAsk = { kind: 'open', page: 'general', section: null };
  const agentSetting: AgentSettingAsk = { agentId: 'a1', agentName: 'Iris', key: 'name', previous: 'Iris', value: 'Nova' };
  expect(asksDocked(store([{}]), 't1')).toBe(true);
  expect(asksDocked(store([{ setting }]), 't1')).toBe(false);
  expect(asksDocked(store([{ setting, async: true }]), 't1')).toBe(true);
  expect(asksDocked(store([{ agentSetting }]), 't1')).toBe(false);
  expect(asksDocked(store([{ agentSetting, async: true }]), 't1')).toBe(true);
  expect(asksDocked(store([{}]), 't2')).toBe(false);
});
