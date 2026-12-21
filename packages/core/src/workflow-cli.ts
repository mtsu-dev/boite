/**
 * `boite workflow`: plans go in as JSON (a file or inline), runs come back as
 * one line per step. The help is the format's whole manual, because the
 * model writing a plan may never have seen Boite before.
 */
import { existsSync, readFileSync } from 'node:fs';
import { isAbsolute, resolve } from 'node:path';
import { executionsUsed, workflowHeld, type WorkflowControlAction, type WorkflowInstance, type WorkflowNode, type WorkflowPlan, type WorkflowRun, type WorkflowStepEdit, type WorkflowStepPlan } from '@boite/contracts';
import type { CoreClient } from './client.ts';
import { Usage } from './cli-args.ts';
import { worktreeLine } from './delegation/messages.ts';

export const WORKFLOW_HELP = `A workflow is a JSON plan the core runs for you: every step is a child
agent, a step starts as soon as the steps it depends on end, and the results
come back to you in one message. Delegation need not be enabled. If it is
enabled and paused, the pause blocks plan checks and new runs.

{
  "name": "Review the parser",
  "limits": { "maxConcurrent": 3, "maxSteps": 24 },
  "steps": [
    { "id": "scan",
      "task": "List the source files of src/parser that changed this week.",
      "output": { "files": ["string"] } },
    { "id": "review", "forEach": "scan.files", "model": "codex/gpt-6.3-astra", "effort": "high",
      "task": "Review {{item}} for malformed-input bugs. Do not edit files.",
      "output": { "bugs": [{ "line": "number", "text": "string" }] } },
    { "id": "fix", "when": { "path": "review.bugs", "notEmpty": true },
      "task": "Fix these bugs, one commit each: {{review.bugs}}" },
    { "id": "report", "after": ["fix"],
      "task": "Summarize what was reviewed and fixed: {{review}}" }
  ]
}

Fields of a step:
  id        letters, digits, _ or -, starting with a letter, 32 at most
  task      the brief; {{step}}, {{step.field}}, {{item}}, {{index}} are filled in.
            The step sees only this text: name its files and how to verify.
  model     optional: provider/model from boite delegate models, any harness;
            left out, the step runs on the owner's default subagent model,
            else on this conversation's model
  effort    optional: a reasoning level that model lists
  profile   optional: a profile id from boite delegate profiles
  after     step ids that must end first (steps named anywhere else are added)
  forEach   a path to a list: one execution per item, {{item}} is the item
  when      { "path": ..., "equals": value | "notEquals": value | "in": [values]
            | "notEmpty": true | "empty": true }; on a fanned-out step's path,
            equals and in hold when every item matches
  repeat    on the step that closes a loop: { "from": step, "until": condition,
            "max": rounds }. While until does not hold once this step ends,
            from, this step and every step between them run again (max 2 to 10,
            3 by default), each in its own conversation, told what this step
            said; out of rounds the step fails and a retry runs one round more
  output    the JSON shape the step must return: "string", "number",
            "boolean", "any", [shape], or { "key": shape }
  checkpoint optional: true holds the steps after it once it ends, and the
            run's end, until you continue; you are woken with its result
  worktree  optional: true runs the step in a git worktree of its own,
            branched from your HEAD; the summary names its branch to merge
  machine   optional: another machine of the group (as delegate spawn --machine);
            the step runs there in the project named like yours, model and
            effort from that machine's list; it returns output as a json block
  project   optional, with machine: one of that machine's projects
A path reads a step's output (or its answer when it has none). On a fanned-out
step, "review.bugs" collects the bugs of every item into one list.

Run it: write the plan to a file, boite workflow check plan.json, then
boite workflow run plan.json. Report the run ID, then keep working or end your
turn: the results arrive as one message, do not poll. boite delegate list
shows its progress; boite workflow show <run-id> reports each step's state.
Add a step id or execution key (such as review#0) for its result, or
--details for the full run.

A step with output returns it with boite workflow output '<json>' or a final
\`\`\`json block; the core checks the shape and asks once more on a mismatch.
Steps share this checkout unless they set worktree: give parallel steps distinct files. A failed step
stops new launches and is reported to you at once, while running steps finish;
boite workflow retry <run-id> <step> runs it again with what it held back, and
boite workflow retry <run-id> runs every failed step.

A fix and review loop: the reviewer closes it, the fixer reads its verdict.
  { "id": "fix", "task": "Fix what the review asks for, or implement X first." },
  { "id": "review", "after": ["fix"], "output": { "verdict": "string", "notes": "string" },
    "task": "Review the diff. verdict is APPROVE or CHANGES.",
    "repeat": { "from": "fix", "until": { "path": "review.verdict", "equals": "APPROVE" }, "max": 4 } }
Steps after a loop read it through its closing step; worktree and machine
steps do not run in a loop.

Change the plan on the way. A step with "checkpoint": true wakes you with its
result once it ends; the steps after it wait. Then, on any step that has not
started yet (outside loops):
  boite workflow edit <run-id> '{"id": "fix", "task": "...", "model": null}'
            replaces the fields given, null removes one, checked as a new step
  boite workflow skip <run-id> <step>       skipped, as a false when
  boite workflow extend <run-id> <steps>    more steps, which may follow any step
  boite workflow continue <run-id> [step]   the steps after the checkpoint start;
            on a step still to end, it will not hold
A held checkpoint keeps the run open, so continue it even with nothing after it.`;

function readPlan(raw: string | undefined, cwd: string, what: string): unknown {
  if (raw === undefined || raw.length === 0) throw new Usage(`${what}: pass a JSON file or inline JSON`);
  const trimmed = raw.trim();
  let body = trimmed;
  if (!trimmed.startsWith('{') && !trimmed.startsWith('[')) {
    const path = isAbsolute(raw) ? raw : resolve(cwd, raw);
    if (!existsSync(path)) throw new Error(`${what}: ${path} does not exist`);
    body = readFileSync(path, 'utf8');
  }
  try {
    return JSON.parse(body);
  } catch (error) {
    throw new Error(`${what}: not JSON (${(error as Error).message})`);
  }
}

const MARK: Record<WorkflowNode['status'], string> = { waiting: '[ ]', running: '[>]', done: '[x]', failed: '[!]', skipped: '[-]', stopped: '[s]' };
const shortError = (error: string | null) => error && error.length > 160 ? error.slice(0, 157) + '...' : error;

function nodeRow(node: WorkflowNode, detailed = false, run?: WorkflowRun): string {
  const counts = `${node.forEach === null ? '' : ` ${node.instances.filter(i => i.status === 'done').length}/${node.instances.length}`}${node.round ? ` round=${node.round}` : ''}`;
  const inst = node.instances.find(i => i.model);
  const model = inst ? `${inst.providerId}/${inst.model}${inst.effort ? ` effort=${inst.effort}` : ''}` : '';
  const held = run && (run.status === 'running' || run.status === 'paused') && workflowHeld(run, node) ? ' checkpoint: waiting for boite workflow continue' : '';
  return `${MARK[node.status]} ${node.id}${counts} ${node.status}${held}${model ? ` ${model}` : ''}${node.error ? ` error=${JSON.stringify(detailed ? node.error : shortError(node.error))}` : ''}`;
}

function runHead(run: WorkflowRun): string[] {
  const steps = executionsUsed(run);
  return [`run: ${run.id}`, `name: ${run.name}`, `status: ${run.status}${run.error ? ` (${run.error})` : ''}`, `executions: ${steps}/${run.limits.maxSteps}`];
}

function value(output: unknown, result: string | null): string {
  if (output !== null && output !== undefined) return JSON.stringify(output);
  return result === null ? '' : JSON.stringify(result);
}

type Print = (lines: string[], value: unknown) => void;

/** The conversations of a retried execution's earlier attempts. */
const previousAttempts = (instance: WorkflowInstance): string[] | undefined => instance.previousAttempts?.map(attempt => attempt.threadId);

function showRun(run: WorkflowRun, selector: string | undefined, print: Print): void {
  const detailed = selector !== undefined;
  const all = selector === '--details';
  const nodes = !detailed || all ? run.nodes : run.nodes.flatMap(node => {
    if (node.id === selector) return [node];
    const instances = node.instances.filter(instance => instance.key === selector);
    return instances.length ? [{ ...node, instances, previous: undefined }] : [];
  });
  if (!nodes.length && detailed && !all) throw new Error(`workflow show: no step or execution ${JSON.stringify(selector)} in ${run.id}`);
  const lines = runHead(detailed ? run : { ...run, error: shortError(run.error) });
  for (const node of nodes) {
    lines.push(nodeRow(node, detailed, run));
    for (const inst of node.instances) {
      const label = inst.label ? ` ${JSON.stringify(inst.label)}` : '';
      lines.push(`    ${inst.key}${label} ${inst.status}${inst.threadId ? ` thread=${inst.threadId}` : ''}${inst.error ? ` error=${JSON.stringify(detailed ? inst.error : shortError(inst.error))}` : ''}`);
      const attempts = previousAttempts(inst);
      if (attempts?.length) lines.push(`      previous attempts: ${attempts.join(', ')}`);
      if (detailed) {
        const shown = value(inst.output, inst.result);
        if (shown) lines.push(`      ${shown}`);
        if (inst.worktree) lines.push(`      ${worktreeLine(inst.worktree)}`);
      }
    }
  }
  if (detailed) {
    print(lines, all ? run : { id: run.id, status: run.status, nodes });
    return;
  }
  lines.push(`Results: boite workflow show ${run.id} <step-or-execution>`);
  print(lines, {
    id: run.id, name: run.name, status: run.status, error: shortError(run.error), limits: run.limits, usage: run.usage,
    nodes: nodes.map(({ id, status, round, error, instances }) => ({
      id, status, round, error: shortError(error),
      instances: instances.map(instance => ({ key: instance.key, label: instance.label, status: instance.status,
        threadId: instance.threadId, error: shortError(instance.error), previousAttempts: previousAttempts(instance) })),
    })),
  });
}

export async function workflowCommand(client: CoreClient, threadId: string, rest: string[], io: { cwd: string }, print: Print, requestId?: string): Promise<void> {
  const action = rest[0] ?? 'help';
  const request = requestId ?? crypto.randomUUID();
  const runId = (): string => {
    if (!rest[1] || rest[1] === '--details') throw new Usage(`workflow ${action} needs a run id from boite workflow list`);
    return rest[1];
  };
  const control = async (verb: WorkflowControlAction, stepId?: string) => {
    const run = await client.call('workflows.control', { threadId, runId: runId(), action: verb, ...(stepId ? { stepId } : {}) });
    print([...runHead(run), ...run.nodes.map(node => nodeRow(node, false, run))], run);
  };
  switch (action) {
    case 'help':
      print([WORKFLOW_HELP], { help: WORKFLOW_HELP });
      return;
    case 'check': {
      const plan = readPlan(rest.slice(1).join(' '), io.cwd, 'workflow check') as WorkflowPlan;
      const { levels } = await client.call('workflows.check', { threadId, plan });
      print(['plan: valid', ...levels.map((ids, i) => `column ${i + 1}: ${ids.join(', ')}`)], { levels });
      return;
    }
    case 'run': {
      const plan = readPlan(rest.slice(1).join(' '), io.cwd, 'workflow run') as WorkflowPlan;
      const run = await client.call('workflows.start', { threadId, plan, requestId: request });
      const shown = await client.call('panel.open', { threadId, surface: { kind: 'workflow', runId: run.id } }).catch(() => ({ shown: false }));
      print([...runHead(run), ...run.nodes.map(node => nodeRow(node, false, run)), `shown to the user: ${shown.shown ? 'yes' : 'no'}`, 'The results arrive as one message when the run ends. Do other work or end your turn; do not poll.'], run);
      return;
    }
    case 'start': {
      const name = rest.slice(1).join(' ').trim();
      if (!name) throw new Error('workflow start needs a template name or id from boite workflow templates');
      const templates = await client.call('workflows.templates.list', { threadId });
      const template = templates.find(t => t.id === name) ?? templates.find(t => t.name.toLowerCase() === name.toLowerCase());
      if (!template) throw new Error(`no template ${JSON.stringify(name)}; boite workflow templates lists them`);
      const run = await client.call('workflows.start', { threadId, plan: template.plan, templateId: template.id, requestId: request });
      await client.call('panel.open', { threadId, surface: { kind: 'workflow', runId: run.id } }).catch(() => undefined);
      print([...runHead(run), ...run.nodes.map(node => nodeRow(node, false, run))], run);
      return;
    }
    case 'list': {
      const runs = await client.call('workflows.list', { threadId });
      const rows = runs.map(run => ({ id: run.id, name: run.name, status: run.status,
        completedSteps: run.nodes.filter(node => node.status === 'done' || node.status === 'skipped').length,
        totalSteps: run.nodes.length, updatedAt: run.updatedAt, error: shortError(run.error) }));
      print(rows.length === 0 ? ['workflows: none'] : rows.map(row => `${row.id} ${row.status} ${JSON.stringify(row.name)} ${row.completedSteps}/${row.totalSteps} steps`), rows);
      return;
    }
    case 'show': {
      if (rest.length > 3) throw new Usage('workflow show takes one run id and optionally a step, execution, or --details');
      const run = await client.call('workflows.get', { threadId, runId: runId() });
      showRun(run, rest[2], print);
      return;
    }
    case 'extend': {
      const steps = readPlan(rest.slice(2).join(' '), io.cwd, 'workflow extend');
      const list = (Array.isArray(steps) ? steps : (steps as { steps?: unknown }).steps) as WorkflowStepPlan[];
      const run = await client.call('workflows.extend', { threadId, runId: runId(), steps: list, requestId: request });
      print([...runHead(run), ...run.nodes.map(node => nodeRow(node, false, run))], run);
      return;
    }
    case 'pause':
    case 'resume':
    case 'stop':
      await control(action);
      return;
    case 'retry':
    case 'continue':
      if (rest.length > 3) throw new Usage(`workflow ${action} takes one run id and optionally a step`);
      await control(action, rest[2]);
      return;
    case 'skip':
      if (!rest[2] || rest.length > 3) throw new Usage('workflow skip takes one run id and one step that has not started');
      await control('skip', rest[2]);
      return;
    case 'edit': {
      const step = readPlan(rest.slice(2).join(' '), io.cwd, 'workflow edit') as WorkflowStepEdit;
      const run = await client.call('workflows.edit', { threadId, runId: runId(), step, requestId: request });
      print([...runHead(run), ...run.nodes.map(node => nodeRow(node, false, run))], run);
      return;
    }
    case 'output': {
      const raw = rest.slice(1).join(' ');
      let parsed: unknown;
      try {
        parsed = JSON.parse(raw);
      } catch {
        parsed = readPlan(raw, io.cwd, 'workflow output');
      }
      const result = await client.call('workflows.output', { threadId, value: parsed });
      print([`accepted: ${result.step}`, 'End your turn with a short summary; the output is already recorded.'], result);
      return;
    }
    case 'templates': {
      const templates = await client.call('workflows.templates.list', { threadId });
      print(templates.length === 0 ? ['templates: none'] : templates.map(t => `${t.id} ${JSON.stringify(t.name)} ${t.plan.steps.length} steps`), templates);
      return;
    }
    case 'save': {
      const name = rest[1];
      if (!name) throw new Error('workflow save needs a name, then a plan or a run id');
      const source = rest.slice(2).join(' ');
      const plan = source.startsWith('wfr_')
        ? (await client.call('workflows.get', { threadId, runId: source })).plan
        : readPlan(source, io.cwd, 'workflow save') as WorkflowPlan;
      // The owner refreshes a template by its name: said, so a saved plan never goes unnoticed.
      const earlier = (await client.call('workflows.templates.list', { threadId })).find(t => t.name === name.trim());
      const template = await client.call('workflows.templates.save', { threadId, name, plan });
      print([`template: ${template.id}`, `name: ${template.name}`, ...(earlier ? [`replaced: the plan of ${earlier.plan.steps.length} steps saved under this name`] : [])], template);
      return;
    }
    default:
      throw new Usage(`workflow: unknown action ${action}`);
  }
}
