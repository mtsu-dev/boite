import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { DecisionAsk, QuestionAnswer } from '@boite/contracts';
import { Store } from '../lib/store.svelte';
import DecisionCard from './DecisionCard.svelte';

let mounted: ReturnType<typeof mount> | undefined;
afterEach(async () => {
  if (mounted) await unmount(mounted);
  mounted = undefined;
  document.body.innerHTML = '';
});
const settle = async () => { for (let i = 0; i < 10; i++) { await Promise.resolve(); flushSync(); } };
const decision: DecisionAsk = {
  lines: ['git push origin fix/login', 'one commit: fix the login redirect', 'a tag v1.2.3', 'the changelog line', 'the CI run it starts', 'nothing else'],
  notDone: 'no pull request, no merge',
  review: { kind: 'diff' },
};

function render(props: { answer?: QuestionAnswer | null; pending?: boolean; respond?: (optionId: 'go' | 'later') => Promise<unknown> } = {}) {
  const respond = vi.fn(props.respond ?? (async () => true));
  mounted = mount(DecisionCard, { target: document.body, props: { store: new Store(), threadId: 't-mochi', questionId: 'qst_1', text: 'Push the login fix?', decision, answer: props.answer ?? null, pending: props.pending ?? true, respond } });
  flushSync();
  return respond;
}

test('an open card shows its title, every line that goes and what is not done, then Not yet, Review and Go, Go last', async () => {
  const respond = render();
  expect(document.querySelector('[data-testid="decision-title"]')!.textContent).toBe('Push the login fix?');
  expect([...document.querySelectorAll('[data-testid="decision-lines"] li')].map(li => li.textContent)).toEqual(decision.lines);
  expect(document.querySelector('[data-testid="decision-not-done"]')!.textContent).toBe('Not done: no pull request, no merge');
  const buttons = [...document.querySelectorAll('.decision-actions button')].map(button => button.getAttribute('data-testid'));
  expect(buttons).toEqual(['decision-later', 'decision-review', 'decision-go']);
  document.querySelector<HTMLButtonElement>('[data-testid="decision-go"]')!.click();
  await settle();
  expect(respond).toHaveBeenCalledExactlyOnceWith('go');
  // One answer per card: the pair stays pressed while it travels.
  expect(document.querySelector<HTMLButtonElement>('[data-testid="decision-later"]')!.disabled).toBe(true);
  document.querySelector<HTMLButtonElement>('[data-testid="decision-go"]')!.click();
  await settle();
  expect(respond).toHaveBeenCalledOnce();
});

test('a refused answer gives the pair back', async () => {
  const respond = render({ respond: async () => false });
  document.querySelector<HTMLButtonElement>('[data-testid="decision-later"]')!.click();
  await settle();
  expect(respond).toHaveBeenCalledExactlyOnceWith('later');
  expect(document.querySelector<HTMLButtonElement>('[data-testid="decision-go"]')!.disabled).toBe(false);
});

test('an answered card folds to one row that says what the owner chose', () => {
  const respond = render({ answer: { optionIds: ['later'] }, pending: false });
  const row = document.querySelector('[data-testid="decision-card"]')!;
  expect([row.getAttribute('data-state'), row.getAttribute('data-outcome')]).toEqual(['answered', 'later']);
  expect(row.querySelector('[data-testid="decision-verdict"]')!.textContent).toBe('Not yet');
  expect(row.querySelector('[data-testid="decision-lines"]')).toBeNull();
  const toggle = row.querySelector<HTMLButtonElement>('button')!;
  toggle.click();
  flushSync();
  expect([...row.querySelectorAll('[data-testid=decision-lines] li')].map(li => li.textContent)).toEqual(decision.lines);
  expect(row.querySelector('[data-testid=decision-not-done]')!.textContent).toContain(decision.notDone);
  expect(row.querySelector('.decision-actions')).toBeNull();
  expect(respond).not.toHaveBeenCalled();
});
