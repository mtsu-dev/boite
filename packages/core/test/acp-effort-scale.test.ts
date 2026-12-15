import { expect, test } from 'bun:test';
import type { SessionConfigOption } from '@agentclientprotocol/sdk/unstable';
import { effortFrom } from '../src/drivers/acp/models.ts';

const option = (values: string[], currentValue: string): SessionConfigOption => ({
  type: 'select', id: 'effort', category: 'thought_level', name: 'Thinking', currentValue,
  options: values.map(value => ({ value, name: value })),
});
const ids = (values: string[], current: string) => effortFrom(option(values, current))?.levels.map(level => level.id);

test('the value an agent lists for its own level is no stop of the scale', () => {
  // OpenCode 2 over ACP, a gateway model with no levels configured: its own three, then `default`.
  expect(effortFrom(option(['low', 'medium', 'high', 'default'], 'default'))).toEqual({
    levels: [{ id: 'low', label: 'low' }, { id: 'medium', label: 'medium' }, { id: 'high', label: 'high' }],
  });
  // An agent with no such value keeps the level it is on as the default.
  expect(effortFrom(option(['low', 'medium', 'high'], 'medium'))?.default).toBe('medium');
  expect(effortFrom(option(['default'], 'default'))).toBeNull();
});

test('levels an agent lists out of order go from the least effort to the most', () => {
  // OpenCode 1 puts the levels its configuration adds after its own.
  expect(ids(['low', 'high', 'none', 'xhigh', 'max', 'default'], 'default')).toEqual(['none', 'low', 'high', 'xhigh', 'max']);
  // A scale with a word of the agent's own keeps the agent's order.
  expect(ids(['turbo', 'low', 'high'], 'low')).toEqual(['turbo', 'low', 'high']);
});
