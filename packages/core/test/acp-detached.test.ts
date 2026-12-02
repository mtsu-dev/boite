import { afterEach, describe, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { readDetachedWork, readPendingReply } from '../src/drivers/acp/detached.ts';

const homes: string[] = [];
afterEach(() => {
  for (const home of homes.splice(0)) rmSync(home, { recursive: true, force: true });
});

function home(): string {
  const path = mkdtempSync(join(tmpdir(), 'boite-detached-'));
  homes.push(path);
  return path;
}

function write(root: string, conversation: string, path: string[], body: unknown): string {
  const file = join(root, 'antigravity-acp', 'brain', conversation, '.system_generated', ...path);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, typeof body === 'string' ? body : JSON.stringify(body));
  return file;
}

/** A child `session` launched with `call`, its record dated `at` seconds. */
function child(root: string, session: string, name: string, call: string, at: number): void {
  const record = write(root, session, ['subagents', `${name}.json`], { state: 'SUBAGENT_STATE_RUNNING' });
  utimesSync(record, at, at);
  write(root, name, ['messages', 'launch.json'], {
    sender: session,
    sourceMetadata: { tool: { toolCall: { id: call, name: 'invoke_subagent', argumentsJson: '{}' } } },
  });
}

describe('detached children', () => {
  test("a session's past children do not hide the one this turn launched", async () => {
    const root = home();
    for (let index = 0; index < 64; index += 1) child(root, 'session', `old-${index}`, `old-call-${index}`, 1_000 + index);
    child(root, 'session', 'new', 'call', 2_000);
    expect(await readDetachedWork(root, 'session', new Set(['call']))).toEqual({ launched: 1, atWork: 1, ended: 0, allEnded: false });
  });

  test("a session inbox full of past reports does not hide a child at work", async () => {
    const root = home();
    for (let index = 0; index < 257; index += 1) {
      const file = write(root, 'session', ['messages', `old-${index}.json`], { sender: `old-${index}`, priority: 'MESSAGE_PRIORITY_LOW' });
      utimesSync(file, 1_000 + index, 1_000 + index);
    }
    child(root, 'session', 'new', 'call', 2_000);
    expect(await readDetachedWork(root, 'session', new Set(['call']))).toEqual({ launched: 1, atWork: 1, ended: 0, allEnded: false });
  });

  test('a child the read cannot see never lets the others prove the turn left nothing at work', async () => {
    const root = home();
    child(root, 'session', 'done', 'call', 2_000);
    write(root, 'session', ['messages', 'report.json'], { sender: 'done', priority: 'MESSAGE_PRIORITY_HIGH' });
    // Its launch went out, then its inbox took a file the read cannot parse.
    child(root, 'session', 'unread', 'call', 2_001);
    write(root, 'unread', ['messages', 'note.json'], '{"partial": tr');
    const work = await readDetachedWork(root, 'session', new Set(['call']));
    expect(work).toMatchObject({ launched: 1, ended: 1, allEnded: false });
    // A record written before its child's inbox: the launch is not on disk yet.
    const early = home();
    child(early, 'session', 'done', 'call', 2_000);
    write(early, 'session', ['messages', 'report.json'], { sender: 'done', priority: 'MESSAGE_PRIORITY_HIGH' });
    write(early, 'session', ['subagents', 'starting.json'], { state: 'SUBAGENT_STATE_RUNNING' });
    expect(await readDetachedWork(early, 'session', new Set(['call']))).toMatchObject({ launched: 1, ended: 1, allEnded: false });
    // Past the 64 newest records, a child at work is not read at all.
    const many = home();
    child(many, 'session', 'oldest', 'call', 1_000);
    for (let index = 0; index < 64; index += 1) {
      child(many, 'session', `new-${index}`, 'call', 2_000 + index);
      write(many, 'session', ['messages', `report-${index}.json`], { sender: `new-${index}`, priority: 'MESSAGE_PRIORITY_HIGH' });
    }
    const crowded = await readDetachedWork(many, 'session', new Set(['call']));
    expect(crowded).toMatchObject({ launched: 64, ended: 64, allEnded: false });
  });

  test('a launch whose child is not on disk yet keeps the turn from proving its children ended', async () => {
    const root = home();
    child(root, 'session', 'done', 'first', 2_000);
    write(root, 'session', ['messages', 'report.json'], { sender: 'done', priority: 'MESSAGE_PRIORITY_HIGH' });
    // The turn launched with two calls; the second child has no record or inbox yet.
    const calls = new Set(['first', 'second', 'read']);
    expect(await readDetachedWork(root, 'session', calls, new Set(['first', 'second']))).toMatchObject({ launched: 1, ended: 1, allEnded: false });
    expect(await readDetachedWork(root, 'session', calls, new Set(['first']))).toMatchObject({ launched: 1, ended: 1, allEnded: true });
  });

  test('a swarm roster the read cannot parse may hide a parked worker, so it proves nothing ended', async () => {
    const root = home();
    child(root, 'session', 'reader', 'call', 2_000);
    write(root, 'session', ['messages', 'report.json'], { sender: 'reader', priority: 'MESSAGE_PRIORITY_HIGH' });
    const roster = { members: { 'reader-1': { conversation_id: 'reader', phase: 'RUNNING', desired_state: 'RUNNING', wake_mode: 'mentions' } } };
    write(root, 'session', ['swarm', 'members.json'], roster);
    expect(await readDetachedWork(root, 'session', new Set(['call']))).toMatchObject({ launched: 1, ended: 0, allEnded: false });
    // Caught mid-write, the roster no longer says the reader is parked.
    write(root, 'session', ['swarm', 'members.json'], JSON.stringify(roster).slice(0, 40));
    expect(await readDetachedWork(root, 'session', new Set(['call']))).toMatchObject({ launched: 1, allEnded: false });
    // Parsed, but with no member map to say who is parked.
    for (const shape of [{}, { members: [] }]) {
      write(root, 'session', ['swarm', 'members.json'], shape);
      expect(await readDetachedWork(root, 'session', new Set(['call']))).toMatchObject({ launched: 1, allEnded: false });
    }
  });

  test('an unreadable read receipt proves no report is unread', async () => {
    const root = home();
    write(root, 'session', ['messages', 'report.json'], { id: 'report', sender: 'worker', priority: 'MESSAGE_PRIORITY_HIGH' });
    expect(await readPendingReply(root, 'session')).toBe(true);
    write(root, 'session', ['messages', 'read.json'], '{"report": tr');
    expect(await readPendingReply(root, 'session')).toBe(false);
    write(root, 'session', ['messages', 'read.json'], { report: true });
    expect(await readPendingReply(root, 'session')).toBe(false);
  });
});
