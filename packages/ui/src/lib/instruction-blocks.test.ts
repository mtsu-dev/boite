import { readFileSync } from 'node:fs';
import { BOITE_INSTRUCTION_BLOCKS } from '@boite/contracts';
import { expect, test } from 'vitest';

test('Settings shows the words that the core gives to an agent', () => {
  const told = readFileSync(`${import.meta.dirname}/../../../../crates/core/src/guide/blocks.txt`, 'utf8');
  const shown = BOITE_INSTRUCTION_BLOCKS.filter(block => block.editable).map(block => `[${block.id}]\n${block.text}\n`).join('');
  expect(told, 'crates/core/src/guide/blocks.txt has other words than boite-instructions.ts: a change goes in both').toBe(shown);
});
