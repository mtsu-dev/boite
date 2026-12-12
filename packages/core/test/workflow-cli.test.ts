import { expect, test } from 'bun:test';
import type { WorkflowRun } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { emptyUsage } from '../src/usage.ts';
import { workflowCommand } from '../src/workflow-cli.ts';

const RUN: WorkflowRun = {
  id: 'wfr_retried', rootThreadId: 'root', name: 'Retried', status: 'done', plan: { name: 'Retried', steps: [{ id: 'scan', task: 't' }] },
  nodes: [{ id: 'scan', title: 'scan', profileId: null, after: [], forEach: null, status: 'done', error: null, startedAt: 1, finishedAt: 3, instances: [{
    key: 'scan', index: null, label: '', threadId: 'thr_second', providerId: 'echo', model: null, status: 'done', attempts: 1, task: 't', result: 'ok', output: null, error: null,
    startedAt: 2, finishedAt: 3, previousAttempts: [{ threadId: 'thr_first', finishedAt: 1 }, { threadId: 'thr_older', finishedAt: null }],
  }] }],
  limits: { maxConcurrent: 3, maxSteps: 24 }, error: null, launchedBy: 'agent', templateId: null, delivered: true, usage: emptyUsage(), createdAt: 1, updatedAt: 3, finishedAt: 3,
};

test('workflow show names the conversations of a retried execution\'s earlier attempts', async () => {
  const client = { call: async () => RUN } as unknown as CoreClient;
  for (const rest of [['show', RUN.id], ['show', RUN.id, '--details']]) {
    let lines: string[] = [];
    let value: unknown;
    await workflowCommand(client, 'root', rest, { cwd: '/' }, (printed, json) => { lines = printed; value = json; });
    expect(lines).toContain('      previous attempts: thr_first, thr_older');
    if (rest.length === 2) expect((value as { nodes: { instances: { previousAttempts: unknown }[] }[] }).nodes[0]!.instances[0]!.previousAttempts).toEqual(['thr_first', 'thr_older']);
  }
});

test('workflow save says when it replaces the plan saved under that name', async () => {
  const template = { id: 'wft_one', projectId: null, name: 'nightly', plan: { name: 'nightly', steps: [{ id: 'a', task: 'a' }, { id: 'b', task: 'b' }] }, createdAt: 1, updatedAt: 1 };
  let saved: unknown[] = [];
  const client = { call: async (method: string) => method === 'workflows.templates.list' ? saved : (saved = [template], template) } as unknown as CoreClient;
  const save = async () => {
    let lines: string[] = [];
    await workflowCommand(client, 'root', ['save', 'nightly', '{"name":"x","steps":[{"id":"a","task":"a"}]}'], { cwd: '/' }, printed => { lines = printed; });
    return lines;
  };
  expect(await save()).toEqual(['template: wft_one', 'name: nightly']);
  expect(await save()).toEqual(['template: wft_one', 'name: nightly', 'replaced: the plan of 2 steps saved under this name']);
});
