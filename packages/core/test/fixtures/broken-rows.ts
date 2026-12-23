import { Database } from 'bun:sqlite';
import { readFileSync, writeFileSync } from 'node:fs';

const PAGE = 4096;

/**
 * A journal file made without auto-vacuum. SQLite then follows the pages of a
 * long row one by one, each naming the next, and has no other way to its end.
 */
export function plainJournalFile(file: string): void {
  const db = new Database(file, { create: true });
  db.exec('CREATE TABLE plain (x); DROP TABLE plain;');
  db.close();
}

/**
 * Breaks the chains of the closed journal `file` whose pages hold nothing but
 * `letter`: from then on a statement that reads such a row past its first page
 * fails, whatever it wanted there. It counts pages read without a clock.
 * Answers how many pages were broken.
 */
export function breakLongRows(file: string, letter: string): number {
  const bytes = readFileSync(file), filler = Buffer.alloc(PAGE - 4, letter);
  let broken = 0;
  for (let at = PAGE; at + PAGE <= bytes.length; at += PAGE) {
    if (bytes.compare(filler, 0, PAGE - 4, at + 4, at + PAGE) !== 0) continue;
    bytes.writeUInt32BE(0xffffffff, at);
    broken += 1;
  }
  writeFileSync(file, bytes);
  return broken;
}
