import { expect, vi } from 'vitest';
import { flushSync } from 'svelte';
import { store } from '../lib/store.svelte';
import { SEEDED_THINKING, STREAMED_TOOL_INPUT, query, sendPrompt, test, waitFor, mountOnFake } from '../test/app';

vi.mock('@tauri-apps/plugin-opener', () => import('../test/opener'));

/** Opens the steps of the last turn, once it has ended. Every test's fake numbers its turns alike, and an opened one stays so for the session. */
async function openSteps(): Promise<void> {
  const steps = () => document.querySelector<HTMLButtonElement>(`[data-turn="${store.openThread?.turns.at(-1)?.id}"] [data-testid=turn-steps]`);
  await waitFor(() => store.openThread?.status === 'idle' && steps() !== null);
  if (steps()!.getAttribute('aria-expanded') === 'false') steps()!.click();
  flushSync();
}

test('a thinking part is folded, opens on its toggle, and a new turn shows it before the answer', async ({ app: _app }) => {
  await waitFor(() => document.querySelector('[data-thread-id="t-trace"]') !== null);
  query<HTMLButtonElement>('[data-thread-id="t-trace"]').click();
  await waitFor(() => store.openThread?.id === 't-trace');
  // A finished turn keeps its answer: how long it worked opens the rest.
  await openSteps();
  await waitFor(() => document.querySelector('[data-testid=thinking-part]') !== null);

  const toggle = query<HTMLButtonElement>('[data-testid=thinking-toggle]');
  expect(toggle.getAttribute('aria-expanded')).toBe('false');
  // The folded row names the thought: its first sentence, not the bare word.
  expect(query('[data-testid=thinking-label]').textContent).toContain(SEEDED_THINKING);
  expect(document.querySelector('[data-testid=thinking-text]')).toBeNull();

  toggle.click();
  await waitFor(() => document.querySelector('[data-testid=thinking-text]') !== null);
  expect(query('[data-testid=thinking-text]').textContent).toContain(SEEDED_THINKING);
  expect(query<HTMLButtonElement>('[data-testid=thinking-toggle]').getAttribute('aria-expanded')).toBe('true');

  // A new turn on the same thread: the reasoning part comes before the answer.
  const before = store.openThread?.messages.length ?? 0;
  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'what the trace panel needs';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();

  await waitFor(() => (store.openThread?.messages.length ?? 0) === before + 2);
  const answer = store.openThread?.messages.at(-1);
  await waitFor(() => answer?.state === 'complete');
  expect(answer?.parts[0]).toEqual({
    type: 'thinking',
    text: 'thinking about: what the trace panel needs',
    startedAt: expect.any(Number), finishedAt: expect.any(Number)
  });
  expect(answer?.parts[1]).toEqual({ type: 'text', text: 'what the trace panel needs' });
  expect(document.querySelectorAll('[data-testid=thinking-part]').length).toBe(1);
  await openSteps();
  await waitFor(() => document.querySelectorAll('[data-testid=thinking-part]').length === 2);
});

test('an async question waits at the top of the composer card, stacked, and its turn draws no second copy', async ({ app: _app }) => {
  query<HTMLButtonElement>('[data-testid=new-thread]').click();
  await waitFor(() => store.draft !== null);

  await sendPrompt('[ask] one');
  await waitFor(() => document.querySelectorAll('[data-testid=activity-question]').length === 1);
  await waitFor(() => store.openThread?.status === 'idle');
  // The composer answers the waiting question until its fold sets it aside for an ordinary prompt.
  expect(document.querySelector('[data-testid=composer-reply]')).not.toBeNull();
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => document.querySelector('[data-testid=composer-reply]') === null);
  expect(query('[data-testid=activity-question-toggle]').getAttribute('aria-expanded')).toBe('false');
  await sendPrompt('[ask] two');
  await waitFor(() => document.querySelectorAll('[data-testid=activity-question]').length === 2);
  expect(query('[data-testid=activity-question-toggle]').getAttribute('aria-expanded')).toBe('false');
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => query('[data-testid=activity-question-toggle]').getAttribute('aria-expanded') === 'true');

  // New arrivals leave the oldest up; the top of the composer card is their one copy, never the timeline.
  expect(query('[data-testid=activity-question-index]').textContent).toBe('Question 1 of 2');
  expect(document.querySelectorAll('[data-testid=question-docked]').length).toBe(0);
  const cards = Array.from(document.querySelectorAll('[data-testid=composer] [data-testid=question-card]'));
  expect(cards.length).toBe(2);
  expect(cards.every((card) => card.closest('[data-testid=thread-decision]'))).toBe(true);
  expect(document.querySelector('[data-testid=timeline] [data-testid=question-card]')).toBeNull();
  const visible = () => Array.from(document.querySelectorAll<HTMLElement>('[data-testid=activity-question]')).filter((el) => !el.hidden);
  expect(visible().length).toBe(1);
  const oldest = visible()[0]?.dataset.question;
  query<HTMLButtonElement>('[data-testid=activity-question-next]').click();
  await waitFor(() => query('[data-testid=activity-question-index]').textContent === 'Question 2 of 2');
  expect(visible()[0]?.dataset.question).not.toBe(oldest);
  query<HTMLButtonElement>('[data-testid=activity-question-prev]').click();
  await waitFor(() => query('[data-testid=activity-question-index]').textContent === 'Question 1 of 2');
  expect(visible()[0]?.dataset.question).toBe(oldest);

  // Answered from the card, it leaves it and folds to its answer in its turn.
  const first = visible()[0]!;
  first.querySelector<HTMLButtonElement>('[data-testid=question-option]')?.click();
  await waitFor(() => !first.querySelector<HTMLButtonElement>('[data-testid=question-submit]')?.disabled);
  first.querySelector<HTMLButtonElement>('[data-testid=question-submit]')?.click();
  await waitFor(() => document.querySelectorAll('[data-testid=activity-question]').length === 1);
  expect(document.querySelector('[data-testid=activity-question-index]')).toBeNull();
  await waitFor(() => document.querySelectorAll('[data-testid=timeline] [data-testid=question-verdict]').length === 1);
  expect(document.querySelector('[data-testid=question-docked]')).toBeNull();

  // Folded, its toggle opens it again.
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => query('[data-testid=activity-question-toggle]').getAttribute('aria-expanded') === 'false');
  query<HTMLButtonElement>('[data-testid=activity-question-toggle]').click();
  await waitFor(() => query('[data-testid=activity-question-toggle]').getAttribute('aria-expanded') === 'true');

  // Passing the remaining question removes the decision card without sending another prompt.
  await waitFor(() => store.openThread?.status === 'idle');
  const beforeSkip = await store.client!.call('threads.get', { threadId: store.openThread!.id });
  query<HTMLButtonElement>('[data-testid=question-skip]').click();
  await waitFor(() => document.querySelectorAll('[data-testid=activity-question]').length === 0);
  expect(document.querySelector('[data-testid=question-docked]')).toBeNull();
  const afterSkip = await store.client!.call('threads.get', { threadId: beforeSkip.id });
  expect(afterSkip.turns).toEqual(beforeSkip.turns);
  expect(afterSkip.messages.filter(message => message.role === 'user')).toEqual(beforeSkip.messages.filter(message => message.role === 'user'));
});

test('a tool card stays folded while its input arrives and reveals parsed details on demand', async ({ app: _app }) => {

  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'call [tool-stream] please';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();

  await waitFor(() => document.querySelector('[data-testid=tool-card][data-streaming=true]') !== null);
  let card = query('[data-testid=tool-card][data-streaming=true]');
  let samples = 0;
  while (card.isConnected && card.dataset.streaming === 'true') {
    expect(card.querySelector('[data-testid=tool-toggle]')?.getAttribute('aria-expanded')).toBe('false');
    expect(card.querySelector('[data-testid=tool-input]')).toBeNull();
    expect(card.querySelector('.line')?.textContent).toBe('Running a command');
    samples++;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  expect(samples).toBeGreaterThan(1);

  await openSteps();
  await waitFor(() => document.querySelector('[data-testid=tool-card][data-streaming=false]') !== null);
  card = query('[data-testid=tool-card]');
  expect(card.querySelector('[data-testid=tool-toggle]')?.getAttribute('aria-expanded')).toBe('false');
  expect(card.querySelector('.disclosure-fold')?.classList.contains('open')).toBe(false);
  expect(card.querySelector('.line')?.textContent).toBe('Ran 1 command');

  card.querySelector<HTMLButtonElement>('[data-testid=tool-toggle]')?.click();
  await waitFor(() => card.querySelector('[data-testid=tool-input]') !== null);
  const shown = card.querySelector('[data-testid=tool-input]')?.textContent ?? '';
  expect(shown).toContain('"command": "echo streamed"');
  expect(shown).not.toBe(STREAMED_TOOL_INPUT);
});

test('a finished answer lists the files it changed, and a row opens one in the panel', async ({ app: _app }) => {

  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'fix it [diff]';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();

  await waitFor(() => document.querySelector('[data-testid=turn-files]') !== null);
  // Folded: the one count of changes, files then lines added and removed, the list on a click.
  const toggle = query<HTMLButtonElement>('[data-testid=turn-files-toggle]');
  expect(toggle.getAttribute('aria-expanded')).toBe('false');
  expect(toggle.querySelector('[data-testid=turn-lines]')?.textContent).toBe('1 file, +2 −1');
  expect(document.querySelector('[data-testid=turn-file-folder]')).toBeNull();
  toggle.click();
  await waitFor(() => document.querySelector('[data-testid=turn-file-folder]') !== null);
  const folder = query<HTMLButtonElement>('[data-testid=turn-file-folder]');
  expect(folder.textContent).toContain('src');
  expect(folder.getAttribute('aria-expanded')).toBe('false');
  expect(document.querySelector('[data-testid=turn-file]')).toBeNull();
  folder.click();
  await waitFor(() => document.querySelector('[data-testid=turn-file]') !== null);
  expect(folder.getAttribute('aria-expanded')).toBe('true');
  query<HTMLButtonElement>('[data-testid=turn-files-expand]').click();
  await waitFor(() => query('[data-testid=turn-files-expand]').getAttribute('aria-label') === 'Collapse all folders');
  query<HTMLButtonElement>('[data-testid=turn-files-expand]').click();
  await waitFor(() => document.querySelector('[data-testid=turn-file]') === null);
  folder.click();
  await waitFor(() => document.querySelector('[data-testid=turn-file]') !== null);
  const row = query('[data-testid=turn-files] li[data-change]');
  expect(row.querySelector('.name')?.textContent).toBe('app.ts');
  expect(row.querySelector('[data-testid=turn-file-change]')?.textContent?.trim()).toBe('Changed');
  // A browser has no file manager to hand the path to.
  expect(row.querySelector('[data-testid=turn-file-reveal]')).toBeNull();

  row.querySelector<HTMLButtonElement>('[data-testid=turn-file]')?.click();
  await waitFor(() => document.querySelector('[data-testid=file-text]') !== null);
  expect(query('[data-testid=file-path]').textContent).toContain('src/app.ts');

  // A text file downloads as what the editor shows.
  const created: Blob[] = [];
  const createObjectURL = URL.createObjectURL;
  const revokeObjectURL = URL.revokeObjectURL;
  URL.createObjectURL = (blob: Blob) => { created.push(blob); return 'blob:turn-file'; };
  URL.revokeObjectURL = () => {};
  const click = HTMLAnchorElement.prototype.click;
  let downloaded = '';
  HTMLAnchorElement.prototype.click = function (this: HTMLAnchorElement) { downloaded = this.download; };
  try {
    query<HTMLButtonElement>('[data-testid=file-download-text]').click();
  } finally {
    URL.createObjectURL = createObjectURL;
    URL.revokeObjectURL = revokeObjectURL;
    HTMLAnchorElement.prototype.click = click;
  }
  expect(downloaded).toBe('app.ts');
  expect(await created[0]?.text()).toBe(query<HTMLTextAreaElement>('[data-testid=file-text]').value);
  store.panel.closeAll();
});

test('a tool card shows the diff, the markdown and the image it produced', async ({ app: _app }) => {

  const input = query<HTMLTextAreaElement>('[data-testid=composer-input]');
  input.value = 'show me [diff] [doc] [image]';
  input.dispatchEvent(new Event('input', { bubbles: true }));
  await waitFor(() => !query<HTMLButtonElement>('[data-testid=composer-send]').disabled);
  query<HTMLButtonElement>('[data-testid=composer-send]').click();

  // The screenshot a tool made stays with the answer: it is the point. The rest waits behind the time the turn worked.
  await waitFor(() => document.querySelector('[data-testid=tool-card] [data-testid=tool-document-chip]') !== null);
  await openSteps();
  // The edit and the read fold into one run; the screenshot stands alone.
  await waitFor(() => document.querySelector('[data-testid=tool-group]')?.getAttribute('data-count') === '2' && !!document.querySelector('[data-testid=tool-document-chip]'));
  expect(document.querySelectorAll('[data-testid=tool-document-chip]')).toHaveLength(1);
  query<HTMLButtonElement>('[data-testid=tool-group-toggle]').click();
  flushSync();
  // Changes and documents keep their previews behind a disclosure.
  await waitFor(() => document.querySelectorAll('[data-testid=tool-document-chip]').length === 2);
  expect(
    Array.from(document.querySelectorAll('[data-testid=tool-document-chip]')).map((el) => el.textContent)
  ).toEqual(['1 doc', '1 doc']);
  // A real minus sign, as in every change count (`lib/change-count.ts`).
  expect(query('[data-testid=tool-diff-counts]').textContent?.replace(/\s+/g, ' ').trim()).toBe('+2 −1');
  expect(query('[data-testid=tool-card][data-family=edit] [data-testid=tool-toggle]').getAttribute('aria-expanded')).toBe('false');
  query<HTMLButtonElement>('[data-testid=tool-card][data-family=edit] [data-testid=tool-toggle]').click();
  flushSync();
  // A diff says it all: no raw input under it.
  expect(document.querySelector('[data-testid=tool-card][data-family=edit] [data-testid=tool-input]')).toBeNull();

  // Open every card that carries documents.
  for (const chip of Array.from(document.querySelectorAll('[data-testid=tool-document-chip]'))) {
    chip.closest('[data-testid=tool-card]')?.querySelector<HTMLButtonElement>('[data-testid=tool-toggle]')?.click();
  }
  await waitFor(() => document.querySelectorAll('[data-testid=tool-document]').length === 3);
  expect(
    Array.from(document.querySelectorAll('[data-testid=tool-document]')).map((el) => el.getAttribute('data-kind'))
  ).toEqual(['diff', 'markdown', 'image']);

  // The diff: one removed line and one added line, each on its own gutter.
  const diff = query('[data-testid=tool-document][data-kind=diff]');
  const gutters = Array.from(diff.querySelectorAll('[data-testid=diff-row]')).map(
    (row) => row.querySelector('.gutter')?.textContent ?? ''
  );
  expect(gutters).toContain('-');
  expect(gutters).toContain('+');
  expect(query('[data-testid=diff-row][data-kind=remove] .text').textContent).toContain('return start();');
  expect(query('[data-testid=diff-row][data-kind=add] .text').textContent).toContain('warm: true');

  // The markdown: its title above, its heading and its list rendered.
  const markdown = query('[data-testid=tool-document][data-kind=markdown]');
  expect(markdown.querySelector('.section-label')?.textContent).toBe('README.md');
  expect(markdown.querySelector('h3')?.textContent).toBe('README');
  expect(markdown.querySelector('li')?.textContent).toBe('the first item');

  // The image: a data url built from the base64, and the alt the core sent.
  const image = query<HTMLImageElement>('[data-testid=tool-document][data-kind=image] img');
  expect(image.getAttribute('src')?.startsWith('data:image/png;base64,iVBORw0KGgo')).toBe(true);
  expect(image.alt).toBe('one pixel');
});

test('a finished thread ends on one footer under the last message: how long it worked, at rest', async ({ app: _app }) => {
  await waitFor(() => document.querySelector('[data-thread-id="t-trace"]') !== null);
  query<HTMLButtonElement>('[data-thread-id="t-trace"]').click();
  await waitFor(() => store.openThread?.id === 't-trace');
  await sendPrompt('one more look');
  await waitFor(() => store.openThread?.turns.at(-1)?.status === 'done');
  await waitFor(() => document.querySelector('[data-testid=turn-summary].resting') !== null);
  const footer = query('[data-testid=turn-summary].resting');
  expect(footer.querySelector('[data-testid=turn-elapsed]')?.textContent).toMatch(/^Worked for /);
  expect(document.querySelectorAll('[data-testid=turn-summary].resting')).toHaveLength(1);
  // It closes the last answer, inside the timeline, and nothing under it says the time again.
  const last = Array.from(document.querySelectorAll('[data-testid=timeline] article')).at(-1)!;
  expect(last.contains(footer)).toBe(true);
  expect(last.textContent!.match(/Worked for/g)).toHaveLength(1);
  expect(last.nextElementSibling?.textContent ?? '').not.toMatch(/Worked for/);
});

test('a question answered while the agent works leaves the composer and its receipt stays in the transcript, the field in place', async () => {
  await mountOnFake();
  const threadId = store.openThread!.id;
  const question = await store.client!.call('questions.ask', { threadId, text: 'Which checks?', options: ['Unit', 'Browser'] });
  await waitFor(() => document.querySelector('[data-testid=composer] [data-testid=question-option]') !== null);
  // The agent keeps working while the question waits (`boite ask`).
  store.openThread!.status = 'running';
  query<HTMLButtonElement>('[data-testid=question-option]').click();
  // While a question waits, the turn's Stop lives on the foot's line, never in the field; the composer's Answer sends.
  await waitFor(() => document.querySelector<HTMLButtonElement>('[data-testid=composer-send][data-answers]')?.disabled === false);
  expect(document.querySelector('[data-testid=question-submit]')).toBeNull();
  expect(document.querySelector('[data-testid=composer-stop]')).toBeNull();
  await waitFor(() => document.querySelector('[data-testid=agent-dock-stop]') !== null);
  const field = query('[data-testid=composer-input]');
  query<HTMLButtonElement>('[data-testid=composer-send]').click();
  await waitFor(() => !store.pendingQuestions.some((pending) => pending.id === question.questionId));
  // Gone from the composer at once, nothing left in its place.
  await waitFor(() => document.querySelector('[data-testid=thread-decision]') === null);
  await waitFor(() => document.querySelector('[data-testid=timeline] [data-testid=question-verdict]') !== null);
  expect(query('[data-testid=timeline] [data-testid=question-verdict]').textContent?.trim()).toBe('You answered: Unit');
  // The same field, never remounted by the card's change.
  expect(query('[data-testid=composer-input]')).toBe(field);
});

test('an approval that waited comes with its conversation, and one asked for on screen grows in', async ({ app: _app }) => {
  const grown: string[] = [];
  const box = HTMLElement.prototype.getBoundingClientRect;
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    return this.dataset['testid'] === 'permission-card' ? { ...box.call(this), height: 120 } : box.call(this);
  });
  const style = document.head.appendChild(document.createElement('style'));
  style.textContent = '[data-testid=permission-card] { --motion-duration: 200ms; }';
  Object.defineProperty(HTMLElement.prototype, 'animate', { configurable: true, value(this: HTMLElement) {
    if (this.dataset['testid'] === 'permission-card') grown.push(store.openThread!.id);
    return { finished: Promise.resolve(), cancel() {}, addEventListener() {} };
  } });
  try {
    await waitFor(() => store.pendingPermissions.some((p) => p.threadId === 't-bench'));
    for (const id of ['t-bench', 't-trace', 't-bench'] as const) {
      await waitFor(() => document.querySelector(`[data-thread-id="${id}"]`) !== null);
      query<HTMLButtonElement>(`[data-thread-id="${id}"]`).click();
      await waitFor(() => store.openThread?.id === id && !!document.querySelector('[data-testid=timeline] [data-testid=permission-card]') === (id === 't-bench'));
    }
    expect(grown).toEqual([]);
    query<HTMLButtonElement>('[data-thread-id="t-trace"]').click();
    await waitFor(() => store.openThread?.id === 't-trace');
    await sendPrompt('[permission] run the bench');
    await waitFor(() => document.querySelector('[data-testid=timeline] [data-testid=permission-card]') !== null);
    expect(grown).toEqual(['t-trace']);
  } finally {
    style.remove();
    Reflect.deleteProperty(HTMLElement.prototype, 'animate');
    vi.restoreAllMocks();
  }
});

test('a permission left pending is read back on connect and answered from its card', async ({ app: _app }) => {
  // Nothing streamed here: the request comes from permissions.list, not the event.
  await waitFor(() => store.pendingPermissions.some((p) => p.threadId === 't-bench'));
  await waitFor(() => document.querySelector('[data-thread-id="t-bench"]') !== null);

  query<HTMLButtonElement>('[data-thread-id="t-bench"]').click();
  await waitFor(() => store.openThread?.id === 't-bench');
  // It is a card at the end of the timeline, the only card that decides it.
  await waitFor(() => document.querySelector('[data-testid=timeline] [data-testid=permission-card]') !== null);
  expect(query('[data-testid=permission-card]').getAttribute('data-decision')).toBe('pending');
  expect(document.querySelectorAll('[data-testid=permission-card]')).toHaveLength(1);
  // The technical details sit behind the "i".
  query<HTMLButtonElement>('[data-testid=permission-input]').click();
  await waitFor(() => document.querySelector('[data-testid=permission-input-text]') !== null);
  expect(query('[data-testid=permission-input-text]').textContent).toContain('run.ts');

  query<HTMLButtonElement>('[data-testid=permission-allow]').click();
  // Decided, it is a step like the call it was for: the turn ends and keeps it with them.
  await openSteps();
  await waitFor(() => document.querySelector('[data-testid=permission-card][data-decision=allow]') !== null);
  expect(store.pendingPermissions.some((p) => p.threadId === 't-bench')).toBe(false);
  // The receipt: the verdict, then what was allowed, on one line.
  expect(query('[data-testid=permission-verdict]').textContent?.trim()).toBe('Allowed:');
  expect(query('[data-testid=permission-sentence]').textContent).toMatch(/^Allowed: \S/);
});
