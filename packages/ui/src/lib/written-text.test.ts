import { expect, test } from 'vitest';
import { DraftParts } from './draft-parts';
import { renderMarkdown } from './markdown';
import { writtenText } from './written-text';

const TEXT = 'The **first** of `three`, *not* the ***last***: **`lib/a.ts`:** says *so*.';

test('a line written a letter at a time ends as its finished block draws it, and what it closed keeps its nodes', () => {
  const line = document.createElement('span');
  const parts = new DraftParts();
  const written = writtenText(line, []);
  let first: Element | null = null;
  for (let end = 1; end <= TEXT.length; end += 1) {
    written.update(parts.read(TEXT.slice(0, end))[0]!.runs[0]!);
    first ??= line.querySelector('strong');
    if (first) expect(line.querySelector('strong')).toBe(first);
  }
  expect(`<p>${line.innerHTML}</p>`).toBe(renderMarkdown(TEXT).trim());
});
