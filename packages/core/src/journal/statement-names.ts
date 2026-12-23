import type { Database, Statement } from 'bun:sqlite';

/** A statement shorter than this is not looked at: `LoopWatch.note` drops it too. */
const SLOW_MS = 50;

/**
 * What a statement does and to which table: `sql select messages`, without the
 * schema it may name first (`"main"."messages"`). Never a value: those are
 * bound, and only a name is read here.
 */
export function statementName(sql: string): string {
  const [, verb = 'statement'] = /^\s*([a-z]+)/i.exec(sql) ?? [];
  const [, table = ''] = /\b(?:from|into|update|pragma|analyze|table)\s+(?:"?[a-z_]\w*"?\.)?"?([a-z_]\w*)/i.exec(sql) ?? [];
  return `sql ${verb.toLowerCase()}${table === '' ? '' : ` ${table.toLowerCase()}`}`;
}

/**
 * Tells `note` of every statement that held the event loop, whoever ran it: a
 * request past its first await, a timer, a turn that ends. The label of the
 * work around it is noted too; a stall with none of those still says which
 * table was read. Two clock reads per call.
 */
export function noteSlowStatements(db: Database, note: ((label: string, ms: number) => void) | undefined): void {
  if (note === undefined) return;
  const seen = new WeakSet<object>();
  const took = (sql: string, ms: number): void => { if (ms >= SLOW_MS) note(statementName(sql), ms); };
  const watched = <T extends (...args: never[]) => unknown>(run: T, sql: string | undefined): T => ((...args: never[]) => {
    const started = performance.now();
    try { return run(...args); } finally { took(sql ?? String(args[0]), performance.now() - started); }
  }) as T;
  // Row by row, only the reads count: what the caller does between two of them is its own.
  function* walked(rows: IterableIterator<unknown>, sql: string): IterableIterator<unknown> {
    let ms = 0;
    try {
      for (;;) {
        const started = performance.now();
        const { done, value } = rows.next();
        ms += performance.now() - started;
        if (done === true) return;
        yield value;
      }
    } finally { rows.return?.(); took(sql, ms); }
  }
  const watch = (statement: Statement, sql: string): Statement => {
    if (seen.has(statement)) return statement;
    seen.add(statement);
    for (const method of ['all', 'get', 'run', 'values'] as const) statement[method] = watched(statement[method].bind(statement), sql) as never;
    const iterate = statement.iterate.bind(statement);
    statement.iterate = ((...args: never[]) => walked(iterate(...args), sql)) as typeof statement.iterate;
    return statement;
  };
  const query = db.query.bind(db), prepare = db.prepare.bind(db);
  db.query = ((sql: string) => watch(query(sql), sql)) as typeof db.query;
  db.prepare = ((sql: string, ...rest: []) => watch(prepare(sql, ...rest), sql)) as typeof db.prepare;
  db.run = watched(db.run.bind(db) as never, undefined) as typeof db.run;
  db.exec = watched(db.exec.bind(db) as never, undefined) as typeof db.exec;
}
