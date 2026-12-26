import { expect, test } from 'vitest';
import { DraftParts } from './draft-parts';

/** What a reader sees: each part's code or text, its runs joined. */
const drawn = (parts: ReturnType<DraftParts['read']>) => parts.map(part => [part.fence, part.runs.flat().join('')]);

test('a block written a letter at a time reads as one read at once, whatever opens and closes in it', () => {
  for (const [text, expected] of [
    ['Look at `a.ts`:\n```ts\nconst a = 1;\n\nconst b = `x`;\n```\nThen this.', [[null, 'Look at `a.ts`:'], ['ts', 'const a = 1;\n\nconst b = `x`;'], [null, 'Then this.']]],
    ['  ~~~md title\r\n  ```\r\n    in\r\n  ~~~\r\nend', [['md', '```\n  in'], [null, 'end']]],
    ['- Run:\n  ```sh\n  echo A\n  ```\nplain', [[null, '- Run:\n  ```sh\n  echo A\n  ```\nplain']]],
    ['> ```ts\n> quoted', [[null, '> ```ts\n> quoted']]],
    ['````md\n```\nin\n```\n````', [['md', '```\nin\n```']]],
    ['```\n', [['', '']]],
  ] as const) {
    const grown = new DraftParts();
    let last: ReturnType<DraftParts['read']> = [];
    for (let end = 1; end <= text.length; end += 1) last = grown.read(text.slice(0, end));
    expect(drawn(last)).toEqual(expected);
    expect(drawn(new DraftParts().read(text))).toEqual(expected);
  }
});

test('a line that may open or close a fence is not drawn until it says', () => {
  const parts = new DraftParts();
  expect(parts.read('```t')).toEqual([]);
  expect(drawn(parts.read('```ts\ncode'))).toEqual([['ts', 'code']]);
  expect(drawn(parts.read('```ts\ncode\n``'))).toEqual([['ts', 'code']]);
  expect(drawn(parts.read('```ts\ncode\n``` not yet'))).toEqual([['ts', 'code\n``` not yet']]);
});

test('complete lines are settled in short runs that stay the same objects', () => {
  const parts = new DraftParts();
  const text = Array.from({ length: 100 }, (_, at) => `line ${at}\n`).join('');
  const before = parts.read(text)[0]!;
  const after = parts.read(text + 'and more')[0]!;
  expect(before.runs).toHaveLength(7);
  expect(before.runs.flat().join('') + '\n').toBe(text);
  before.runs.slice(0, 6).forEach((run, at) => expect(after.runs[at]).toBe(run));
  expect(after.runs[6]).toEqual([before.runs[6]!.join('') + '\nand more']);
});

test('a closed code span, and closed marks of bold and italics, are cut out of their line; anything the block may still read otherwise stays', () => {
  const cut = (text: string) => new DraftParts().read(text)[0]!.runs[0]!.filter((_, at) => at % 2);
  expect(cut('The **first** of `three` is *not* what ***it*** seems.')).toEqual(['**first**', '`three`', '*not*', '***it***']);
  expect(cut('- **`lib/a.ts`:** the *file*')).toEqual(['**`lib/a.ts`:**', '*file*']);
  expect(cut('* one *two* and `a*b*c` or `**d**`')).toEqual(['*two*', '`a*b*c`', '`**d**`']);
  for (const open of ['a **bold', 'a **bold*', '2 * 3 * 4', 'a ** b ** c', 'file*name*s', '**a**b', String.raw`\*a* and \**b**`, '**one\ntwo**']) expect(cut(open)).toEqual([]);
});
