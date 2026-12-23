import { Database, type Statement } from 'bun:sqlite';
import { expect, spyOn, test } from 'bun:test';
import { noteSlowStatements, statementName } from '../src/journal/statement-names.ts';

test('a slow statement is named by its verb and its table, never by what it was given', () => {
  expect(statementName('SELECT parts FROM messages WHERE id = ?')).toBe('sql select messages');
  expect(statementName('\n  insert or replace into "part_blobs" (a) VALUES (?)')).toBe('sql insert part_blobs');
  expect(statementName('UPDATE turns SET status = ?')).toBe('sql update turns');
  expect(statementName('PRAGMA incremental_vacuum(3)')).toBe('sql pragma incremental_vacuum');
  expect(statementName('ANALYZE "main"."turns"')).toBe('sql analyze turns');
  expect(statementName('ANALYZE turns')).toBe('sql analyze turns');
  expect(statementName('SELECT 1 FROM main.messages')).toBe('sql select messages');
  expect(statementName('SELECT 1')).toBe('sql select');
  expect(statementName('')).toBe('sql statement');
});

test('every way to run a statement is timed, and a caller busy between two rows is not', () => {
  const db = new Database(':memory:');
  const notes: [string, number][] = [];
  let now = 0;
  const clock = spyOn(performance, 'now').mockImplementation(() => now);
  // What a statement takes: this many ms each time it is run or asked for a row.
  const takes = (statement: Statement, ms: number): void => {
    for (const method of ['all', 'get', 'run', 'values'] as const) {
      const own = statement[method].bind(statement) as (...args: unknown[]) => unknown;
      statement[method] = ((...args: unknown[]) => { now += ms; return own(...args); }) as never;
    }
    const own = statement.iterate.bind(statement);
    statement.iterate = function* () { for (const row of own()) { now += ms; yield row; } } as typeof statement.iterate;
  };
  try {
    let cost = 60;
    const query = db.query.bind(db), prepare = db.prepare.bind(db), made = new WeakSet<object>();
    const priced = (statement: Statement): Statement => { if (!made.has(statement)) { made.add(statement); takes(statement, cost); } return statement; };
    db.query = ((sql: string) => priced(query(sql))) as typeof db.query;
    db.prepare = ((sql: string) => priced(prepare(sql))) as typeof db.prepare;
    noteSlowStatements(db, (label, ms) => notes.push([label, ms]));
    db.exec('CREATE TABLE messages (id TEXT); INSERT INTO messages VALUES (1), (2), (3)');
    const cached = 'SELECT id FROM messages';
    expect(db.query(cached).all()).toHaveLength(3);
    // The cached statement is timed once a call, however often it is asked for.
    expect(db.query(cached).get()).toEqual({ id: '1' });
    expect(db.query(cached).values()).toHaveLength(3);
    db.query('DELETE FROM messages WHERE id = ?').run('secret');
    for (const _ of db.prepare('SELECT id FROM messages ORDER BY id').iterate()) now += 1_000;
    expect(notes).toEqual([
      ['sql select messages', 60], ['sql select messages', 60], ['sql select messages', 60], ['sql delete messages', 60], ['sql select messages', 180],
    ]);
    notes.length = 0;
    cost = 49;
    db.query('SELECT max(id) FROM messages').get();
    expect(notes).toEqual([]);
  } finally { clock.mockRestore(); db.close(); }
});
