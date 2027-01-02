import { expect, test } from 'vitest';
import { renderMarkdown } from './markdown';
import { ParagraphScan, paragraphBlocks, pendingDrawing, visibleAnswer } from './message-display';

const PIECES = ['word ', 'two words ', '\n', '\n\n', '\r\n', '\r\n\r\n', '```', '```ts\n', '~~~', '````\n', '  ', '\t', '[BOITE_GOAL_COMPLETE]', '[BOITE_GOAL_', 'x'];

function randomText(seed: number, length: number): string {
  let state = seed;
  const next = (limit: number) => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return state % limit;
  };
  let text = '';
  while (text.length < length) text += PIECES[next(PIECES.length)];
  return text;
}

test('a streamed text splits into the same blocks as a scan of the whole text', () => {
  for (let seed = 1; seed <= 200; seed += 1) {
    const text = randomText(seed, 400);
    const scan = new ParagraphScan();
    for (let end = 0; end <= text.length; end += 1 + (seed % 7)) {
      const shown = visibleAnswer(text.slice(0, end));
      expect(scan.blocks(shown, true)).toEqual(paragraphBlocks(shown, true));
    }
    const final = visibleAnswer(text);
    expect(scan.blocks(final, false)).toEqual(paragraphBlocks(final, false));
  }
});

test('an edited or shortened text starts the scan over', () => {
  const scan = new ParagraphScan();
  expect(scan.blocks('one\n\ntwo\n\nthree', true)).toEqual(['one', 'two']);
  expect(scan.blocks('uno\n\ntwo\n\n', true)).toEqual(['uno', 'two']);
  expect(scan.blocks('uno\n', true)).toEqual([]);
  expect(scan.blocks('```\na\n\nb', true)).toEqual([]);
  expect(scan.blocks('```\na\n\nb\n```\n\nc', false)).toEqual(['```\na\n\nb\n```', 'c']);
});

test('a delta inside a paragraph returns the same blocks, so nothing downstream re-renders', () => {
  const scan = new ParagraphScan();
  let text = 'First paragraph.\n\n';
  const first = scan.blocks(text, true);
  for (const word of 'the second one grows word by word'.split(' ')) {
    text += `${word} `;
    expect(scan.blocks(text, true)).toBe(first);
  }
  text += '\n\n';
  expect(scan.blocks(text, true)).toEqual(['First paragraph.', 'the second one grows word by word']);
});

test('a numbered list continues after an indented fence in an item', () => {
  const source = '4. Run:\n   ~~~sh\n   bun run check\n   ~~~\n\n1. Next\n\n';
  const expected = '<ol start="4"><li>Run:<pre data-language="sh"><code>bun run check</code></pre></li><li>Next</li></ol>';
  expect(renderMarkdown(source)).toBe(expected);
  for (const live of [true, false]) {
    expect(paragraphBlocks(source, live).map(block => renderMarkdown(block)).join('')).toBe(expected);
  }

  // A blank line in the fence can end the renderer's item text. Keeping the
  // source block whole must not let the closing marker swallow the next item.
  const withBlank = source.replace('   ~~~\n\n1.', '\n   echo ready\n   ~~~\n\n1.');
  expect(paragraphBlocks(withBlank, false).map(block => renderMarkdown(block)).join('')).toContain('<li>Next</li>');
});

test('two inline formulas in an item do not end its numbered list', () => {
  const source = '4. First\n   $$a$$ and $$b$$\n\n1. Next\n\n';
  const expected = renderMarkdown(source);
  expect(expected).toMatch(/^<ol start="4"><li>First .*<\/li><li>Next<\/li><\/ol>$/);
  for (const live of [true, false]) {
    expect(paragraphBlocks(source, live).map(block => renderMarkdown(block)).join('')).toBe(expected);
  }
});

test('a marker check looks at the last line only and keeps the fenced case', () => {
  const long = 'a'.repeat(10_000);
  expect(visibleAnswer(`${long}\n[BOITE_GOAL_COMPLETE]\n\t\r\n`)).toBe(`${long}\n`);
  expect(visibleAnswer(`\`\`\`\n${long}\n[BOITE_GOAL_COMPLETE]`)).toBe(`\`\`\`\n${long}\n[BOITE_GOAL_COMPLETE]`);
  expect(visibleAnswer(`${long}\n[BOITE_GOAL_COMPLETE] and more`)).toBe(`${long}\n[BOITE_GOAL_COMPLETE] and more`);
  expect(visibleAnswer(`${long}\n  [BOITE_GOAL_BLOCKED]\f`)).toBe(`${long}\n`);
});

test('a paragraph being written stops where a diagram, a formula or a view opens, outside another fence', () => {
  expect(pendingDrawing('Here it is:\n```view\n<svg viewBox="0 0 10')).toEqual({ text: 'Here it is:', drawing: true });
  expect(pendingDrawing('```mermaid\nflowchart LR\n  A --> B\n```')).toEqual({ text: '', drawing: true });
  expect(pendingDrawing('So\n$$\n\\int_0^1')).toEqual({ text: 'So', drawing: true });
  expect(pendingDrawing('So \\[x')).toEqual({ text: 'So \\[x', drawing: false });
  // A fence shown as code stays code until a matching closing line.
  expect(pendingDrawing('```html\n<p>Hi</p>')).toEqual({ text: '```html\n<p>Hi</p>', drawing: false });
  // A fence under a list item is code: what it holds never opens a drawing, and its end is seen.
  const sql = "- SQL\n  ```sql\n  DO $$\n  BEGIN\n  END\n  $$;\n  ```";
  expect(pendingDrawing(sql)).toEqual({ text: sql, drawing: false });
  expect(pendingDrawing('- Run:\n  ```sh\n  echo A\n\n  echo B\n  ```\n```mermaid\ngraph LR')).toEqual({ text: '- Run:\n  ```sh\n  echo A\n\n  echo B\n  ```', drawing: true });
  expect(pendingDrawing('```md\nquoted\n```view\n<p>')).toEqual({ text: '```md\nquoted\n```view\n<p>', drawing: false });
  expect(pendingDrawing('```md\nquoted\n```\n```view\n<p>')).toEqual({ text: '```md\nquoted\n```', drawing: true });
  // The shared fence grammar accepts up to three spaces, tilde fences and longer runs.
  expect(pendingDrawing('Steps:\n   ```view\n<p>')).toEqual({ text: 'Steps:', drawing: true });
  expect(renderMarkdown('   ```view\n<p>Hi</p>\n   ```')).toContain('md-view');
  for (const fence of ['~~~view', '````view', '```view title']) {
    expect(pendingDrawing(`Here:\n${fence}\n<p>`)).toEqual({ text: 'Here:', drawing: true });
  }
  const quotedCode = '````md\n```\n~~~view\n<p>';
  expect(pendingDrawing(quotedCode)).toEqual({ text: quotedCode, drawing: false });
  const indented = '    ```view\n<p>';
  const scan = new ParagraphScan();
  scan.blocks(indented, true);
  expect(pendingDrawing(scan.pending(indented))).toEqual({ text: indented, drawing: false });
  expect(pendingDrawing('```Mermaid\nflowchart LR')).toEqual({ text: '', drawing: true });
  expect(renderMarkdown('```Mermaid\nflowchart LR\n```')).toContain('md-mermaid');
  // Native blocks draw in rich rendering only; elsewhere (reasoning, plain prose) they stay code as they stream.
  for (const kind of ['steps', 'options', 'bars', 'stats']) {
    const draft = `Plan:\n\`\`\`${kind}\n* One | first`;
    expect(pendingDrawing(draft, true)).toEqual({ text: 'Plan:', drawing: true });
    expect(pendingDrawing(draft)).toEqual({ text: draft, drawing: false });
  }
  const native = 'Plan:\n```bars\nA | 2 s\n';
  const rich = new ParagraphScan();
  rich.blocks(native, true);
  expect(rich.drafting(native)).toEqual({ text: native.trimEnd(), drawing: false });
  // The completed lines are read again when the rendering turns rich, and back.
  expect(rich.drafting(native, true)).toEqual({ text: 'Plan:', drawing: true });
  expect(rich.drafting(native)).toEqual({ text: native.trimEnd(), drawing: false });
  // A quote is drawn as a document of its own, so a view opened in it is held back from its first line.
  expect(pendingDrawing('Look:\n> Here:\n> ```view\n> <svg')).toEqual({ text: 'Look:\n> Here:', drawing: true });
  expect(renderMarkdown('> ```view\n> <p>Hi</p>\n> ```')).toContain('md-view');
  // An indented fence under an open list item continues the item in `renderMarkdown`, so streaming holds nothing back.
  const underItem = '- item\n  ```bars\n  A | 1 s\n  ```';
  expect(pendingDrawing(underItem, true)).toEqual({ text: underItem, drawing: false });
  expect(renderMarkdown(underItem, true)).not.toContain('md-native');
  // ParagraphScan keeps fenced blocks whole across blank lines even under a list item, so a closing fence never orphans and swallows following paragraphs.
  const fencedUnderNumbered = '1. Run:\n   ```sh\n   a\n\n   b\n   ```\n\nAfter paragraph.\n\nSecond paragraph.';
  const numberedBlocks = new ParagraphScan().blocks(fencedUnderNumbered, false);
  expect(numberedBlocks).toEqual(['1. Run:\n   ```sh\n   a\n\n   b\n   ```', 'After paragraph.', 'Second paragraph.']);
  expect(renderMarkdown(numberedBlocks[1]!, false)).toBe('<p>After paragraph.</p>');
  expect(renderMarkdown(numberedBlocks[2]!, false)).toBe('<p>Second paragraph.</p>');
  // An indented quote or rule closes the list in both renderMarkdown and DrawingScan, while ParagraphScan keeps the following native block intact across blank lines.
  const quotedSteps = '- item\n  > quote\n  ```steps\n  1. One\n\n  2. Two\n  ```';
  const liveQuoted = new ParagraphScan();
  expect(liveQuoted.blocks(quotedSteps, true)).toEqual([]);
  expect(liveQuoted.drafting(quotedSteps, true)).toEqual({ text: '- item\n  > quote', drawing: true });
  const finalQuoted = liveQuoted.blocks(quotedSteps, false);
  expect(finalQuoted).toEqual([quotedSteps]);
  const quotedHtml = renderMarkdown(finalQuoted[0]!, true);
  expect(quotedHtml).toContain('md-native-steps');
  expect(quotedHtml).toContain('1. One\n\n2. Two');
  const ruledSteps = '- item\n  ---\n  ```steps\n  1. One\n  ```';
  expect(pendingDrawing(ruledSteps, true)).toEqual({ text: '- item\n  ---', drawing: true });
  expect(renderMarkdown(ruledSteps, true)).toContain('md-native-steps');
});

test('a draft whose line starts with thousands of quote marks is still read', () => {
  const quoted = `${'>'.repeat(20_000)} deep`;
  const scan = new ParagraphScan();
  scan.blocks(quoted, true);
  expect(scan.drafting(quoted, true)).toEqual({ text: quoted, drawing: false });
  // The deepest quote drawn takes the marks left, here as in the renderer.
  const drawn = `${'>'.repeat(20_000)} $$x$$\n`;
  const math = new ParagraphScan();
  math.blocks(drawn, true);
  expect(math.drafting(drawn, true).drawing).toBe(true);
});
