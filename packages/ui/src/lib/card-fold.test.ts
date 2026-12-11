import { expect, test } from 'vitest';
import { foldQuiet } from './card-fold';

const live = (row: string) => row.startsWith('!');

test('a big card shows its rows down to the last one with something to say, at least three, and folds the quiet rest', () => {
  expect(foldQuiet(['a', 'b', 'c', 'd', 'e', 'f'], live)).toEqual({ shown: ['a', 'b', 'c'], folded: ['d', 'e', 'f'] });
  // Needs-you rows are never folded, however many.
  expect(foldQuiet(['!a', '!b', '!c', '!d', 'e', 'f'], live)).toEqual({ shown: ['!a', '!b', '!c', '!d'], folded: ['e', 'f'] });
});

test('a card folds only below its last shown row, so no quiet row hides between two shown ones', () => {
  // Read rows between Done ones used to fold, leaving 15, 14, 12, 10 with 13 and 11 missing.
  expect(foldQuiet(['!15', '!14', '13', '!12', '11', '!10', '9', '8', '7'], live))
    .toEqual({ shown: ['!15', '!14', '13', '!12', '11', '!10'], folded: ['9', '8', '7'] });
  expect(foldQuiet(['a', '!b', 'c', 'd', '!e', 'f', 'g'], live)).toEqual({ shown: ['a', '!b', 'c', 'd', '!e'], folded: ['f', 'g'] });
});

test('a small card folds nothing, and one quiet row is never folded alone', () => {
  expect(foldQuiet(['a', 'b', 'c'], live).folded).toEqual([]);
  expect(foldQuiet(['a', 'b', 'c', 'd'], live)).toEqual({ shown: ['a', 'b', 'c', 'd'], folded: [] });
});
