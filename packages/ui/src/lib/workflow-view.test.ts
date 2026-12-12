import { afterEach, expect, test } from 'vitest';
import type { WorkflowInstance, WorkflowNode, WorkflowRun } from '@boite/contracts';
import { setLocaleSetting } from './i18n.svelte';
import { workflowFailure } from './failure-cause';
import { conditionLabel, nodeTiming, runTiming, stepsLabel, workflowDisplay, workflowError } from './workflow-view';

afterEach(async () => { await setLocaleSetting('en'); });

const instance = (key: string, patch: Partial<WorkflowInstance> = {}): WorkflowInstance => ({
  key, index: null, label: '', threadId: null, providerId: null, model: null, status: 'done', attempts: 1, task: 'Do it',
  result: null, output: null, error: null, startedAt: null, finishedAt: null, ...patch,
});
const node = (id: string, patch: Partial<WorkflowNode> = {}): WorkflowNode => ({
  id, title: id, profileId: null, after: [], forEach: null, status: 'done', instances: [], error: null, startedAt: null, finishedAt: null, ...patch,
});
const run = (nodes: WorkflowNode[], patch: Partial<WorkflowRun> = {}): WorkflowRun => ({
  id: 'wfr_1', rootThreadId: 't-1', name: 'Loop', status: 'failed', nodes, limits: { maxSteps: 24, maxConcurrency: 3 }, error: null,
  launchedBy: 'user', createdAt: 0, finishedAt: null, delivered: false,
  plan: { name: 'Loop', steps: [
    { id: 'tour', task: 'Try' },
    { id: 'verif', task: 'Check', after: ['tour'], output: { valide: 'boolean', notes: 'string' }, repeat: { from: 'tour', until: { path: 'verif.valide', equals: true }, max: 2 } },
  ] },
  ...patch,
} as WorkflowRun);

test("a condition, a spent loop and the execution limit read in the app's language", async () => {
  const spent = 'verif.valide = true still did not hold after 2 rounds of the loop from tour; a retry runs one more round';
  const verif = node('verif', { status: 'failed', exhausted: true, error: spent });
  const looped = run([node('tour'), verif], { error: `verif: ${spent}` });
  await setLocaleSetting('fr');
  expect(conditionLabel({ path: 'scan.text', notEmpty: true })).toBe("scan.text n'est pas vide");
  expect(conditionLabel({ path: 'rev.verdict', in: ['OK', 'FINE'] })).toBe('rev.verdict fait partie de "OK", "FINE"');
  expect(workflowError(looped.error!, looped)).toBe("verif : verif.valide = true n'était toujours pas vérifié après 2 tours de la boucle depuis Tour ; une relance fait un tour de plus.");
  expect(workflowError(spent, looped, verif)).not.toContain('still did not hold');
  expect(workflowError("1 execution would pass this run's limit of 24 (24 used); raise limits.maxSteps up to 64", looped))
    .toBe("1 exécution dépasserait la limite de 24 de ce workflow (24 déjà faites) ; relevez limits.maxSteps, jusqu'à 64.");
  expect(workflowError("3 executions would pass this run's limit of 24 (22 used); raise limits.maxSteps up to 64 or narrow the list", looped))
    .toBe("3 exécutions dépasseraient la limite de 24 de ce workflow (22 déjà faites) ; relevez limits.maxSteps, jusqu'à 64 ou réduisez la liste.");
  await setLocaleSetting('en');
  expect(conditionLabel({ path: 'scan.text', empty: true })).toBe('scan.text is empty');
  // A missing result names the fields the step's output shape asks for.
  expect(workflowError('verif: output: the answer has no ```json block', looped)).toBe('verif: Its answer did not include a result in the expected format, with valide, notes.');
});

test("the chat card's failure reads as the panel's banner, and the run's dividers in the app's language", async () => {
  const failed = run([node('tour', { status: 'failed', error: 'output: the answer has no ```json block' }), node('verif', { status: 'stopped' })]);
  await setLocaleSetting('fr');
  expect(workflowFailure(failed)).toBe('tour : Sa réponse ne contenait pas de résultat au format attendu.');
  expect(workflowFailure(failed)).not.toContain('```');
  expect(workflowDisplay('Workflow "Revue du parseur" failed')).toBe('Workflow « Revue du parseur » en échec');
  expect(workflowDisplay('Workflow "Revue" finished')).toBe('Workflow « Revue » terminé');
  expect(workflowDisplay('Workflow output did not match')).toBe("La réponse de l'étape ne correspondait pas au format attendu");
  expect(workflowDisplay('Review the parser')).toBeNull();
  // One agreement rule wherever progress shows: singular for 0 or 1 done.
  expect([stepsLabel({ done: 0, total: 1 }), stepsLabel({ done: 1, total: 2 }), stepsLabel({ done: 2, total: 3 })]).toEqual(['0 sur 1 faite', '1 sur 2 faite', '2 sur 3 faites']);
});

test("a run's elapsed time counts only the time its executions worked", () => {
  const t = 1_000_000;
  // Two seconds of work, then a retry five minutes later that ran three: a pause, a restart or the wait is not counted.
  const nodes = [
    node('tour', { instances: [instance('tour', { startedAt: t, finishedAt: t + 2000 })] }),
    node('verif', { instances: [instance('verif', { startedAt: t + 300_000, finishedAt: t + 303_000 })] }),
  ];
  const ended = runTiming(run(nodes, { createdAt: t - 60_000, finishedAt: t + 303_000 }));
  expect(ended.finishedAt! - ended.startedAt!).toBe(5000);
  expect(ended.active).toBe(false);
  // While one runs the shifted start stays put, so the live clock counts on from the work done.
  nodes[1]!.instances[0] = instance('verif', { status: 'running', startedAt: t + 300_000 });
  const live = runTiming(run(nodes, { status: 'running' }), t + 301_000);
  expect(live).toEqual({ startedAt: t + 301_000 - 3000, finishedAt: null, active: true });
  expect(runTiming(run(nodes, { status: 'running' }), t + 302_000).startedAt).toBe(live.startedAt);
  expect(runTiming(run([node('tour', { status: 'waiting' })]))).toEqual({ startedAt: null, finishedAt: null, active: false });
  // A step stopped before any of its executions started has no time of its own.
  expect(nodeTiming(node('s28', { status: 'stopped', startedAt: t, instances: [instance('s28', { status: 'stopped', finishedAt: t + 21_000 })] })).startedAt).toBeNull();
});

test('a retried step counts the time of its earlier attempts, as its tokens do', () => {
  const t = 1_000_000;
  // 21 s of work, a retry, then a stop a moment after the new attempt started: its tokens count both attempts.
  const step = { startedAt: t, finishedAt: t + 21_000 };
  const retried = node('a', { status: 'stopped', instances: [instance('a', { status: 'stopped', startedAt: t + 60_000, finishedAt: t + 60_400, previousAttempts: [{ threadId: 'thr_old', ...step }] })] });
  const card = nodeTiming(retried);
  expect(card.finishedAt! - card.startedAt!).toBe(21_400);
  const head = runTiming(run([retried], { status: 'stopped' }));
  expect(head.finishedAt! - head.startedAt!).toBe(21_400);
  // Retried and not started again yet, the step still shows the time it worked.
  const waiting = nodeTiming(node('a', { status: 'running', instances: [instance('a', { status: 'waiting', previousAttempts: [{ threadId: 'thr_old', ...step }] })] }));
  expect(waiting.finishedAt! - waiting.startedAt!).toBe(21_000);
});
