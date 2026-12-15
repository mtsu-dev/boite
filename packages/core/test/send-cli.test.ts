import { expect, test } from 'bun:test';
import { RpcErrorCode } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { RpcCallError } from '../src/client.ts';
import { sendCommand } from '../src/send-cli.ts';

const coreId = 'a'.repeat(64);

/** A core that answers the reads `boite send` makes and records every call. */
function stubCore(answers: Record<string, unknown>) {
  const calls: string[] = [];
  const client = {
    core: { coreId },
    call: async (method: string) => {
      calls.push(method);
      if (method === 'delegation.send') throw new RpcCallError({ code: RpcErrorCode.Refused, message: 'not a parent or a direct child', data: { field: 'toThreadId' } });
      return answers[method];
    },
  } as unknown as CoreClient;
  const routed: string[][] = [];
  const routes = { threads: async (words: string[]) => { routed.push(['threads', ...words]); }, thread: async (words: string[]) => { routed.push(['thread', ...words]); } };
  const send = (...rest: string[]) => sendCommand(client, 'thr_me', rest, 'req-1', () => {}, routes);
  return { calls, routed, send };
}

const noMochi = { agentId: null, name: null, projects: [] };

test('local addresses try delegation first and let a mochi steer the local thread', async () => {
  for (const prefix of ['here', coreId, coreId.slice(0, 6)]) {
    const core = stubCore({
      'delegation.get': { agents: [] },
      'resident.view': { agentId: 'm1', name: 'Mochi', projects: [{ id: 'p1', name: 'Notes', path: '/n' }] },
    });
    await core.send(`${prefix}/thr_notes`, 'go');
    expect(core.calls[0]).toBe('delegation.send');
    expect(core.routed).toEqual([['thread', 'send', 'thr_notes', 'go']]);
  }
});

test('a machine that is not the child\'s never reaches the child here', async () => {
  const core = stubCore({ 'delegation.get': { agents: [{ thread: { id: 'thr_kid' } }], messages: [] }, 'resident.view': noMochi });
  await core.send('otherpc/thr_kid', 'stop');
  expect(core.calls).not.toContain('delegation.send');
  expect(core.routed).toEqual([['threads', 'send', 'otherpc/thr_kid', 'stop']]);
});

test('a mochi steers a thread of a project another machine entrusted to it', async () => {
  const core = stubCore({
    'delegation.get': { agents: [], messages: [] },
    'resident.view': { agentId: 'm1', name: 'Mochi', projects: [{ id: 'p1', name: 'otherpc/Notes', path: '/n', machine: 'otherpc' }] },
    'collaboration.directory': { agents: [{ threadId: 'thr_notes', machine: 'otherpc', project: 'Notes' }] },
  });
  await core.send('otherpc/thr_notes', 'go');
  expect(core.routed).toEqual([['thread', 'send', 'otherpc/thr_notes', 'go']]);
});

test('a group bot\'s letter id is answered like any other', async () => {
  const id = `gb-${'a'.repeat(40)}`;
  const core = stubCore({ 'collaboration.get': { self: { coreId: 'c1' }, messages: [{ id, to: { threadId: 'thr_me', coreId: 'c1' } }] } });
  await core.send(id, 'yes');
  expect(core.routed).toEqual([['threads', 'reply', id, 'yes']]);
});
