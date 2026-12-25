import { expect, test, vi } from 'vitest';
import { threadDecision } from './idle-parts';
import { parts } from './nested-parts';

vi.mock('../components/ThreadDecision.svelte', () => ({ default: 'head' }));
vi.mock('../components/QuestionCard.svelte', () => ({ default: 'card' }));

test('the question at the top of the composer comes with its card', async () => {
  await threadDecision.load();
  expect(parts.QuestionCard.current).toBe('card');
});
