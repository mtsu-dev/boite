import { expect, test } from 'bun:test';
import { lineReader } from '../src/host/agents-socket.ts';

test('a character split across two chunks of the agents socket reads whole', () => {
  const lines: string[] = [];
  const read = lineReader(line => lines.push(line));
  const bytes = Buffer.from(`${JSON.stringify({ reason: 'disque plein à 97 %, café' })}\n`, 'utf8');
  const split = bytes.indexOf(Buffer.from('à', 'utf8')) + 1;
  expect(read(bytes.subarray(0, split))).toBe(true);
  expect(read(bytes.subarray(split))).toBe(true);
  expect(lines.map(line => JSON.parse(line).reason)).toEqual(['disque plein à 97 %, café']);
});
