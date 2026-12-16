import { afterEach, beforeEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spliceTail, tailAfter } from '../src/drivers/claude/splice.ts';

let config: string;
const cwd = '/work/project';
const folder = (): string => join(config, 'projects', '-work-project');
const file = (id: string): string => join(folder(), `${id}.jsonl`);
const write = (id: string, entries: object[]): void => writeFileSync(file(id), entries.map(entry => JSON.stringify(entry)).join('\n') + '\n');
const read = (id: string): Record<string, unknown>[] => readFileSync(file(id), 'utf8').trim().split('\n').map(line => JSON.parse(line) as Record<string, unknown>);

const entry = (uuid: string, parentUuid: string | null, type: string, extra: object = {}): object => ({ type, uuid, parentUuid, sessionId: 'source', timestamp: '2026-12-14T21:00:00.000Z', ...extra });
const call = (uuid: string, parent: string, id: string): object => entry(uuid, parent, 'assistant', { message: { role: 'assistant', content: [{ type: 'tool_use', id, name: 'Bash', input: { command: 'echo' } }] } });
const result = (uuid: string, parent: string, id: string): object => entry(uuid, parent, 'user', { message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: id, content: 'out' }] } });

/** The source session as the CLI writes it: its metadata between the chain entries, the batch the copy forked at, the next batch, then the hook's stop note. */
const SOURCE = [
  { type: 'custom-title', customTitle: 'work', sessionId: 'source' },
  entry('u1', null, 'user', { message: { role: 'user', content: 'work' } }),
  call('a1', 'u1', 'toolu_1'),
  result('r1', 'a1', 'toolu_1'),
  { type: 'api-request', id: 'req', sessionId: 'source' },
  entry('h1', 'r1', 'attachment', { attachment: { type: 'hook_success' } }),
  call('a2', 'h1', 'toolu_2'),
  entry('s1', 'a2', 'assistant', { isSidechain: true, message: { role: 'assistant', content: 'side' } }),
  result('r2', 'a2', 'toolu_2'),
  entry('stop', 'r2', 'attachment', { attachment: { type: 'hook_stopped_continuation' } }),
];
/** The copy forked at `r1` and compacted: the boundary starts a new chain, its summary and the local command's lines follow. */
const COPY = [
  entry('c-u1', null, 'user', { sessionId: 'copy' }),
  entry('c-boundary', null, 'system', { subtype: 'compact_boundary', logicalParentUuid: 'c-u1', sessionId: 'copy' }),
  entry('c-summary', 'c-boundary', 'user', { isCompactSummary: true, sessionId: 'copy', message: { role: 'user', content: 'summary' } }),
  entry('c-stdout', 'c-summary', 'user', { sessionId: 'copy', message: { role: 'user', content: '<local-command-stdout>Compacted</local-command-stdout>' } }),
  { type: 'last-prompt', lastPrompt: '/compact', leafUuid: 'c-stdout', sessionId: 'copy' },
];

beforeEach(() => {
  config = mkdtempSync(join(tmpdir(), 'boite-splice-'));
  mkdirSync(folder(), { recursive: true });
});
afterEach(() => rmSync(config, { recursive: true, force: true }));

test('the source\'s entries after the fork join the compacted transcript on its last entry, renamed to it', () => {
  write('source', SOURCE);
  write('copy', COPY);
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'copy')).toBe(true);
  const added = read('copy').slice(COPY.length);
  // The metadata, the sidechain and the hook's stop note stay out; the chain is relinked around them.
  expect(added.map(line => [line['uuid'], line['parentUuid'], line['sessionId']])).toEqual([
    ['h1', 'c-stdout', 'copy'],
    ['a2', 'h1', 'copy'],
    ['r2', 'a2', 'copy'],
  ]);
  expect(added[1]!['message']).toEqual({ role: 'assistant', content: [{ type: 'tool_use', id: 'toolu_2', name: 'Bash', input: { command: 'echo' } }] });
  // Done once: a second call finds the tail there and writes nothing.
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'copy')).toBe(true);
  expect(read('copy')).toHaveLength(COPY.length + 3);
});

test('a tail with a tool call missing its result, a fork entry off the chain or a missing file splices nothing', () => {
  write('copy', COPY);
  const before = readFileSync(file('copy'), 'utf8');
  // The run ended before the batch's results were written.
  write('source', SOURCE.slice(0, 7));
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'copy')).toBe(false);
  // A native compaction after the fork started a new chain.
  write('source', [...SOURCE.slice(0, 4), entry('b', null, 'system', { subtype: 'compact_boundary' }), entry('after', 'b', 'user', { message: { role: 'user', content: 'x' } })]);
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'copy')).toBe(false);
  write('source', SOURCE);
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'nowhere' }, 'copy')).toBe(false);
  expect(spliceTail(config, cwd, { sessionId: 'gone', entry: 'r1' }, 'copy')).toBe(false);
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'gone')).toBe(false);
  expect(readFileSync(file('copy'), 'utf8')).toBe(before);
});

test('a fork at the source\'s last entry has nothing to splice', () => {
  write('source', SOURCE.slice(0, 4));
  write('copy', COPY);
  expect(tailAfter(readFileSync(file('source'), 'utf8'), 'r1')).toEqual([]);
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'copy')).toBe(true);
  expect(read('copy')).toHaveLength(COPY.length);
});

test('a session filed under another folder than its working directory\'s is found by its name', () => {
  mkdirSync(join(config, 'projects', 'truncated-name-1234'), { recursive: true });
  writeFileSync(join(config, 'projects', 'truncated-name-1234', 'source.jsonl'), SOURCE.map(line => JSON.stringify(line)).join('\n') + '\n');
  write('copy', COPY);
  expect(spliceTail(config, cwd, { sessionId: 'source', entry: 'r1' }, 'copy')).toBe(true);
  expect(read('copy')).toHaveLength(COPY.length + 3);
});
