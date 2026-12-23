/**
 * Writes down what a core says while `tests.ts` runs its tests (`--wire <folder>`), for `keys.ts` to hold one core
 * against another: for each answer, refusal and event, the fields it had, not what was in them.
 *
 * A line for each thing seen for the first time: kind, name, field, what it is.
 */
import { appendFileSync } from 'node:fs';
import { join } from 'node:path';
import { TextSocket } from '../../packages/core/src/ws-client.ts';

const FILE = join(process.env.BOITE_TEST_WIRE as string, `${process.pid}.tsv`);
/** A word a program chose among a few, rather than one a person or a test wrote. */
const WORD = /^[a-z][\w-]{1,30}$/;
/** What tells one shape of a record from another. */
const KINDS = ['type', 'kind'];
/** The name of a thing, where a record is a table of them. */
const NAMED = /^(\w+[_-])?[\da-z]{16,}$|^[\da-f-]{32,}$|[./:\\ ]|^\d+$|^.{41,}$/;

const seen = new Set<string>();
const note = (line: string): void => {
  if (seen.has(line)) return;
  seen.add(line);
  appendFileSync(FILE, `${line}\n`);
};

/** How often each was said, to the next power of two. */
const times = new Map<string, number>();

function fields(of: string, at: string, value: unknown): void {
  if (Array.isArray(value)) {
    note(`${of}\t${at}\tlist`);
    for (const one of value) fields(of, `${at}[]`, one);
  } else if (typeof value === 'object' && value !== null) {
    const record = value as Record<string, unknown>;
    const kind = KINDS.map((key) => record[key]).find((word): word is string => typeof word === 'string' && WORD.test(word));
    const here = kind === undefined ? at : `${at}<${kind}>`;
    note(`${of}\t${here}\trecord`);
    for (const [key, one] of Object.entries(record)) fields(of, `${here}.${NAMED.test(key) ? '*' : key}`, one);
  } else {
    note(`${of}\t${at}\t${value === null ? 'null' : typeof value}`);
    if (typeof value === 'string' && WORD.test(value) && !NAMED.test(value)) note(`${of}\t${at}\t"${value}"`);
  }
}

function said(kind: string, name: string, value: unknown): void {
  const of = `${kind}\t${name}`;
  const count = (times.get(of) ?? 0) + 1;
  times.set(of, count);
  if ((count & (count - 1)) === 0) appendFileSync(FILE, `${of}\t#\t${count}\n`);
  fields(of, '', value);
}

const { onMessage, send } = TextSocket.prototype;
const asked = new WeakMap<TextSocket, Map<number, string>>();

TextSocket.prototype.send = function (text) {
  try {
    const { id, method } = JSON.parse(text) as { id?: number; method?: string };
    if (id !== undefined && method !== undefined) {
      if (!asked.has(this)) asked.set(this, new Map());
      asked.get(this)?.set(id, method);
    }
  } catch {
    /* no message of this contract */
  }
  send.call(this, text);
};

TextSocket.prototype.onMessage = function (listener) {
  onMessage.call(this, (text) => {
    try {
      const frame = JSON.parse(text) as { id?: number; method?: string; params?: unknown; result?: unknown; error?: { code: number; data?: unknown } };
      const method = frame.id === undefined ? undefined : asked.get(this)?.get(frame.id);
      if (method === undefined && frame.id === undefined && frame.method !== undefined) said('event', frame.method, frame.params);
      else if (method !== undefined && frame.error !== undefined) said('refusal', method, { [frame.error.code]: frame.error.data ?? null });
      else if (method !== undefined) said('answer', method, frame.result);
    } catch {
      /* no message of this contract */
    }
    listener(text);
  });
};
