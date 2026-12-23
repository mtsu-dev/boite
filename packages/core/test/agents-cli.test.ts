import { expect, test } from 'bun:test';
import { COORDINATION_RECENT_COMPLETION_MS, type AgentContact } from '@boite/contracts';
import { agentsCommand, askArgs, contactLine, resolveAgent, threadArgument } from '../src/agents-cli.ts';
import type { CoreClient } from '../src/client.ts';
import { parse } from '../src/cli-args.ts';
import { coordinationGuide } from '../src/coordination-letter.ts';

const now = 1_800_000_000_000;
const contact: AgentContact = { coreId: 'here', threadId: 'thread', title: 'Worker', machine: 'Test machine', resources: '', status: 'idle', mode: 'brief', activeAt: now };

test('boite mochi, boite bot and boite agent are one command, and so are their settings and their flag', () => {
  const run = (word: string) => parse([word, 'schedule', '{"name":"Morning"}', '--json']);
  expect(run('mochi')).toEqual(run('bot'));
  expect(run('mochi')).toEqual(run('agent'));
  expect(run('mochi').positional).toEqual(['bot', 'schedule', '{"name":"Morning"}']);

  const settings = (word: string, flag: string) => parse(['settings', word, 'request', 'status', 'paused', flag, 'Ada', '--why', 'Quiet week']);
  const asked = settings('mochi', '--mochi');
  expect(asked.positional).toEqual(['settings', 'bot', 'request', 'status', 'paused']);
  expect(asked.bot).toBe('Ada');
  expect(settings('bot', '--bot')).toEqual(asked);
  expect(settings('agent', '--agent')).toEqual(asked);

  // --key belongs to the event of all three spellings; any other command refuses it.
  const event = (word: string) => parse([word, 'event', 'Ada', '--key', 'ci', 'The', 'build', 'failed']);
  expect(event('mochi').key).toBe('ci');
  expect(event('mochi')).toEqual(event('bot'));
  expect(event('mochi')).toEqual(event('agent'));
  expect(() => parse(['threads', 'send', 'thr_a', '--key', 'ci'])).toThrow('unknown flag --key');
});

test('activity advice uses successful completion, warns on unknown history and allows a recent follow-up', () => {
  expect(contactLine(contact, 'here', now)).toContain('not working');
  expect(contactLine(contact, 'here', now)).toContain('discouraged');
  expect(contactLine({ ...contact, lastCompletedAt: null }, 'here', now)).toContain('no completed turn');
  expect(contactLine({ ...contact, lastCompletedAt: now - COORDINATION_RECENT_COMPLETION_MS }, 'here', now)).not.toContain('warning:');
  expect(contactLine({ ...contact, lastCompletedAt: now - COORDINATION_RECENT_COMPLETION_MS - 1 }, 'here', now)).toContain('discouraged');
  expect(contactLine({ ...contact, lastCompletedAt: now + 1 }, 'here', now)).toContain('discouraged');
  // A crashed thread is unfinished work, not a finished one to leave alone.
  expect(contactLine({ ...contact, lastCompletedAt: now - COORDINATION_RECENT_COMPLETION_MS - 1, status: 'error' }, 'here', now)).toContain('note: its last turn failed; a message wakes it to resume.');
  for (const status of ['running', 'queued', 'waiting'] as const) expect(contactLine({ ...contact, status }, 'here', now)).not.toContain('warning:');
});

test('contact output exposes project restoration and an automatic delivery pause', () => {
  const line = contactLine({ ...contact, projectArchived: true, paused: true }, 'here', now);
  expect(line).toContain('project archived; delivery will restore it');
  expect(line).toContain('coordination paused');
});

test('threads ask keeps its own flags out of the request text, and the CLI hands them over as typed', () => {
  const words = parse(['threads', 'ask', 'someone', 'on', 'the', 'docs', '--to', 'Studio-B/thr_abc', '--new', '--wait', '--timeout', '30', '--json']);
  expect(words.json).toBe(true);
  expect(words.positional.slice(0, 2)).toEqual(['threads', 'ask']);
  expect(askArgs(words.positional.slice(2))).toEqual({ text: 'someone on the docs', target: 'Studio-B/thr_abc', want: 'thread', wait: true, timeout: 30 });
  expect(parse(['agents', 'ask', 'x', '--share']).positional).toEqual(['threads', 'ask', 'x', '--share']);
  expect(askArgs(['--contact', 'Studio', 'a', 'reviewer'])).toEqual({ text: 'a reviewer', contact: 'Studio', wait: false });
  expect(() => askArgs(['--new', '--share', 'x'])).toThrow('exclude each other');
  expect(() => askArgs(['--to', 'thr_abc', 'x'])).toThrow('<contact>/<thread-id>');
  expect(() => askArgs(['--project', 'x', 'y'])).toThrow('unknown flag --project');
  expect(() => askArgs(['--wait'])).toThrow('needs the request text');
  // After `--`, a word like `--timeout` is the request's, and the CLI hands `--` over.
  const typed = parse(['threads', 'ask', '--wait', '--', 'how', 'to', 'pass', '--timeout', 'to', 'curl']);
  expect(askArgs(typed.positional.slice(2))).toEqual({ text: 'how to pass --timeout to curl', wait: true });
  // Other threads commands still refuse a flag they do not know.
  expect(() => parse(['threads', 'send', 'thr_a', 'hi', '--new'])).toThrow('unknown flag --new');
});

test('a thread address written as the composer mentions it, with its @, names the same thread', () => {
  const core = 'a'.repeat(64);
  const contacts: AgentContact[] = [{ ...contact, coreId: core, threadId: 'thr_0123456789ab' }];
  expect(resolveAgent('@thr_0123456789ab', contacts, core)).toEqual(resolveAgent('thr_0123456789ab', contacts, core));
  // The box writes a bare id only for a thread of its own machine: it stays there when another machine has
  // a thread of that id, and when the directory leaves it out (finished, or past its cap): the core decides.
  const elsewhere: AgentContact[] = [{ ...contact, coreId: 'b'.repeat(64), threadId: 'thr_0123456789ab' }];
  expect(resolveAgent('@thr_0123456789ab', elsewhere, core)).toEqual({ coreId: core, threadId: 'thr_0123456789ab' });
  expect(resolveAgent('@thr_0123456789ab', [], core)).toEqual({ coreId: core, threadId: 'thr_0123456789ab' });
  expect(() => resolveAgent('thr_0123456789ab', [], core)).toThrow('no reachable thread');
  // A machine that did not answer listed none of its threads: the address may be right, so the error names it.
  expect(() => resolveAgent('build-box/thr_0123456789ab', [], core, ['Build box'])).toThrow('no reachable thread has this address (unavailable, so not searched: Build box)');
  expect(resolveAgent(`@${core}/thr_0123456789ab`, [], 'other')).toEqual({ coreId: core, threadId: 'thr_0123456789ab' });
  expect(threadArgument('@thr_0123456789ab')).toBe('thr_0123456789ab');
  expect(threadArgument('thr_0123456789ab')).toBe('thr_0123456789ab');
});

test('threads read of an @ address asks the core for this machine\'s thread without the directory, and its next page keeps the @', async () => {
  const core = 'a'.repeat(64);
  const asked: unknown[] = [];
  const client = { call: async (method: string, params: { target?: unknown }) => {
    if (method === 'collaboration.get') return { self: { coreId: core, threadId: 'thr_reader' }, messages: [] };
    if (method === 'collaboration.directory') throw new Error('read @thr_x asked the directory');
    asked.push(params.target);
    return { contact: { ...contact, coreId: core, threadId: 'thr_0123456789ab' }, more: false,
      entries: [{ id: 'e1', at: now, role: 'assistant', tools: [], text: 'half', offset: 0, length: 8, next: 4 }] };
  } } as unknown as CoreClient;
  const printed: string[] = [];
  await agentsCommand(client, 'thr_reader', ['read', '@thr_0123456789ab'], { wait: false }, lines => printed.push(...lines));
  expect(asked).toEqual([{ coreId: core, threadId: 'thr_0123456789ab' }]);
  expect(printed.join('\n')).toContain("boite threads read '@thr_0123456789ab' --entry e1 --offset 4");
});

test('an address is looked for on the machine it names, and a bare id on this one before the others', async () => {
  const core = 'a'.repeat(64), far = 'b'.repeat(64);
  const local: AgentContact = { ...contact, coreId: core, threadId: 'thr_near' };
  const remote: AgentContact = { ...contact, coreId: far, threadId: 'thr_far', machine: 'Build box' };
  let asked: unknown[] = [];
  const client = { call: async (method: string, params: { machine?: string; target?: unknown }) => {
    if (method === 'collaboration.get') return { self: { coreId: core, threadId: 'thr_reader' }, messages: [] };
    if (method !== 'collaboration.directory') return { contact: remote, more: false, entries: [], read: params.target };
    asked.push(params.machine);
    return { agents: params.machine === undefined || params.machine === 'build-box' ? [local, remote] : [local], unavailable: params.machine === 'laptop' ? ['Laptop'] : [] };
  } } as unknown as CoreClient;
  const lookups = async (address: string) => {
    asked = [];
    let read: unknown;
    await agentsCommand(client, 'thr_reader', ['read', address], { wait: false }, (_lines, value) => { read = (value as { read: unknown }).read; });
    return { asked, read };
  };
  expect(await lookups('build-box/thr_far')).toEqual({ asked: ['build-box'], read: { coreId: far, threadId: 'thr_far' } });
  expect(await lookups('thr_near')).toEqual({ asked: ['here'], read: { coreId: core, threadId: 'thr_near' } });
  expect(await lookups('thr_far')).toEqual({ asked: ['here', undefined], read: { coreId: far, threadId: 'thr_far' } });
  // One that does not answer is named, and the others are left alone.
  expect(await lookups('laptop/thr_far').then(() => '', (error: Error) => error.message)).toContain('unavailable, so not searched: Laptop');
  expect(asked).toEqual(['laptop']);
});

test('a mention is read with its @ address quoted: PowerShell drops a bare @word, so the guide and the usage say to quote it', async () => {
  expect(coordinationGuide(false)).toContain("`boite threads read '@thread-id'`");
  const client = { call: async () => { throw new Error('no call expected'); } } as unknown as CoreClient;
  expect(await agentsCommand(client, 'thr_self', ['read'], { wait: false }, () => {}).then(() => '', (error: Error) => error.message)).toContain("quote an @ address ('@thr_x')");
});

test('threads ask --wait on an open conversation waits only for that thread, unless refused', async () => {
  const waits: unknown[] = [];
  let status = 'accepted';
  const client = { call: async (method: string, params: unknown) => {
    if (method === 'collaboration.ask') return { status, contact: 'Desk', coreId: 'desk', target: { threadId: 'thr_remote' }, followUp: { letterId: 'letter', status: 'queued' } };
    if (method === 'collaboration.get') return { self: { coreId: 'local', threadId: 'thr_self' } };
    if (method !== 'collaboration.wait') throw new Error(method);
    waits.push(params);
    return { letters: [] };
  } } as unknown as CoreClient;
  const args = ['ask', '--to', 'Desk/thr_remote', 'progress?'];
  await agentsCommand(client, 'thr_self', [...args, '--wait', '--timeout', '7'], { wait: false }, () => {});
  const printed: string[] = [];
  await agentsCommand(client, 'thr_self', args, { wait: true, timeout: 3 }, lines => printed.push(...lines));
  expect(printed.join(' ')).toContain('queued');
  status = 'refused';
  await agentsCommand(client, 'thr_self', args, { wait: true }, () => {});
  expect(waits).toEqual([7000, 3000].map(timeoutMs => ({ threadId: 'thr_self', from: { coreId: 'desk', threadId: 'thr_remote' }, timeoutMs })));
});
