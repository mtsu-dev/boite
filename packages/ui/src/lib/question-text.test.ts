import { expect, test } from 'vitest';
import cases from './question-text.cases.json';
import { questionHead, questionText } from './question-text';

test.each(cases)('$what', ({ text, head, body }) => {
  expect(questionText(text)).toEqual({ head, body });
  expect(questionHead(text)).toBe(head);
});
