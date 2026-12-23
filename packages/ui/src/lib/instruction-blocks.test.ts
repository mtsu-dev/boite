import { expect, test } from 'bun:test';
import { BOITE_INSTRUCTION_BLOCKS } from '@boite/contracts';

test('Settings shows the words that the core gives to an agent', async () => {
  const told = await Bun.file(new URL('../../../../crates/core/src/guide/blocks.txt', import.meta.url)).text();
  expect(told).toBe(BOITE_INSTRUCTION_BLOCKS.filter(block => block.editable).map(block => `[${block.id}]\n${block.text}\n`).join(''));
});
