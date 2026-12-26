import { expect, test } from 'vitest';
import { answerBegun, DotsRoom } from './prompt-room';

/** A row that begins at 100, its children as tall as told. */
function row(...parts: [testid: string, height: number][]): HTMLElement {
  const article = document.createElement('article');
  let top = 100;
  for (const [testid, height] of parts) {
    const part = article.appendChild(document.createElement('div')), rect = new DOMRect(0, top, 100, height);
    part.dataset.testid = testid;
    part.getBoundingClientRect = () => rect;
    top += height;
  }
  const whole = new DOMRect(0, 100, 100, top - 100);
  article.getBoundingClientRect = () => whole;
  return article;
}

test('an answer begins as far down whether the line of its turn still stands under the prompt or not', () => {
  const alone = answerBegun(row(['bubble', 80], ['message-receipts', 20]));
  expect(alone).toBeGreaterThan(100);
  expect(answerBegun(row(['bubble', 80], ['message-receipts', 20], ['turn-summary', 36]))).toBe(alone);
});

test('the dots of an answer that ends leave their room, which what comes next takes', () => {
  const room = new DotsRoom(), column = document.createElement('div');
  let tall = 500;
  Object.defineProperty(column, 'offsetHeight', { get: () => tall });
  const kept = (next: number, left = false) => { tall = next; room.keep(column, left); return column.style.marginBottom; };
  const dots = column.appendChild(document.createElement('span'));
  dots.dataset.testid = 'typing-indicator';
  expect(kept(500)).toBe('');
  expect(kept(526)).toBe('');
  dots.remove();
  expect(kept(498)).toBe('28px');
  // A tool's line under the last words, then more: the end goes up from where it was, never down first.
  expect(kept(520)).toBe('6px');
  expect(kept(560)).toBe('');
  // Folded by hand, the list comes down as it always did.
  expect(kept(400)).toBe('');
  column.append(dots);
  expect(kept(430)).toBe('');
  dots.remove();
  // Steps that fold as the turn ends leave the room of the dots, not theirs.
  expect(kept(300)).toBe('28px');
  // The next prompt has its own room, and this one is given back.
  expect(kept(420, true)).toBe('');
});
