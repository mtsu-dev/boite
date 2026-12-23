/**
 * The ids that a test makes up for what it writes in the journal, such as `history`. This core only reads those of its
 * own form, so each of them has one here, and a test reads its own again.
 */
import { createHash } from 'node:crypto';

const ALPHABET = '0123456789abcdefghjkmnpqrstvwxyz';
/** What the ids of a record begin with, by the field they are in. */
const PREFIXES: Record<string, string> = {
  threadId: 'thr_', parentThreadId: 'thr_', projectId: 'prj_', turnId: 'trn_', agentSessionId: 'agt_session_', messageId: 'msg_',
};
/** What the ids of a table begin with. */
export const OF_TABLE = { messages: 'msg_', projects: 'prj_', threads: 'thr_', turns: 'trn_' };

const made = new Map<string, string>();
const own = new Map<string, string>();

function idOf(prefix: string, name: string): string {
  if (name.startsWith(prefix) && name.length === prefix.length + 20) return name;
  const id = prefix + [...createHash('sha256').update(name).digest().subarray(0, 20)].map((byte) => ALPHABET[byte & 31]).join('');
  made.set(name, id);
  own.set(id, name);
  return id;
}

/** A record of a test as this core reads it. */
export function written<T extends { id: string }>(table: keyof typeof OF_TABLE, record: T): T {
  const named = Object.entries(record).map(([key, value]) => {
    const prefix = key === 'id' ? OF_TABLE[table] : PREFIXES[key];
    return [key, prefix !== undefined && typeof value === 'string' && value !== '' ? idOf(prefix, value) : value];
  });
  return Object.fromEntries(named) as T;
}

function swap<T>(value: T, names: Map<string, string>): T {
  if (names.size === 0 || value === undefined || value === null) return value;
  if (typeof value === 'string') return (names.get(value) ?? value) as T;
  if (Array.isArray(value)) return value.map((one) => swap(one, names)) as T;
  if (typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).map(([key, one]) => [key, swap(one, names)])) as T;
}

/** What a test asks, with the ids of the core. */
export const asked = <T>(value: T): T => swap(value, made);
/** What the core answers, with the ids of the test. */
export const answered = <T>(value: T): T => swap(value, own);
