import { expect, test, vi } from 'vitest';
import type { Message } from '@boite/contracts';
import { findExcerpts, findHits, findRanges, type FindHit } from './find';
import { renderBlock } from './markdown';
import { paragraphBlocks } from './message-display';
import { strings } from './strings';
import { draw, drawNativeBlock } from './rich-markdown-draw';
import { TABLE_ROWS, textCuts, textSlices } from './timeline-rows';

const findExcerpt = (message: Message, hit: FindHit, query: string) => findExcerpts(message, query)(hit);

const message = (id: string, role: Message['role'], parts: Message['parts']) =>
  ({ id, threadId: 't-1', turnId: 'u-1', role, parts, createdAt: 0 }) as Message;

test('every occurrence counts, without case, oldest message first, and tool cards are not searched', () => {
  const messages = [
    message('m-1', 'user', [{ type: 'text', text: 'Fix the Parser' }]),
    message('m-2', 'assistant', [
      { type: 'text', text: 'The parser now reads parser files.' },
      { type: 'tool', toolId: 'k-1', name: 'Read', input: { path: 'parser.ts' }, status: 'done' } as never
    ])
  ];
  expect(findHits(messages, 'parser')).toEqual([
    { messageId: 'm-1', nth: 0, part: 0, at: 8 },
    { messageId: 'm-2', nth: 0, part: 0, at: 4 },
    { messageId: 'm-2', nth: 1, part: 0, at: 21 }
  ]);
  expect(findHits(messages, '  ')).toEqual([]);
  expect(findHits(messages, 'lexer')).toEqual([]);
});

test('excerpts and highlights use original offsets even when lowercasing expands a character', () => {
  const text = 'İstanbul a+b A+B';
  const entry = message('m-1', 'user', [{ type: 'text', text }]);
  const hits = findHits([entry], 'a+b');
  expect.soft(hits.map(hit => findExcerpt(entry, hit, 'a+b').match)).toEqual(['a+b', 'A+B']);
  const root = document.createElement('p');
  root.textContent = text;
  expect(findRanges(root, 'a+b').map(range => range.toString())).toEqual(['a+b', 'A+B']);
});

test('a plan card is searched, since the page draws it whole', () => {
  const messages = [
    message('m-1', 'assistant', [
      { type: 'text', text: 'A parser plan:' },
      { type: 'tool', toolId: 'k-1', name: 'ExitPlanMode', input: { plan: '# Parser\n1. Split the parser' }, status: 'done' } as never
    ])
  ];
  expect(findHits(messages, 'parser').map((hit) => hit.nth)).toEqual([0, 1, 2]);
  // Each hit names the part that holds it: what opens the right row of a message cut in several.
  expect(findHits(messages, 'parser').map((hit) => hit.part)).toEqual([0, 1, 1]);
});

test('a hidden goal marker is not a match', () => {
  const messages = [message('m-1', 'assistant', [{ type: 'text', text: 'Done.\n[BOITE_GOAL_COMPLETE]\n' }])];
  expect(findHits(messages, 'goal')).toEqual([]);
});

test('a folded command does not add an invisible hit before its result', () => {
  const messages = [message('proof', 'assistant', [{ type: 'text', proof: true, text: '```\necho ok\nok\n```\n\nWindows pending.' }])];
  expect(findHits(messages, 'ok')).toEqual([{ messageId: 'proof', nth: 0, part: 0, at: 0 }]);
  expect(findHits(messages, 'Windows')).toHaveLength(1);
});

test('the drawn ranges follow reading order across elements, one per occurrence', () => {
  const root = document.createElement('div');
  root.innerHTML = '<p>aa <b>AA</b></p><p>xaax</p>';
  const ranges = findRanges(root, 'aa');
  expect(ranges.map((range) => range.toString())).toEqual(['aa', 'AA', 'aa']);
  expect(ranges[1]!.startContainer.parentElement?.tagName).toBe('B');
  expect(findRanges(root, '')).toEqual([]);
});

test('a council card is searched by its title, as the page draws it', () => {
  const messages = [message('m-1', 'assistant', [{ type: 'text', text: 'Asked.' }, { type: 'council', councilId: 'cnl_1', topic: 'Review the idempotency plan' }])];
  expect(findHits(messages, 'idempotency')).toEqual([{ messageId: 'm-1', nth: 0, part: 1, at: 'Council · Review the '.length }]);
});

test('a settled answer is searched as drawn: its choices fence leaves the text and its note reads after it', () => {
  const text = '```decisions\nKept the CSV export | Drop CSV\n```\n\nExport streams rows.';
  const answer = message('m-1', 'assistant', [{ type: 'text', text }]);
  const hits = (query: string) => findHits([answer], query);
  expect(hits('streams')).toEqual([{ messageId: 'm-1', nth: 0, part: 0, at: 'Export '.length }]);
  // The fence's own syntax is nowhere on the page, and the note's words are, after the answer.
  expect(hits('```')).toEqual([]);
  expect(hits('drop csv').map(hit => [hit.part, hit.at])).toEqual([[1, "1 choice you didn't ask for\nKept the CSV export\n".length]]);
  // Its excerpt is its own, even when the message ends on a command's proof.
  const proved = message('m-2', 'assistant', [{ type: 'text', text }, { type: 'text', proof: true, text: '```\nbun test\n3 passed\n```' }]);
  const [hit] = findHits([proved], 'drop csv');
  expect(findExcerpt(proved, hit!, 'drop csv').match).toBe('Drop CSV');
});

test('the header a cut table draws again is not a match of its own', () => {
  const root = document.createElement('div');
  root.innerHTML = '<div class="headed"><div class="paragraph"><table><thead><tr><th>total</th></tr></thead><tbody><tr><td>total 1</td></tr></tbody></table></div><div class="paragraph"><table><thead><tr><th>total</th></tr></thead></table></div></div>';
  expect(findRanges(root, 'total').map(range => range.startContainer.parentElement!.tagName)).toEqual(['TD', 'TH']);
});

test('accents, joined letters and no-break spaces hide no word, and its range covers it as written', () => {
  const text = 'Le CAFE\u0301 de l\u2019\u00e9t\u00e9 : gar\u00e7on na\u00efve, \u0152UVRE d\u00e9j\u00e0 z\u00e9bulon, vingt\u00a0francs, \u039f\u03b4\u03cc\u03c2';
  const entry = message('m-1', 'user', [{ type: 'text', text }]);
  const root = document.createElement('p');
  root.textContent = text;
  const written = (query: string) => {
    const hits = findHits([entry], query);
    expect.soft(findRanges(root, query).map(range => range.toString()), query).toEqual(hits.map(hit => findExcerpt(entry, hit, query).match));
    return hits.map(hit => text.slice(hit.at).split(/[ ,]/)[0] + '|' + findExcerpt(entry, hit, query).match);
  };
  expect.soft(written('cafe')).toEqual(['CAFE\u0301|CAFE\u0301']);
  expect.soft(written('CAF\u00c9')).toEqual(['CAFE\u0301|CAFE\u0301']);
  expect.soft(written('garcon')).toEqual(['gar\u00e7on|gar\u00e7on']);
  expect.soft(written('gar\u00e7on')).toEqual(['gar\u00e7on|gar\u00e7on']);
  expect.soft(written('naive')).toEqual(['na\u00efve|na\u00efve']);
  expect.soft(written('oeuvre')).toEqual(['\u0152UVRE|\u0152UVRE']);
  expect.soft(written('\u0153uvre')).toEqual(['\u0152UVRE|\u0152UVRE']);
  expect.soft(written('deja zebulon')).toEqual(['d\u00e9j\u00e0|d\u00e9j\u00e0 z\u00e9bulon']);
  expect.soft(written('\u039f\u0394\u039f\u03a3')).toEqual(['\u039f\u03b4\u03cc\u03c2|\u039f\u03b4\u03cc\u03c2']);
  expect.soft(written('vingt francs')).toEqual(['vingt\u00a0francs|vingt\u00a0francs']);
  // One letter of a joined pair is the whole sign: half of it cannot be painted.
  expect.soft(written('vre')).toEqual(['VRE|VRE']);
  expect.soft(findHits([entry], 'o').map(hit => findExcerpt(entry, hit, 'o').match)).toEqual(['o', '\u0152', 'o']);
});

/** What an answer's text draws on the page, block by block. */
function drawn(text: string): HTMLElement {
  const root = document.createElement('div');
  root.innerHTML = paragraphBlocks(text, false).map(block => `<div class="paragraph">${renderBlock(block, true, strings.common.copy)}</div>`).join('');
  return root;
}

test('an answer is searched as the page draws it: across bold and links, without the address of a link', () => {
  const text = 'alpha **fort** beta\n\nsee [my site](https://example.test/page) for\ndetails\n\n- one `code` item\n- two\n\n```ts\nconst copy = 1;\n```\n\n| a | b |\n|---|---|\n| left | right |';
  const answer = message('m-1', 'assistant', [{ type: 'text', text }]);
  const both = (query: string) => {
    const words = findHits([answer], query).map(hit => findExcerpt(answer, hit, query).match);
    expect.soft(findRanges(drawn(text), query).map(range => range.toString()), query).toEqual(words);
    return words;
  };
  expect.soft(both('alpha fort beta')).toEqual(['alpha fort beta']);
  expect.soft(both('my site for details')).toEqual(['my site for\ndetails']);
  expect.soft(both('one code item')).toEqual(['one code item']);
  expect.soft(both('example')).toEqual([]);
  expect.soft(both('**')).toEqual([]);
  // Two blocks, two cells: no phrase runs from one to the next.
  expect.soft(both('beta see')).toEqual([]);
  expect.soft(both('leftright')).toEqual([]);
  // The button that copies a block is no word of the answer.
  expect.soft(both('copy')).toEqual(['copy']);
  // What the sender typed is drawn as typed.
  const prompt = message('m-2', 'user', [{ type: 'text', text: 'alpha **fort** beta' }]);
  expect.soft(findHits([prompt], '**')).toHaveLength(2);
  expect.soft(findHits([prompt], 'alpha fort')).toEqual([]);
});

test('a block drawn from its lines is read once, as its drawing or as its source, and a diagram never', () => {
  const text = 'word before\n\n```steps\nword one\nword two\n```\n\n```mermaid\ngraph TD; word --> other\n```\n\nword after';
  const root = drawn(text), steps = root.querySelector<HTMLElement>('.md-native')!;
  drawNativeBlock(steps);
  const counted = findHits([message('m-1', 'assistant', [{ type: 'text', text }])], 'word').length;
  const painted = () => findRanges(root, 'word').map(range => range.startContainer.parentElement!.closest('pre, .md-native-figure, p')!.className || range.startContainer.parentElement!.localName);
  expect(counted).toBe(4);
  expect(painted()).toEqual(['p', 'md-native-figure', 'md-native-figure', 'p']);
  steps.querySelector<HTMLElement>('[data-testid=diagram-toggle]')!.click();
  expect(painted()).toEqual(['p', 'code', 'code', 'p']);
});

test('a formula is drawn, not read: its source is no match, and moves no other', async () => {
  const text = 'left \\(\\frac{left}{b}\\) then left';
  const root = drawn(text), formula = root.querySelector<HTMLElement>('.md-math')!;
  const counted = findHits([message('m-1', 'assistant', [{ type: 'text', text }])], 'left').length;
  expect(counted).toBe(2);
  expect(findRanges(root, 'left')).toHaveLength(counted);
  draw(formula, () => ({}) as never);
  await vi.waitFor(() => expect(formula.classList.contains('md-drawn')).toBe(true), { timeout: 5_000 });
  expect(findRanges(root, 'left')).toHaveLength(counted);
});

test('a match of a long answer opens the slice that draws it, links above it or not', () => {
  const block = (index: number) => `Paragraph ${index} [link](https://example.test/${'x'.repeat(200)}) ${'words '.repeat(60)}`;
  const text = [...Array.from({ length: 30 }, (_, index) => block(index)), 'the **last** word'].join('\n\n');
  const answer = message('m-1', 'assistant', [{ type: 'text', text }]);
  const cuts = textCuts(text);
  expect(cuts.length).toBeGreaterThan(1);
  const [hit, ...rest] = findHits([answer], 'the last word');
  expect(rest).toEqual([]);
  expect(hit!.at).toBeGreaterThanOrEqual(cuts.at(-1)!);
  expect(findExcerpt(answer, hit!, 'the last word').match).toBe('the last word');
});

test('a cut table is searched as it is drawn: every row once, its header once, each match in its own slice', () => {
  const rows = Array.from({ length: 2 * TABLE_ROWS + 5 }, (_, index) => `| name ${index} ${'x'.repeat(40)} | **total** ${index} |`);
  const text = `| name | total |\n|---|---|\n${rows.join('\n')}`;
  const answer = message('m-1', 'assistant', [{ type: 'text', text }]);
  const slices = textSlices(text);
  expect(slices.map(slice => !!slice.head)).toEqual([false, true, true]);
  expect(findHits([answer], 'total')).toHaveLength(rows.length + 1);
  expect(findHits([answer], '|')).toEqual([]);
  const [hit, ...rest] = findHits([answer], `total ${TABLE_ROWS}`);
  expect(rest).toEqual([]);
  expect(hit!.at).toBeGreaterThanOrEqual(slices[1]!.start);
  expect(hit!.at).toBeLessThan(slices[1]!.end!);
  expect(findExcerpt(answer, hit!, `total ${TABLE_ROWS}`).match).toBe(`total ${TABLE_ROWS}`);
});
