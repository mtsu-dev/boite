/*
 * The contract, as behaviour. Each scenario drives one method through an
 * environment and throws on the first answer that differs from the rule, so
 * the same list runs against the real core over WebSocket
 * (`packages/core/test/contract.test.ts`) and against the in-memory client
 * (`packages/ui/src/lib/fake-client.contract.test.ts`). A scenario makes
 * everything it touches and reads codes, data keys and events, never message
 * text: the words may change, the refusal may not.
 */
import { COMPOSER_SCENARIOS } from './composer.ts';
import { DESIGN_SCENARIOS } from './design.ts';
import { CONTACT_MAIL_SCENARIOS } from './contact-mail.ts';
import { CONTACTS_BOT_SCENARIOS } from './contacts-bot.ts';
import { SHARED_SCENARIOS } from './shared-projects.ts';
import { COUNCIL_SCENARIOS } from './council.ts';
import { MCP_SCENARIOS } from './mcp.ts';
import { STATE_SCENARIOS } from './state.ts';
import { PRESENCE_SCENARIOS } from './presence.ts';
import { WHIP_SCENARIOS } from './whips.ts';
import { BOITE_INSTRUCTION_SCENARIOS } from './boite-instructions.ts';
import { ANNOUNCEMENTS_SCENARIOS } from './announcements.ts';
import { MESSAGE_SEARCH_SCENARIOS } from './message-search.ts';
import { NOTEBOOK_SCENARIOS } from './notebooks.ts';
import { TRANSCRIPT_SCENARIOS } from './transcripts.ts';
import { DECISION_SCENARIOS } from './decisions.ts';
import { MOCHI_MEMORY_SCENARIOS } from './mochi-memory.ts';
import { MOCHI_MAIL_SCENARIOS } from './mochi-mail.ts';
import { REMOTE_ACCESS_SCENARIOS } from './remote-access.ts';
import { MERGE_SCENARIOS } from './merge.ts';
import { DOMAIN_SCENARIOS } from './domains.ts';
import { MOVE_PREVIEW_SCENARIOS } from './move-preview.ts';
import { THREAD_SNOOZE_SCENARIOS } from './thread-snooze.ts';
import { DEFAULT_SUBAGENT_ROUTE_SCENARIOS } from './default-subagent-route.ts';
import { PROJECT_CATEGORY_SCENARIOS } from './project-categories.ts';
import { INCIDENT_SCENARIOS } from './incidents.ts';
import { SCREEN_SCENARIOS } from './screens.ts';
import { BUILDS_SCENARIOS } from './builds.ts';
import { PANEL_APP_SCENARIOS } from './panel-apps.ts';
import { STORAGE_CLEANUP_SCENARIOS } from './storage-cleanup.ts';
import { JOB_WAKE_SCENARIOS } from './job-wakes.ts';
import { REWIND_SCENARIOS } from './rewind.ts';
import { AGENT_CHANGES_SCENARIOS } from './agent-changes.ts';
import { REASONING_SCENARIOS } from './reasoning.ts';
import { WORKFLOW_SCENARIOS } from './workflows.ts';
import { BRAIN_SKILL_SCENARIOS } from './brain-skills.ts';
import {
  GROUP_INVITE_PREFIX,
  PROJECT_NAME_MAX,
  RpcErrorCode,
  VIEW_BLOCK_MAX_BYTES,
  type Account,
  type Project,
  type ProviderSummary,
  type RpcEventName,
  type RpcEvents,
  type RpcMethodName, type RpcParams, type RpcResult,
  type ThreadSummary,
} from '../../packages/contracts/src/index.ts';

export interface ContractEnv {
  /** Another isolated Contacts core, with no real account or public network. */
  newContact(): Promise<ContractEnv>;
  /** A new connection to this same core, for private-record and access boundaries. */
  peer(role?: { agentThreadId: string }): Promise<ContractEnv>;
  disconnect(): void;
  call<M extends RpcMethodName>(method: M, params: RpcParams<M>): Promise<RpcResult<M>>;
  on<E extends RpcEventName>(event: E, handler: (payload: RpcEvents[E]) => void): () => void;
  /** A folder that exists, a new one per call. */
  newFolder(): Promise<string>;
  /** A path where no folder is. */
  missingFolder(): string;
  /** Takes a folder `newFolder` made off the disk, as a repository deleted outside the app. */
  removeFolder(path: string): Promise<void>;
  /** The same folder spelt in another case, or null where the file system tells case apart. */
  otherCase(path: string): string | null;
}

export type Scenario = (env: ContractEnv) => Promise<void>;

/** The code and data of a refused call, whichever client carried it. */
export function failure(error: unknown): { code: number; data: Record<string, unknown> } {
  const raw = error as { code?: unknown; data?: unknown; rpc?: { code?: unknown; data?: unknown } };
  const source = raw?.rpc ?? raw;
  if (typeof source?.code !== 'number') throw error;
  const data = typeof source.data === 'object' && source.data !== null ? (source.data as Record<string, unknown>) : {};
  return { code: source.code, data };
}

function check(condition: boolean, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

function same(actual: unknown, expected: unknown, what: string): void {
  const a = JSON.stringify(actual);
  const b = JSON.stringify(expected);
  check(a === b, `${what}: expected ${b}, got ${a}`);
}

/** Awaits a call that must be refused with `code`, and returns the refusal's data. */
async function refusedWith(call: Promise<unknown>, code: number, keys: string[] = []): Promise<Record<string, unknown>> {
  let answer: unknown;
  try {
    answer = await call;
  } catch (error) {
    const { code: got, data } = failure(error);
    check(got === code, `expected code ${code}, got ${got} (${error instanceof Error ? error.message : String(error)})`);
    for (const key of keys) check(key in data, `the refusal's data has no ${key}: ${JSON.stringify(data)}`);
    return data;
  }
  throw new Error(`expected code ${code}, the call answered ${JSON.stringify(answer)?.slice(0, 200)}`);
}

export async function until(what: string, test: () => Promise<boolean> | boolean, timeoutMs = 5000): Promise<void> {
  const started = Date.now();
  while (!(await test())) {
    if (Date.now() - started > timeoutMs) throw new Error(`timed out waiting for ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

/** Every event of these names, in arrival order, until `stop`. */
function record(env: ContractEnv, names: RpcEventName[]): { events: { name: RpcEventName; payload: unknown }[]; stop(): void } {
  const events: { name: RpcEventName; payload: unknown }[] = [];
  const offs = names.map((name) => env.on(name, (payload) => events.push({ name, payload })));
  return { events, stop: () => offs.forEach((off) => off()) };
}

interface Echo {
  provider: ProviderSummary;
  account: Account;
  model: string;
  levels: string[];
  projectId: string;
  projectPath: string;
}

/** The echo provider, its account, its default model and a new project to work in. */
async function echo(env: ContractEnv): Promise<Echo> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find((entry) => entry.protocol === 'echo');
  check(provider !== undefined, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find((entry) => entry.providerId === provider.id);
  check(account !== undefined, 'no echo account');
  const model = provider.models.find((entry) => entry.default === true) ?? provider.models[0];
  check(model !== undefined, 'the echo provider lists no model');
  const project = await env.call('projects.add', { path: await env.newFolder(), name: 'contract' });
  return { provider, account, model: model.id, levels: model.effort?.levels.map((level) => level.id) ?? [], projectId: project.id, projectPath: project.path };
}

function thread(env: ContractEnv, setup: Echo, title = 'contract'): Promise<ThreadSummary> {
  return env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: setup.account.id, title });
}

async function summary(env: ContractEnv, threadId: string): Promise<ThreadSummary> {
  const found = (await env.call('threads.list', { includeArchived: true })).find((entry) => entry.id === threadId);
  check(found !== undefined, `thread ${threadId} is not listed`);
  return found;
}

/** One echo turn, run to its end, so the thread has a turn to ask in. */
async function finishedTurn(env: ContractEnv, threadId: string, prompt = 'hello'): Promise<void> {
  // Listen before starting: a fast turn can finish before the reply. The test
  // runner bounds the wait even on hosts where streaming takes over five seconds.
  let off!: () => void;
  const finished = new Promise<RpcEvents['turn.finished']>(resolve => {
    off = env.on('turn.finished', turn => {
      if (turn.threadId === threadId) resolve(turn);
    });
  });
  try {
    const started = await env.call('turns.start', { threadId, prompt });
    const turn = await finished;
    same([turn.id, turn.status], [started.id, 'done'], 'the completed echo turn');
  } finally { off(); }
}

/** A thread with a two-option, single-choice card on it. */
async function asked(env: ContractEnv): Promise<{ setup: Echo; threadId: string; questionId: string }> {
  const setup = await echo(env);
  const { id: threadId } = await thread(env, setup);
  await finishedTurn(env, threadId);
  const { questionId } = await env.call('questions.ask', { threadId, text: 'Which one?', options: ['short', 'long'] });
  return { setup, threadId, questionId };
}

async function stillPending(env: ContractEnv, threadId: string, questionId: string): Promise<void> {
  const pending = await env.call('questions.list', { threadId });
  check(pending.some((request) => request.id === questionId), 'a refused answer dropped the question');
}

/** A provider this machine cannot run that signs in, with a new account of its own. */
async function unavailable(env: ContractEnv): Promise<{ provider: ProviderSummary; account: Account }> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find((entry) => !entry.available && entry.login !== false);
  check(provider !== undefined, 'every provider that signs in is available: nothing to refuse');
  const account = await env.call('accounts.add', { providerId: provider.id, label: 'contract', useDefaultLocation: false });
  return { provider, account };
}

export const SCENARIOS: Record<string, Scenario> = {
  'an agent proposes a machine move and only the owner can choose or dismiss it': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    const agent = await env.peer({ agentThreadId: threadId });
    const destination = { threadId, coreId: 'f'.repeat(64), projectId: 'absent-project' };
    try {
      same(await agent.call('agent.proposeMachineMove', { threadId, reason: 'Continue on another machine.' }), { ok: true }, 'the proposal');
      same((await summary(env, threadId)).machineMove?.status, 'proposed', 'the proposal is visible to the owner');
      await refusedWith(agent.call('threads.moveMachines', { threadId }), RpcErrorCode.Refused);
      await refusedWith(agent.call('threads.moveToMachine', destination), RpcErrorCode.Refused);
      await refusedWith(agent.call('threads.moveMachineCancel', { threadId }), RpcErrorCode.Refused);
      same(await env.call('threads.moveMachines', { threadId }), [], 'no eligible destination');
      await refusedWith(env.call('threads.moveToMachine', destination), RpcErrorCode.Refused);
      same((await env.call('threads.moveMachineCancel', { threadId })).machineMove, null, 'the owner dismissed the proposal');
    } finally { agent.disconnect(); }
  },
  'project todos are listed, moved and removed for the threads of their project, without fields of the retired board': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    const card = await env.call('todos.add', { threadId, text: 'Plain card' });
    same((await env.call('todos.update', { threadId, todoId: card.id, status: 'claimed' })).status, 'claimed', 'the moved card');
    const listed = await env.call('todos.list', { threadId });
    same(listed.map((todo) => [todo.id, todo.status]), [[card.id, 'claimed']], 'the listed cards');
    for (const field of ['goalThreadId', 'goal', 'shared']) check(!(field in listed[0]!), `a card still carries ${field}`);
    await env.call('todos.remove', { threadId, todoId: card.id });
    same(await env.call('todos.list', { threadId }), [], 'the cards after removal');
  },
  ...SHARED_SCENARIOS,
  ...COMPOSER_SCENARIOS,
  ...DESIGN_SCENARIOS,
  ...CONTACT_MAIL_SCENARIOS,
  ...CONTACTS_BOT_SCENARIOS,
  'terminals.run records a command as a system message of the last turn, without a turn of its own, and refuses what it cannot run': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    await refusedWith(env.call('terminals.run', { threadId, command: 'echo contract' }), RpcErrorCode.Refused);
    await env.call('threads.subscribe', { threadId });
    const turn = await env.call('turns.start', { threadId, prompt: 'hello' });
    await until('turn finish', async () => (await env.call('threads.get', { threadId })).turns.find(entry => entry.id === turn.id)?.status === 'done');
    await refusedWith(env.call('terminals.run', { threadId, command: '  ' }), RpcErrorCode.InvalidParams, ['field']);
    await refusedWith(env.call('terminals.run', { threadId: 'thr_contract_missing', command: 'echo contract' }), RpcErrorCode.NotFound);
    const agent = await env.peer({ agentThreadId: threadId });
    try { await refusedWith(agent.call('terminals.run', { threadId, command: 'echo contract' }), RpcErrorCode.Refused); } finally { agent.disconnect(); }
    const { messageId } = await env.call('terminals.run', { threadId, command: 'echo contract' });
    await until('the run message', async () => (await env.call('threads.get', { threadId })).messages.some(message => message.id === messageId), 20_000);
    const current = await env.call('threads.get', { threadId });
    same(current.turns.map(entry => entry.id), [turn.id], 'the turns after a run');
    const message = current.messages.find(entry => entry.id === messageId)!;
    same([message.role, message.turnId, message.state], ['system', turn.id, 'complete'], 'the run message');
    const part = message.parts[0];
    check(part?.type === 'tool' && part.userRun !== undefined, 'the run is a tool part the user ran');
    same([part.status, part.exitCode, part.input], ['done', 0, { command: 'echo contract' }], 'the run part');
    same(await env.call('terminals.runStop', { threadId, runId: 'run-contract-gone' }), { stopped: false }, 'stopping a run that ended');
  },
  'secrets.protect grants access only when a user sends the reference': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    for (const [scope, field] of [[{}, 'projectId'], [{ threadId: 7 }, 'threadId'], [{ projectId: false }, 'projectId']] as const) {
      const malformed = { ...scope, lifetime: 'hour', values: ['synthetic'] } as unknown as RpcParams<'secrets.protect'>;
      const data = await refusedWith(env.call('secrets.protect', malformed), RpcErrorCode.Refused, ['field', 'expected']);
      same(data['field'], field, 'invalid key scope');
    }
    await refusedWith(env.call('secrets.protect', { threadId, lifetime: 'hour', values: Array(65).fill('synthetic') }), RpcErrorCode.Refused);
    const { refs } = await env.call('secrets.protect', { threadId, lifetime: 'hour', values: ['synthetic key for this contract'] });
    same(await env.call('secrets.held', { threadId }), { held: [] }, 'no grant before sending');
    await env.call('turns.start', { threadId, prompt: `Use ${refs[0]}` });
    const { held } = await env.call('secrets.held', { threadId });
    same(held.map(entry => entry.ref), refs, 'only the sent key');
    same(await env.call('secrets.revoke', { threadId, ref: refs[0]! }), { revoked: true }, 'take it back');
  },
  'secrets.held and secrets.revoke answer for a conversation, refuse an unknown one and a malformed ref': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    same(await env.call('secrets.held', { threadId }), { held: [] }, 'keys a new conversation holds');
    same(await env.call('secrets.revoke', { threadId, ref: 'secret:sec_contract0' }), { revoked: false }, 'revoking a key no one holds');
    await refusedWith(env.call('secrets.revoke', { threadId, ref: 'not-a-ref' }), RpcErrorCode.Refused, ['field']);
    await refusedWith(env.call('secrets.held', { threadId: 'thr_contract_missing' }), RpcErrorCode.NotFound);
    await refusedWith(env.call('secrets.revoke', { threadId: 'thr_contract_missing', ref: 'secret:sec_contract0' }), RpcErrorCode.NotFound);
  },
  'diagnostics file export supplies a named report and refuses a caller-selected path': async env => {
    const report = await env.call('diagnostics.exportFile', {});
    check(/^boite-diagnostics-.+\.txt$/.test(report.name), 'expected a diagnostics filename');
    check(Number.isSafeInteger(report.bytes) && report.bytes > 0, 'expected a nonempty report');
    if (report.url === undefined) {
      same(new TextEncoder().encode(report.text).byteLength, report.bytes, 'report size in bytes');
    } else {
      check(/^\/file\/[A-Za-z0-9_-]{32,}$/.test(report.url), 'expected a file ticket');
      check(report.text === undefined, 'the ticket reply included the report text');
    }
    const params = { path: env.missingFolder() } as unknown as RpcParams<'diagnostics.exportFile'>;
    await refusedWith(env.call('diagnostics.exportFile', params), RpcErrorCode.InvalidParams);
  },
  'turns.resume refuses a completed turn without opening another turn': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    const { id: turnId } = await env.call('turns.start', { threadId, prompt: 'Finish this once' });
    await until('the completed turn', async () => (await summary(env, threadId)).status === 'idle');
    const data = await refusedWith(env.call('turns.resume', { threadId, turnId }), RpcErrorCode.Refused);
    same(data, { field: 'turnId', threadId, turnId }, 'the rejected source');
    same((await env.call('threads.get', { threadId })).turns.map(turn => turn.id), [turnId], 'the turns after refusal');
  },
  'terminal creation retries keep the first thread and turn after its selection changes': async env => {
    const setup = await echo(env);
    const request = { project: setup.projectId, model: `${setup.provider.id}/${setup.model}`, prompt: 'Open a conversation', clientRequestId: 'contract-create-prompt' };
    const first = await env.call('threads.createFromPrompt', request);
    const threadId = first.thread.id;
    check(first.thread.projectId === setup.projectId && first.turn.threadId === threadId, 'the first turn did not start in the selected project');
    await env.call('threads.update', { threadId, permissionMode: 'yolo' });
    const retry = await env.call('threads.createFromPrompt', request);
    same([retry.thread.id, retry.turn.id], [threadId, first.turn.id], 'the original creation receipt');
    await refusedWith(env.call('threads.createFromPrompt', { ...request, prompt: 'Different content' }), RpcErrorCode.Refused);
    const created = (await env.call('threads.list', {})).filter(entry => entry.projectId === setup.projectId);
    same(created.map(entry => entry.id), [threadId], 'the threads created by retries');
    await until('the first turn to finish', async () => (await summary(env, threadId)).status === 'idle');
    same((await env.call('threads.get', { threadId })).turns.map(turn => turn.id), [first.turn.id], 'the turns created by retries');
  },
  'concurrent task changes preserve distinct ids and let one task change independently': async env => {
    const { id: threadId } = await thread(env, await echo(env));
    const texts = ['Read the contract', 'Check the receipt'];
    await Promise.all(texts.map(text => env.call('threads.tasks.change', { threadId, action: 'add', text })));
    const tasks = await env.call('threads.tasks.get', { threadId });
    same(tasks.map(task => task.text).sort(), [...texts].sort(), 'the atomically added tasks');
    same(new Set(tasks.map(task => task.id)).size, 2, 'distinct task ids');
    const chosen = tasks.find(task => task.text === texts[0])!;
    await env.call('threads.tasks.change', { threadId, action: 'done', id: chosen.id });
    same(await env.call('threads.tasks.get', { threadId }), tasks.map(task => task.id === chosen.id ? { ...task, status: 'completed' } : task), 'the task plan after completing one task');
  },
  'thread usage applies the execution provider and reports coverage for the range': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await finishedTurn(env, threadId);
    const finishedAt = (await env.call('threads.get', { threadId })).turns[0]?.finishedAt;
    check(typeof finishedAt === 'number', 'the turn has no finish time');
    const edges = [finishedAt, finishedAt + 1];
    const detail = await env.call('usage.thread', { threadId, edges, providerId: setup.provider.id });
    same(detail.thread.threadId, threadId, 'thread usage identity');
    same(detail.thread.turns, 1, 'finished turns');
    same(detail.turns.map((turn) => turn.providerId), [setup.provider.id], 'provider of the finished turn');
    same(detail.reported, detail.turns.filter((turn) => turn.usage !== null).length, 'reported turns');
    same(detail.priced, detail.turns.filter((turn) => turn.usage?.costUsdEquivalent != null).length, 'priced turns');
    const other = await env.call('usage.thread', { threadId, edges, providerId: 'absent-provider' });
    same([other.thread.turns, other.turns.length, other.reported, other.priced], [0, 0, 0, 0], 'usage for another provider');
    await refusedWith(env.call('usage.thread', { threadId, edges, providerId: ' ' }), RpcErrorCode.InvalidParams);
  },
  'where mochi creation asks first, a thread gets a card: Approve creates the mochi with full access, Decline creates none': async (env) => {
    const before = await env.call('settings.get', {});
    const setup = await echo(env);
    const created = await thread(env, setup, 'mochi card');
    await finishedTurn(env, created.id);
    const tag = Math.random().toString(36).slice(2, 7);
    const named = async (name: string) => (await env.call('agents.snapshot', {})).profiles.find((profile) => profile.name === name);
    try {
      await env.call('settings.set', { agentBotCreation: 'ask' });
      const asked = await env.call('agents.create', { threadId: created.id, name: `Scribe${tag}`, domain: 'Notes' });
      check(!('agent' in asked) && asked.setting.kind === 'bot' && asked.setting.bot.name === `Scribe${tag}`, 'asking returns the card, not a mochi');
      check((await named(`Scribe${tag}`)) === undefined, 'no mochi exists before the owner approves');
      check((await env.call('questions.list', { threadId: created.id })).some((question) => question.id === asked.questionId && question.setting?.kind === 'bot'), 'the card is open in the calling thread');
      await refusedWith(env.call('agents.create', { threadId: created.id, name: `scribe${tag}` }), RpcErrorCode.Refused, ['field']);
      const made = await env.call('agents.create.approve', { threadId: created.id, questionId: asked.questionId });
      check(made.agent.name === `Scribe${tag}` && made.agent.selection.permissionMode === 'bypassPermissions', 'approving creates the mochi with full access');
      check(!(await env.call('questions.list', { threadId: created.id })).some((question) => question.id === asked.questionId), 'approving settles the card');

      const second = await env.call('agents.create', { threadId: created.id, name: `Herald${tag}` });
      check(!('agent' in second), 'a second mochi asks again');
      await env.call('questions.answer', { threadId: created.id, questionId: second.questionId, optionIds: ['refuse'] });
      check((await named(`Herald${tag}`)) === undefined, 'declining creates nothing');
      await refusedWith(env.call('agents.create.approve', { threadId: created.id, questionId: second.questionId }), RpcErrorCode.NotFound, ['field']);

      await env.call('settings.set', { agentBotCreation: 'free' });
      const free = await env.call('agents.create', { threadId: created.id, name: `Free${tag}` });
      check('agent' in free && free.agent.name === `Free${tag}`, 'free creates at once');
    } finally {
      await env.call('settings.set', { agentBotCreation: before.agentBotCreation ?? 'free' });
      for (const name of [`Scribe${tag}`, `Free${tag}`]) {
        const agent = await named(name);
        if (agent) await env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);
      }
    }
  },
  ...COUNCIL_SCENARIOS,
  ...MCP_SCENARIOS,
  ...STATE_SCENARIOS,
  ...PRESENCE_SCENARIOS,
  ...WHIP_SCENARIOS,
  ...BOITE_INSTRUCTION_SCENARIOS,
  ...BRAIN_SKILL_SCENARIOS,
  ...ANNOUNCEMENTS_SCENARIOS,
  ...MESSAGE_SEARCH_SCENARIOS,
  ...NOTEBOOK_SCENARIOS,
  ...TRANSCRIPT_SCENARIOS,
  ...DECISION_SCENARIOS,
  ...MOCHI_MEMORY_SCENARIOS,
  ...MOCHI_MAIL_SCENARIOS,
  ...REMOTE_ACCESS_SCENARIOS,
  ...MERGE_SCENARIOS,
  ...DOMAIN_SCENARIOS,
  ...MOVE_PREVIEW_SCENARIOS,
  ...THREAD_SNOOZE_SCENARIOS,
  ...DEFAULT_SUBAGENT_ROUTE_SCENARIOS,
  ...PROJECT_CATEGORY_SCENARIOS,
  ...INCIDENT_SCENARIOS,
  ...SCREEN_SCENARIOS,
  ...BUILDS_SCENARIOS,
  ...PANEL_APP_SCENARIOS,
  ...STORAGE_CLEANUP_SCENARIOS,
  ...JOB_WAKE_SCENARIOS,
  ...REWIND_SCENARIOS,
  ...AGENT_CHANGES_SCENARIOS,
  'group.cancelDevice answers a link nobody issued and refuses what is no Add a device link by its field': async env => {
    same(await env.call('group.cancelDevice', { url: 'http://127.0.0.1:1/?grant=never-issued#join=boite-invite-none' }), { ok: true }, 'a link this core never issued');
    same((await refusedWith(env.call('group.cancelDevice', { url: 'not a link' }), RpcErrorCode.InvalidParams))['field'], 'url', 'the refused field');
  },
  ...REASONING_SCENARIOS,
  ...WORKFLOW_SCENARIOS,
  'worktree recovery paths are visible to the owner only': async env => {
    same(await env.call('worktrees.recoveries', {}), [], 'the empty recovery inventory');
    const { id } = await thread(env, await echo(env), 'Worktree recovery access');
    const agent = await env.peer({ agentThreadId: id });
    try {
      await refusedWith(agent.call('worktrees.recoveries', {}), RpcErrorCode.Refused);
    } finally {
      agent.disconnect();
    }
  },
  'agent.model holds the selection until the owner approves and never starts another turn': async env => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    const before = await env.call('agent.model', { threadId });
    const effort = setup.levels.find(level => level !== before.effort);
    check(effort !== undefined, 'echo has no other effort level');
    await refusedWith(env.call('agent.model', { threadId, effort }), RpcErrorCode.Refused);
    const turn = await env.call('turns.start', { threadId, prompt: '[question]' });
    const questions = () => env.call('questions.list', { threadId });
    await until('the echo question', async () => (await questions()).length === 1);
    const question = (await questions())[0]!;
    same((await env.call('agent.model', { threadId, effort })).when, 'turn-end', 'request held');
    same(await env.call('agent.model', { threadId }), before, 'running selection');
    await env.call('questions.answer', { threadId, questionId: question.id, optionIds: [question.options[0]!.id] });
    await until('the model approval', async () => (await questions()).some(q => q.modelSwitch));
    const approval = (await questions()).find(q => q.modelSwitch)!;
    same(await env.call('agent.model', { threadId }), before, 'selection before approval');
    await env.call('questions.answer', { threadId, questionId: approval.id, optionIds: ['once'] });
    same(await env.call('agent.model', { threadId }), { ...before, effort }, 'approved selection');
    same((await env.call('threads.get', { threadId })).turns.map(t => t.id), [turn.id], 'approval starts no turn');
  },
  'agent.done refuses another thread, puts an idle one in Done and refuses it there': async (env) => {
    const setup = await echo(env);
    const own = await thread(env, setup, 'own');
    const other = await thread(env, setup, 'other');
    await finishedTurn(env, own.id);
    // An agent reaches only its own thread. The fake's peer holds a copy of the threads, so the owner's connection does the rest.
    const agent = await env.peer({ agentThreadId: own.id });
    await refusedWith(agent.call('agent.done', { threadId: other.id }), RpcErrorCode.Refused);
    // The answer is not read yet: Done waits for the user to read it.
    same(await env.call('agent.done', { threadId: own.id }), { threadId: own.id, when: 'read' }, 'an idle thread not read yet');
    await until('the held Done', async () => typeof (await summary(env, own.id)).agentDoneAt === 'number');
    same((await summary(env, own.id)).archived, false, 'a thread whose answer is not read');
    await env.call('threads.markRead', { threadId: own.id });
    await until('the thread in Done', async () => { const row = await summary(env, own.id); return row.archived && typeof row.doneAt === 'number'; });
    same((await summary(env, other.id)).archived, false, 'the other thread');
    same((await refusedWith(env.call('agent.done', { threadId: own.id }), RpcErrorCode.Refused, ['field']))['field'], 'threadId', 'a thread already in Done');
  },
  'artifacts.viewBlock reuses HTML and refuses empty or oversized UTF-8 input': async (env) => {
    const html = '<p>Shared view</p>';
    const { url } = await env.call('artifacts.viewBlock', { html });
    check(typeof url === 'string' && url.length > 0, 'a view block has no address');
    same((await env.call('artifacts.viewBlock', { html })).url, url, 'the same HTML keeps its address');
    check((await env.call('artifacts.viewBlock', { html: '<p>Other view</p>' })).url !== url, 'different HTML shares an address');
    await refusedWith(env.call('artifacts.viewBlock', { html: ' \n' }), RpcErrorCode.Refused);
    await refusedWith(env.call('artifacts.viewBlock', { html: 'é'.repeat(VIEW_BLOCK_MAX_BYTES / 2 + 1) }), RpcErrorCode.Refused);
  },
  'policy.get reports no restrictions when no admin policy file exists': async (env) => {
    const policy = await env.call('policy.get', {});
    same([policy.present, policy.values, policy.locked, policy.problems, policy.failedClosed],
      [false, {}, [], [], false], 'a missing policy leaves user preferences unlocked');
  },
  'providers.addLocal writes an ACP provider with a default account, providers.removeLocal takes it away, each refusal names its field': async (env) => {
    const heard = record(env, ['providers.updated']);
    const added = await env.call('providers.addLocal', { name: 'Contract Local', command: 'bun', args: ['acp', 'two words'], env: { CONTRACT_LOCAL: '1' } });
    same(added.providerId, 'contract-local', 'the id the name turns into');
    const summary = added.loaded.find((entry) => entry.id === 'contract-local');
    check(summary !== undefined, 'the new provider is not listed');
    same([summary.protocol, summary.source, summary.available, summary.login], ['acp', 'user', true, false], 'the new provider');
    check(heard.events.some((event) => (event.payload as RpcEvents['providers.updated']).loaded.some((entry) => entry.id === 'contract-local')), 'no providers.updated carried the new provider');
    const account = (await env.call('accounts.list', {})).find((entry) => entry.providerId === 'contract-local');
    check(account !== undefined && account.isolationDir === null && account.status === 'ok', 'the new provider has no default account on its own configuration');

    const add = (patch: Record<string, unknown>) => env.call('providers.addLocal', { name: 'Other', command: 'bun', args: [], env: {}, ...patch });
    same((await refusedWith(add({ name: 'Contract  local!' }), RpcErrorCode.InvalidParams, ['expected']))['field'], 'name', 'a name whose id is taken');
    const shipped = await refusedWith(add({ name: 'Echo' }), RpcErrorCode.InvalidParams, ['expected']);
    same([shipped['field'], shipped['providerId']], ['name', 'echo'], 'a shipped id');
    same((await refusedWith(add({ command: 'dir/agent' }), RpcErrorCode.InvalidParams))['field'], 'command', 'a relative path');
    same((await refusedWith(add({ args: [''] }), RpcErrorCode.InvalidParams))['field'], 'args[0]', 'an empty argument');
    same((await refusedWith(add({ env: { 'NOT-A-NAME': 'x' } }), RpcErrorCode.InvalidParams))['field'], 'env.NOT-A-NAME', 'a bad variable name');
    same((await refusedWith(add({ env: JSON.parse('{"__proto__":"x"}') }), RpcErrorCode.InvalidParams))['field'], 'env.__proto__', 'a variable a plain object drops');

    same((await refusedWith(env.call('providers.removeLocal', { providerId: 'echo' }), RpcErrorCode.Refused))['field'], 'providerId', 'removing a shipped provider');
    await refusedWith(env.call('providers.removeLocal', { providerId: 'contract-missing' }), RpcErrorCode.NotFound);
    const removed = await env.call('providers.removeLocal', { providerId: 'contract-local' });
    check(!removed.loaded.some((entry) => entry.id === 'contract-local'), 'the removed provider is still listed');
    check(!(heard.events.at(-1)!.payload as RpcEvents['providers.updated']).loaded.some((entry) => entry.id === 'contract-local'), 'the last providers.updated still lists it');
    heard.stop();
  },
  'agents.runtime.configure keeps the route it saved, refuses a stale revision and follows the profile': async (env) => {
    const setup = await echo(env);
    check(setup.levels.length >= 2, 'the echo model offers fewer than two effort levels');
    const [low, high] = [setup.levels[0]!, setup.levels.at(-1)!];
    const selection = { providerId: setup.provider.id, accountId: setup.account.id, model: setup.model, effort: null, permissionMode: 'default' as const };
    const agent = await env.call('agents.profile.save', { value: { name: 'Contract', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
    const config = await env.call('agents.runtime.get', { agentId: agent.id });
    const saved = await env.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: { ...config, defaultRoute: { ...config.defaultRoute, effort: high } } });
    same(saved.selection.effort, high, 'saved effort');
    check(saved.revision !== agent.revision, 'a saved route kept the old revision');
    same((await env.call('agents.runtime.get', { agentId: agent.id })).defaultRoute.effort, high, 'effort read back');
    let stale = false;
    try { await env.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: { ...config, defaultRoute: { ...config.defaultRoute, effort: low } } }); } catch { stale = true; }
    check(stale, 'a save on a stale revision was accepted');
    const blank = { ...config, defaultRoute: { ...config.defaultRoute, effort: high }, allowedRoutes: config.allowedRoutes.map(route => ({ ...route, name: '  ' })) };
    await refusedWith(env.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: saved.revision, config: blank }), RpcErrorCode.InvalidParams);
    same((await env.call('agents.runtime.get', { agentId: agent.id })).allowedRoutes.map(route => route.name), config.allowedRoutes.map(route => route.name), 'route names after a blank one');
    same((await env.call('agents.runtime.get', { agentId: agent.id })).defaultRoute.effort, high, 'effort after a stale save');
    // The profile owns the route: a save of the profile is what the runtime reads next.
    await env.call('agents.profile.save', { id: agent.id, expectedRevision: saved.revision, value: { ...saved, selection: { ...saved.selection, effort: low } } });
    same((await env.call('agents.runtime.get', { agentId: agent.id })).defaultRoute.effort, low, 'effort after a profile save');
  },
  'agents.avatar.set dresses a mochi from its thread at once in a picture this machine holds, and refuses one it does not': async (env) => {
    const setup = await echo(env);
    const selection = { providerId: setup.provider.id, accountId: setup.account.id, model: setup.model, effort: null, permissionMode: 'default' as const };
    const agent = await env.call('agents.profile.save', { value: { name: 'Dressed', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
    const { threadId } = await env.call('agents.open', { agentId: agent.id });
    const { avatar } = await env.call('agents.picture.put', { dataUrl: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=' });
    const dressed = await env.call('agents.avatar.set', { threadId, avatar });
    same([dressed.id, dressed.avatar], [agent.id, avatar], 'the mochi wears the picture');
    same((await env.call('agents.snapshot', {})).profiles.find(entry => entry.id === agent.id)?.avatar, avatar, 'the picture read back');
    same((await refusedWith(env.call('agents.avatar.set', { threadId, avatar: 'img:0123456789abcdef' }), RpcErrorCode.Refused))['field'], 'avatar', 'a picture this machine never stored');
    same((await env.call('agents.avatar.set', { threadId, avatar: '' })).avatar, '', 'back to the robot');
  },
  'agents.session.new starts an idle mochi over at once, marks who asked with the note, and refuses a note over the limit': async (env) => {
    const setup = await echo(env);
    const selection = { providerId: setup.provider.id, accountId: setup.account.id, model: setup.model, effort: null, permissionMode: 'default' as const };
    // Paused, it holds its introduction: an active mochi first streams it back through echo, 7 KB in
    // 5 ms steps, which outran the wait on a loaded macOS runner.
    const agent = await env.call('agents.profile.save', { value: { name: 'Fresh', domain: '', instructions: '', avatar: '', selection, status: 'paused' } });
    const { threadId } = await env.call('agents.open', { agentId: agent.id });
    same((await summary(env, threadId)).status, 'idle', 'the mochi thread runs no turn');
    await refusedWith(env.call('agents.session.new', { agentId: agent.id, note: 'x'.repeat(4001) }), RpcErrorCode.InvalidParams);
    same(await env.call('agents.session.new', { agentId: agent.id, note: 'Next: the changelog.' }), { agentId: agent.id, threadId, when: 'done' }, 'an idle thread starts over at once');
    const marks = (await env.call('threads.get', { threadId })).messages.flatMap(message => message.parts.flatMap(part => part.type === 'text' && part.newConversation ? [part.newConversation] : []));
    same(marks, [{ by: 'user', note: 'Next: the changelog.' }], 'the owner asked, with the note');
  },
  'opening snapshots restore questions, replace subscriptions and omit a proven quiet tail': async env => {
    const { setup, threadId, questionId } = await asked(env);
    const previous = await thread(env, setup, 'previous');
    await env.call('threads.subscribe', { threadId: previous.id });
    const rejected = await refusedWith(env.call('threads.get', { threadId, sync: { from: 'anchor', hash: 'invalid' }, open: { previous: previous.id, markRead: true } }), RpcErrorCode.InvalidParams, ['field', 'expected']);
    same(rejected.field, 'sync.hash', 'invalid proof field');
    const retained = record(env, ['message.started']);
    try {
      await env.call('turns.start', { threadId: previous.id, prompt: 'subscription survived the refusal' });
      await until('the previous turn to finish', async () => (await summary(env, previous.id)).status === 'idle');
      check(retained.events.some(event => (event.payload as { threadId: string }).threadId === previous.id), 'a refused snapshot removed the previous subscription');
    } finally { retained.stop(); }
    const opened = await env.call('threads.get', { threadId, sync: true, open: { previous: previous.id, markRead: true } });
    check(opened.opened?.questions?.some(question => question.id === questionId) === true, 'opening lost its pending question');
    check(!opened.unread && opened.messagesSync !== undefined, 'opening omitted its read receipt or resume proof');
    const quiet = await env.call('threads.get', { threadId, after: opened.messagesSync.from, sync: opened.messagesSync });
    same(quiet.messages, [], 'unchanged message bytes');
    check(quiet.messagesUnchanged === true, 'the quiet tail was not reusable');
    const events = record(env, ['message.started']);
    try {
      await env.call('turns.start', { threadId: previous.id, prompt: 'unsubscribed content' });
      await until('the previous turn to finish', async () => (await summary(env, previous.id)).status === 'idle');
      check(!events.events.some(event => (event.payload as { threadId: string }).threadId === previous.id), 'the previous subscription remained active');
    } finally { events.stop(); }
  },
  'deferred attachment metadata downloads the original bytes and rejects a different conversation': async env => {
    const setup = await echo(env), created = await thread(env, setup);
    const data = btoa('attachment bytes preserved');
    await env.call('threads.get', { threadId: created.id, compactFiles: true, open: {} });
    const live: RpcEvents['message.started'][] = [];
    const off = env.on('message.started', message => live.push(message));
    try {
      await env.call('turns.start', { threadId: created.id, prompt: 'read the file', attachments: [{ kind: 'file', name: 'fixture.txt', mimeType: 'text/plain', data }] });
      await until('the attachment turn to finish', async () => (await summary(env, created.id)).status === 'idle');
    } finally { off(); }
    const liveFile = live.flatMap(message => message.parts).find(part => part.type === 'file');
    check(liveFile?.dataDeferred === true && liveFile.data === '' && liveFile.bytes === atob(data).length, 'the live file included its bytes or lost its metadata');
    const compact = await env.call('threads.get', { threadId: created.id, compactFiles: true, sync: true });
    const message = compact.messages.find(message => message.parts.some(part => part.type === 'file'));
    check(message !== undefined, 'the attachment disappeared');
    const partIndex = message.parts.findIndex(part => part.type === 'file');
    const part = message.parts[partIndex];
    check(part?.type === 'file' && part.dataDeferred === true && part.data === '' && part.bytes === atob(data).length, 'the file was transferred before being requested');
    same((await env.call('messages.attachment', { threadId: created.id, messageId: message.id, partIndex })).data, data, 'downloaded attachment bytes');
    const ticket = await env.call('messages.attachment', { threadId: created.id, messageId: message.id, partIndex, ticket: true });
    check(typeof ticket.url === 'string' && ticket.url.length > 0, 'the ticketed original did not return a URL');
    same([ticket.data, ticket.mimeType, ticket.bytes], ['', 'text/plain', atob(data).length], 'ticketed attachment metadata');
    const other = await thread(env, setup);
    await refusedWith(env.call('messages.attachment', { threadId: other.id, messageId: message.id, partIndex }), RpcErrorCode.NotFound, ['messageId']);
    await refusedWith(env.call('messages.attachment', { threadId: created.id, messageId: message.id, partIndex: -1 }), RpcErrorCode.InvalidParams, ['field']);
    const full = await env.call('threads.get', { threadId: created.id, after: compact.messagesSync?.from, sync: compact.messagesSync });
    check(full.messagesUnchanged !== true, 'a compact proof incorrectly certified a full attachment response');
    const journal = await env.call('threads.get', { threadId: created.id });
    check(journal.messages.some(message => message.parts.some(part => part.type === 'file' && part.data === data && !part.dataDeferred)), 'snapshot compaction changed the journal');
  },
  'a deferred picture of a light page keeps the size its header gives': async env => {
    const setup = await echo(env), created = await thread(env, setup);
    // A PNG header for 640 by 360, padded past the 8 KiB a light page keeps inline: the size comes from the header alone.
    const header = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 2, 0x80, 0, 0, 1, 0x68, 8, 2, 0, 0, 0];
    const data = btoa(String.fromCharCode(...header, ...new Array(9000).fill(0)));
    await env.call('threads.get', { threadId: created.id, compactImages: true, open: {} });
    const live: RpcEvents['message.started'][] = [];
    const off = env.on('message.started', message => live.push(message));
    try {
      await env.call('turns.start', { threadId: created.id, prompt: 'see', attachments: [{ kind: 'image', name: 'shot.png', mimeType: 'image/png', data }] });
      await until('the picture turn to finish', async () => (await summary(env, created.id)).status === 'idle');
    } finally { off(); }
    const liveImage = live.flatMap(message => message.parts).find(part => part.type === 'image');
    check(liveImage?.dataDeferred === true && liveImage.data === '' && liveImage.width === 640 && liveImage.height === 360, 'the live picture included its bytes or lost its dimensions');
    const light = await env.call('threads.get', { threadId: created.id, compactImages: true });
    const message = light.messages.find(message => message.parts.some(part => part.type === 'image'));
    const part = message?.parts.find(part => part.type === 'image');
    check(part?.type === 'image', 'the picture disappeared');
    same({ data: part.data, deferred: part.dataDeferred, width: part.width, height: part.height }, { data: '', deferred: true, width: 640, height: 360 }, 'the deferred picture');
  },
  'activity uploads are validated before mutation and accompany only the first iteration': async env => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    const image = { kind: 'image' as const, mimeType: 'image/png' as const, data: 'aW1hZ2U=', name: 'reference.png' };
    const file = { kind: 'file' as const, mimeType: 'text/plain', data: 'bm90ZXM=', name: 'notes.txt' };
    const loop = { prompt: 'Check the reference', intervalMs: 0, maxIterations: 2 };
    await refusedWith(env.call('threads.activity.set', { threadId, loop, attachments: [{ ...image, data: 'invalid' }] }), RpcErrorCode.Refused);
    await refusedWith(env.call('threads.activity.set', { threadId, loop, goal: { objective: 'Ambiguous target' }, attachments: [image] }), RpcErrorCode.InvalidParams);
    await refusedWith(env.call('threads.activity.set', { threadId, attachments: [image] }), RpcErrorCode.InvalidParams);
    const before = await env.call('threads.get', { threadId });
    same(before.activity?.loop ?? null, null, 'loop after refused uploads');
    same(before.activity?.goal ?? null, null, 'goal after refused uploads');
    same(before.messages, [], 'messages after refused uploads');
    await env.call('threads.activity.set', { threadId, loop, attachments: [image, file] });
    await until('loop completion', async () => (await env.call('threads.get', { threadId })).activity?.loop?.status === 'complete');
    const messages = (await env.call('threads.get', { threadId })).messages.filter(message => message.role === 'user');
    same(messages.length, 2, 'iteration count');
    same(messages[0]!.parts.filter(part => part.type === 'image'), [{ type: 'image', mimeType: image.mimeType, data: image.data, alt: image.name }], 'initial image');
    same(messages[0]!.parts.filter(part => part.type === 'file'), [{ type: 'file', mimeType: file.mimeType, data: file.data, name: file.name }], 'initial file');
    same(messages[1]!.parts.filter(part => part.type === 'image' || part.type === 'file'), [], 'uploads on the next iteration');
  },
  'drafts.media reports no formats for echo and rejects missing or mismatched accounts': async env => {
    const setup = await echo(env);
    const params = { providerId: setup.provider.id, accountId: setup.account.id, model: setup.model };
    same(await env.call('drafts.media', params), {}, 'echo media formats');
    await refusedWith(env.call('drafts.media', { ...params, accountId: 'missing-draft-account' }), RpcErrorCode.NotFound);
    const { account } = await unavailable(env);
    await refusedWith(env.call('drafts.media', { ...params, accountId: account.id }), RpcErrorCode.InvalidParams);
  },
  'drafts.images answers from the draft provider and refuses a missing account or one of another provider': async env => {
    const setup = await echo(env);
    const params = { projectId: setup.projectId, providerId: setup.provider.id, accountId: setup.account.id, model: setup.model };
    same(await env.call('drafts.images', params), { supported: setup.provider.capabilities.images }, 'the echo draft answer');
    await refusedWith(env.call('drafts.images', { ...params, accountId: 'missing-draft-account' }), RpcErrorCode.NotFound, ['accountId']);
    const { account } = await unavailable(env);
    const data = await refusedWith(env.call('drafts.images', { ...params, accountId: account.id }), RpcErrorCode.InvalidParams, ['field', 'expected']);
    same(data, { field: 'accountId', expected: setup.provider.id }, 'the refused account');
  },
  'drafts.expect takes the project whose next worktree is on screen': async env => {
    const { projectId } = await echo(env);
    same(await env.call('drafts.expect', { projectId }), { ok: true }, 'the answer');
  },
  'threads.archived lists the archived conversations alone, of one project or of all': async env => {
    const setup = await echo(env);
    const living = await thread(env, setup, 'living');
    const archived = await thread(env, setup, 'archived');
    await env.call('threads.archive', { threadId: archived.id });
    same((await env.call('threads.archived', { projectId: setup.projectId })).map(row => row.id), [archived.id], 'the archive of the project');
    const all = (await env.call('threads.archived', {})).map(row => row.id);
    if (!all.includes(archived.id) || all.includes(living.id)) throw new Error('the whole archive misses the archived conversation, or has a living one');
  },
  'banked resets require confirmation and reject missing or unsupported accounts': async env => {
    const account = (await env.call('accounts.list', {})).find(account => account.providerId === 'echo')!;
    const invalid = await refusedWith(env.call('quotas.reset', { accountId: account.id, confirmed: false } as unknown as RpcParams<'quotas.reset'>), RpcErrorCode.InvalidParams, ['field', 'expected']);
    same(invalid.field, 'confirmed', 'the confirmation field');
    same(invalid.expected, true, 'the expected confirmation');
    await refusedWith(env.call('quotas.reset', { accountId: account.id, confirmed: true }), RpcErrorCode.Refused);
    await refusedWith(env.call('quotas.reset', { accountId: 'missing-reset-account', confirmed: true }), RpcErrorCode.NotFound, ['accountId']);
  },
  'a live permission change releases pending approvals without answering business questions': async env => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    await env.call('threads.subscribe', { threadId: created.id });
    const turn = await env.call('turns.start', { threadId: created.id, prompt: '[permission] [question]' });
    await until('pending permission', async () => (await env.call('permissions.list', { threadId: created.id })).length === 1);
    await env.call('threads.update', { threadId: created.id, permissionMode: 'yolo' });
    await until('business question after approval', async () => (await env.call('questions.list', { threadId: created.id })).length === 1);
    const current = await env.call('threads.get', { threadId: created.id });
    same(current.turns.length, 1, 'visible turn count');
    same(current.messages.filter(message => message.role === 'user').length, 1, 'user message count');
    same(await env.call('permissions.list', { threadId: created.id }), [], 'pending approvals');
    const part = current.messages.flatMap(message => message.parts).find(part => part.type === 'permission');
    check(part?.type === 'permission' && part.decision === 'allow', 'the pending approval was allowed');
    const question = (await env.call('questions.list', { threadId: created.id }))[0]!;
    await env.call('threads.update', { threadId: created.id, permissionMode: 'default' });
    same((await env.call('questions.list', { threadId: created.id }))[0]?.id, question.id, 'business question preserved');
    await env.call('questions.answer', { threadId: created.id, questionId: question.id, optionIds: [question.options[0]!.id] });
    await until('turn finish', async () => (await env.call('threads.get', { threadId: created.id })).turns.find(entry => entry.id === turn.id)?.status === 'done');
  },
  'the agent browser refuses bad input and shows its tabs only to subscribed viewers': async env => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    const threadId = created.id;
    // Nothing here starts a browser: every call is refused or answered before one would.
    await refusedWith(env.call('browser.remoteStatus', { threadId }), RpcErrorCode.Refused);
    await env.call('threads.subscribe', { threadId });
    const status = await env.call('browser.remoteStatus', { threadId });
    same([status.live, status.tabs, typeof status.available], [false, [], 'boolean'], 'a conversation with no agent browser');
    await refusedWith(env.call('browser.command', { threadId, action: { kind: 'open', url: 'file:///private' } }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.command', { threadId, tabId: 'main', action: { kind: 'snapshot' } }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remoteFrame', { threadId, maxWidth: 99 }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remoteFrame', { threadId }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remoteStream', { threadId, maxWidth: 99 }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remoteStream', { threadId }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remoteInput', { threadId, frameId: 'none', input: { kind: 'key', key: 'Enter' } }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remotePasskeyCancel', { threadId, requestId: 'not-a-request' }), RpcErrorCode.Refused);
    await refusedWith(env.call('browser.remotePasskeyCancel', { threadId, requestId: 'pk-0123456789ab' }), RpcErrorCode.Refused);
  },
  'the virtual desktop refuses bad input before starting anything and has nothing to stop': async env => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    // Nothing here starts a desktop: every call is refused or answered before one would.
    const status = await env.call('desktop.status', { threadId });
    same([status.session, typeof status.support.available], [null, 'boolean'], 'a conversation with no desktop');
    await refusedWith(env.call('desktop.start', { threadId, width: 10 }), RpcErrorCode.InvalidParams);
    await refusedWith(env.call('desktop.run', { threadId, command: [], cwd: setup.projectPath }), RpcErrorCode.InvalidParams);
    await refusedWith(env.call('desktop.run', { threadId, command: ['true'], cwd: 'relative' }), RpcErrorCode.InvalidParams);
    same(await env.call('desktop.stop', { threadId }), { stopped: false }, 'a stop with no desktop');
    // Codex Computer Use is off by default: agent-desktop is the backend and the broker is refused.
    same([status.backend, status.computerUse], ['agent-desktop', undefined], 'the backend with Codex Computer Use off');
    await refusedWith(env.call('desktop.computerUse', { threadId, tool: 'list_apps', arguments: [] as never }), RpcErrorCode.InvalidParams);
    await refusedWith(env.call('desktop.computerUse', { threadId, tool: 'list_apps', arguments: {} }), RpcErrorCode.Refused);
    // The Dexter pointer: off by default, its key only ever answered as saved or not.
    same(status.pointer, undefined, 'the Dexter pointer off');
    await refusedWith(env.call('desktop.point', { threadId, instruction: '' }), RpcErrorCode.InvalidParams);
    await refusedWith(env.call('desktop.point', { threadId, instruction: 'Click OK', timeoutSeconds: 0 }), RpcErrorCode.InvalidParams);
    await refusedWith(env.call('desktop.point', { threadId, instruction: 'Click OK' }), RpcErrorCode.Refused);
    same(await env.call('desktop.pointerKey', {}), { keySaved: false }, 'no Dexter key saved');
    await refusedWith(env.call('desktop.pointerKey', { key: 'has a space' }), RpcErrorCode.InvalidParams);
    same(await env.call('desktop.pointerKey', { key: 'contract-test-key' }), { keySaved: true }, 'a Dexter key saved');
    await env.call('settings.set', { dexterPointer: true });
    try {
      const on = await env.call('desktop.status', { threadId });
      same([on.pointer?.available, on.pointer?.keySaved, JSON.stringify(on).includes('contract-test-key')], [false, true, false], 'the Dexter pointer on with no server address');
      await refusedWith(env.call('desktop.point', { threadId, instruction: 'Click OK' }), RpcErrorCode.Refused);
    } finally {
      await env.call('settings.set', { dexterPointer: false });
      same(await env.call('desktop.pointerKey', { key: null }), { keySaved: false }, 'the Dexter key removed');
    }
    // An archived conversation gets no agent-desktop: refused before any download.
    await env.call('threads.archive', { threadId, archived: true });
    await refusedWith(env.call('desktop.tool', { threadId }), RpcErrorCode.Refused);
  },
  'YOLO keeps permission requests out of the core and fake conversation': async env => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    await env.call('threads.update', { threadId: created.id, permissionMode: 'yolo' });
    await env.call('threads.subscribe', { threadId: created.id });
    const seen = record(env, ['permission.requested']);
    try {
      const turn = await env.call('turns.start', { threadId: created.id, prompt: '[permission]' });
      await until('YOLO turn to finish', async () => {
        const current = await env.call('threads.get', { threadId: created.id });
        return current.turns.find(entry => entry.id === turn.id)?.status === 'done';
      });
      same(seen.events, [], 'permission events');
      const current = await env.call('threads.get', { threadId: created.id });
      same(current.permissionMode, 'yolo', 'persisted mode');
      same(current.messages.flatMap(message => message.parts).filter(part => part.type === 'permission'), [], 'permission cards');
      await env.call('threads.update', { threadId: created.id, permissionMode: 'default' });
      same((await summary(env, created.id)).permissionMode, 'default', 'restored mode');
    } finally { seen.stop(); }
  },
  'server status is readable by the owner and a stale update cannot install': async env => {
    const status = await env.call('core.updateStatus', {});
    check(typeof status.currentVersion === 'string' && status.currentVersion.length > 0, 'server status includes the installed version');
    check(status.version === null || typeof status.version === 'string', 'server update version is nullable');
    await refusedWith(env.call('core.updateInstall', { version: '0.0.0-stale' }), RpcErrorCode.Refused);
    const cancelled = await env.call('core.updateCancel', {});
    same(cancelled.currentVersion, status.currentVersion, 'cancellation preserves the running version');
  },
  'a server never moves to Nightly without the owner\'s confirmation': async env => {
    const before = await env.call('core.updateStatus', {});
    same((await refusedWith(env.call('core.updateChannel', { channel: 'nightly' }), RpcErrorCode.InvalidParams))['field'], 'consent', 'the missing field');
    same((await refusedWith(env.call('core.updateChannel', { channel: 'nightly', consent: false }), RpcErrorCode.InvalidParams))['field'], 'consent', 'a refused confirmation');
    same((await env.call('core.updateStatus', {})).channel, before.channel, 'the channel after both refusals');
  },
  'questions.skip removes only its own pending card without another turn': async (env) => {
    const { setup, threadId, questionId } = await asked(env);
    const other = await thread(env, setup, 'other');
    const data = await refusedWith(env.call('questions.skip', { threadId: other.id, questionId }), RpcErrorCode.Refused, ['expected']);
    same(data.expected, threadId, 'expected thread');
    await stillPending(env, threadId, questionId);
    const before = await env.call('threads.get', { threadId });
    await env.call('questions.skip', { threadId, questionId });
    same(await env.call('questions.list', { threadId }), [], 'pending after skip');
    const after = await env.call('threads.get', { threadId });
    same(after.turns, before.turns, 'turns after skip');
    same(after.messages.filter(message => message.role === 'user'), before.messages.filter(message => message.role === 'user'), 'user messages after skip');
    await refusedWith(env.call('questions.skip', { threadId, questionId }), RpcErrorCode.NotFound);
  },
  'questions.answer refuses an answer sent for another thread': async (env) => {
    const { setup, threadId, questionId } = await asked(env);
    const other = await thread(env, setup, 'other');
    const data = await refusedWith(env.call('questions.answer', { threadId: other.id, questionId, optionIds: ['1'] }), RpcErrorCode.Refused, ['expected']);
    same(data.expected, threadId, 'expected thread');
    await stillPending(env, threadId, questionId);
  },
  'questions.answer refuses an option the question does not offer': async (env) => {
    const { threadId, questionId } = await asked(env);
    const data = await refusedWith(env.call('questions.answer', { threadId, questionId, optionIds: ['9'] }), RpcErrorCode.Refused, ['unknown', 'expected']);
    same(data.unknown, ['9'], 'unknown options');
    same(data.expected, ['1', '2'], 'offered options');
    await stillPending(env, threadId, questionId);
  },
  'questions.answer refuses two options on a single-choice question': async (env) => {
    const { threadId, questionId } = await asked(env);
    await refusedWith(env.call('questions.answer', { threadId, questionId, optionIds: ['1', '2'] }), RpcErrorCode.Refused);
    await stillPending(env, threadId, questionId);
  },
  'questions.answer refuses an empty answer': async (env) => {
    const { threadId, questionId } = await asked(env);
    await refusedWith(env.call('questions.answer', { threadId, questionId, optionIds: [] }), RpcErrorCode.Refused);
    await stillPending(env, threadId, questionId);
  },
  'questions.answer refuses a malformed file and takes a file alone as the answer': async (env) => {
    const { threadId, questionId } = await asked(env);
    const shot = { kind: 'image' as const, mimeType: 'image/png' as const, data: 'aGVsbG8=', name: 'shot.png' };
    await refusedWith(env.call('questions.answer', { threadId, questionId, optionIds: [], attachments: [{ ...shot, data: 'not base64!' }] }), RpcErrorCode.Refused);
    await stillPending(env, threadId, questionId);
    await env.call('questions.answer', { threadId, questionId, optionIds: [], attachments: [shot] });
    const pending = await env.call('questions.list', { threadId });
    check(!pending.some((request) => request.id === questionId), 'a question answered with a file is still pending');
  },
  'questions.answer takes a valid answer and the question goes': async (env) => {
    const { threadId, questionId } = await asked(env);
    await env.call('questions.answer', { threadId, questionId, optionIds: ['2'] });
    const pending = await env.call('questions.list', { threadId });
    check(!pending.some((request) => request.id === questionId), 'an answered question is still pending');
  },
  'artifacts.prove publishes a recorded command line and rejects invented output': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await finishedTurn(env, threadId, '[tool-stream]');
    const { messages } = await env.call('threads.get', { threadId });
    const message = messages.find(entry => entry.parts.some(part => part.type === 'tool'));
    check(message !== undefined, 'the command is missing');
    const source = { threadId, messageId: message.id, unchecked: 'Windows remains unchecked.' };
    same((await refusedWith(env.call('artifacts.prove', { ...source, line: 'invented' }), RpcErrorCode.InvalidParams, ['field'])).field, 'line', 'invalid output field');
    same((await refusedWith(env.call('artifacts.prove', { ...source, line: 'streamed', path: '' }), RpcErrorCode.InvalidParams, ['field'])).field, 'path', 'invalid capture field');
    const proof = await env.call('artifacts.prove', { ...source, line: 'streamed' });
    check(proof.parts.some(entry => entry.type === 'text' && entry.proof === true && entry.text.includes('streamed') && entry.text.includes(source.unchecked)), 'the proof omitted its line or remaining scope');
    check((await env.call('threads.get', { threadId })).messages.some(entry => entry.id === proof.id), 'the proof was not stored');
  },
  'artifacts.prove without a message cites the newest command output holding the line': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await finishedTurn(env, threadId, '[tool-stream]');
    await finishedTurn(env, threadId, '[tool-stream]');
    const { messages } = await env.call('threads.get', { threadId });
    const commands = messages.filter(entry => entry.parts.some(part => part.type === 'tool'));
    same(commands.length, 2, 'messages holding a command');
    const proof = await env.call('artifacts.prove', { threadId, line: '  streamed ', unchecked: 'Windows remains unchecked.' });
    const part = proof.parts.find(entry => entry.type === 'text' && entry.proof === true);
    same(part?.type === 'text' ? part.proofSource?.messageId : undefined, commands[1]!.id, 'the cited message');
    check(part?.type === 'text' && part.text.includes('echo streamed\nstreamed\n'), 'the proof omitted its command or trimmed line');
    const missing = await env.call('artifacts.prove', { threadId, line: 'invented', unchecked: 'Windows.' }).then(() => null, (error: unknown) => error);
    check(missing instanceof Error && missing.message.includes('no tool output of this thread has the line "invented"'), `the refusal does not say what was searched: ${String(missing)}`);
    same([failure(missing).code, failure(missing).data.field], [RpcErrorCode.InvalidParams, 'line'], 'the refusal');
  },
  'questions.ask refuses empty text, too many options and a non-boolean multiple': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await finishedTurn(env, threadId);
    same((await refusedWith(env.call('questions.ask', { threadId, text: '   ' }), RpcErrorCode.Refused, ['field'])).field, 'text', 'field');
    const thirteen = Array.from({ length: 13 }, (_, index) => `option ${index}`);
    same((await refusedWith(env.call('questions.ask', { threadId, text: 'Which?', options: thirteen }), RpcErrorCode.Refused, ['field'])).field, 'options', 'field');
    const multiple = 'yes' as unknown as boolean;
    same((await refusedWith(env.call('questions.ask', { threadId, text: 'Which?', options: ['a', 'b'], multiple }), RpcErrorCode.Refused, ['field'])).field, 'multiple', 'field');
  },
  'questions.ask makes a one-option card single-choice and trims its labels': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await finishedTurn(env, threadId);
    const { questionId } = await env.call('questions.ask', { threadId, text: ' Sure? ', options: [' yes '], multiple: true });
    const request = (await env.call('questions.list', { threadId })).find((entry) => entry.id === questionId);
    check(request !== undefined, 'the card is not listed');
    same([request.text, request.multiple, request.allowText, request.options], ['Sure?', false, true, [{ id: '1', label: 'yes' }]], 'the card');
  },
  'questions.askAndWait has the answer, which is no message then': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    const turn = await env.call('turns.start', { threadId, prompt: '[question]' });
    const cards = async () => (await env.call('questions.list', { threadId })).filter((entry) => entry.async === true);
    await until('the echo question', async () => (await env.call('questions.list', { threadId })).length === 1);
    const ask = (timeoutMs: number) => env.call('questions.askAndWait', { threadId, text: 'Which one?', options: ['short', 'long'], timeoutMs });
    await refusedWith(ask(300_001), RpcErrorCode.Refused);
    same(await cards(), [], 'a card of a refused call');
    const late = await ask(0);
    same(late.state, 'waiting', 'a wait that ran out');
    await env.call('questions.skip', { threadId, questionId: late.questionId });
    const waited = ask(60_000);
    const [open] = await cards();
    check(open !== undefined, 'the card is not listed');
    same(open.pressing, true, 'a card that a command waits for');
    await env.call('questions.answer', { threadId, questionId: open.id, optionIds: ['2'], text: 'please' });
    same(await waited, { questionId: open.id, state: 'answered', text: 'long\nplease' }, 'the answer');
    const { turns, messages } = await env.call('threads.get', { threadId });
    same(turns.map((entry) => entry.id), [turn.id], 'turns after the answer');
    same(messages.filter((entry) => entry.role === 'user').length, 1, 'messages of the person');
  },
  'questions.withdraw closes a card of its own conversation, which says so': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    const other = await thread(env, setup);
    await finishedTurn(env, threadId);
    const { questionId } = await env.call('questions.ask', { threadId, text: 'Which one?', options: ['short', 'long'] });
    await refusedWith(env.call('questions.withdraw', { threadId: other.id, questionId }), RpcErrorCode.Refused, ['questionId']);
    same((await env.call('questions.list', { threadId })).length, 1, 'cards after the refusal');
    await env.call('questions.withdraw', { threadId, questionId });
    same(await env.call('questions.list', { threadId }), [], 'cards after the withdrawal');
    const { turns, messages } = await env.call('threads.get', { threadId });
    const part = messages.flatMap(entry => entry.parts).find(entry => entry.type === 'question' && entry.questionId === questionId);
    check(part?.type === 'question', 'the card is not in the conversation');
    same([part.answer, part.withdrawn], [null, true], 'the end of the card');
    same(turns.length, 1, 'turns after the withdrawal');
    await refusedWith(env.call('questions.withdraw', { threadId, questionId }), RpcErrorCode.Refused, ['questionId']);
  },
  'questions.ask refuses a thread with no turn yet': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await refusedWith(env.call('questions.ask', { threadId, text: 'Which?' }), RpcErrorCode.Refused);
  },
  'threads.create refuses an unknown provider': async (env) => {
    const setup = await echo(env);
    await refusedWith(env.call('threads.create', { projectId: setup.projectId, providerId: 'no-such-provider', accountId: setup.account.id }), RpcErrorCode.NotFound);
  },
  'threads.create refuses a model the provider does not list': async (env) => {
    const setup = await echo(env);
    const data = await refusedWith(env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: setup.account.id, model: 'no-such-model' }), RpcErrorCode.Refused, ['expected']);
    check(Array.isArray(data.expected) && data.expected.includes(setup.model), `the refusal names ${JSON.stringify(data.expected)}, not the listed models`);
  },
  'threads.create refuses an effort the model does not offer': async (env) => {
    const setup = await echo(env);
    const data = await refusedWith(env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: setup.account.id, model: setup.model, effort: 'no-such-effort' }), RpcErrorCode.Refused, ['expected']);
    same(data.expected, setup.levels, 'offered levels');
  },
  'threads.create refuses a working directory outside the project': async (env) => {
    const setup = await echo(env);
    const data = await refusedWith(env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: setup.account.id, cwd: `${setup.projectPath}-elsewhere` }), RpcErrorCode.Refused, ['cwd', 'projectPath']);
    same(data.projectPath, setup.projectPath, 'project path');
  },
  'threads.create refuses an account of another provider': async (env) => {
    const setup = await echo(env);
    const { account } = await unavailable(env);
    const data = await refusedWith(env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: account.id }), RpcErrorCode.Refused, ['accountId']);
    same(data.accountId, account.id, 'account');
  },
  'threads.create refuses a worktree in the drafts': async (env) => {
    const setup = await echo(env);
    const drafts = await env.call('projects.drafts', {});
    await refusedWith(env.call('threads.create', { projectId: drafts.id, providerId: setup.provider.id, accountId: setup.account.id, worktree: {} }), RpcErrorCode.Refused, ['projectId']);
  },
  'threads.create names an untitled thread and picks the default model': async (env) => {
    const setup = await echo(env);
    const created = await env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: setup.account.id, title: '' });
    same([created.title, created.model, created.effort, created.cwd], ['New thread', setup.model, null, setup.projectPath], 'the new thread');
  },
  'threads.previewAccountSwitch forecasts a fresh session and a saved session without mutating the thread': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    const second = await env.call('accounts.add', { providerId: setup.provider.id, label: 'Second', useDefaultLocation: false });
    const turn = await env.call('turns.start', { threadId: created.id, prompt: 'Remember this exchange' });
    await until('the first account has a session', async () => (await env.call('threads.get', { threadId: created.id })).turns.some(item => item.id === turn.id && item.status === 'done'));
    const preview = (accountId: string) => env.call('threads.previewAccountSwitch', { threadId: created.id, accountId });
    const before = await summary(env, created.id);
    check(before.sessionId !== null, 'the first account has a native session');
    same((await preview(second.id)).session, 'fresh', 'preview for unused account');
    same((await preview(setup.account.id)).session, 'unchanged', 'preview for current account');
    same(await summary(env, created.id), before, 'preview leaves the thread intact');
    await env.call('threads.update', { threadId: created.id, accountId: second.id });
    const missed = await env.call('turns.start', { threadId: created.id, prompt: 'An exchange on the second account' });
    await until('the second account finished its turn', async () => (await env.call('threads.get', { threadId: created.id })).turns.some(item => item.id === missed.id && item.status === 'done'));
    same((await preview(setup.account.id)).session, 'resume', 'preview for saved account');
    const restored = await env.call('threads.update', { threadId: created.id, accountId: setup.account.id, requireSavedSession: true });
    same(restored.sessionId, before.sessionId, 'switch restores the previewed session');
    const resumed = await env.call('turns.start', { threadId: created.id, prompt: 'Continue on the original account' });
    await until('the turn reports a resumed session', async () => (await env.call('threads.get', { threadId: created.id })).turns.find(item => item.id === resumed.id)?.switched?.handover?.session === 'resumed');
  },
  'threads.update keeps the title when the new one is empty': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup, 'named');
    const updated = await env.call('threads.update', { threadId: created.id, title: '' });
    same([updated.title, updated.titleSource], ['named', created.titleSource], 'the title');
  },
  'threads.update refuses an unlisted model and changes nothing': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    await refusedWith(env.call('threads.update', { threadId: created.id, model: 'no-such-model' }), RpcErrorCode.Refused, ['expected']);
    await refusedWith(env.call('threads.update', { threadId: created.id, effort: 'no-such-effort' }), RpcErrorCode.Refused, ['expected']);
    const after = await summary(env, created.id);
    same([after.model, after.effort], [created.model, created.effort], 'the selection');
  },
  'turns.start refuses a provider this machine cannot run': async (env) => {
    const setup = await echo(env);
    const { provider, account } = await unavailable(env);
    const created = await env.call('threads.create', { projectId: setup.projectId, providerId: provider.id, accountId: account.id });
    const data = await refusedWith(env.call('turns.start', { threadId: created.id, prompt: 'hello' }), RpcErrorCode.Unavailable, ['providerId']);
    same(data.providerId, provider.id, 'provider');
  },
  'settings.set refuses a value of the wrong kind and names the field': async (env) => {
    const cases: [Record<string, unknown>, string][] = [
      [{ agentMemoryBudgetPercent: 10.5 }, 'agentMemoryBudgetPercent'],
      [{ warmProcessMinutes: -1 }, 'warmProcessMinutes'],
      [{ agentCpuCapPercent: 150 }, 'agentCpuCapPercent'],
      [{ focusGuard: 'yes' }, 'focusGuard'],
      [{ publicUrl: 'http://example.com' }, 'publicUrl'],
      [{ browserOrigins: ['ftp://example.com'] }, 'browserOrigins'],
      [{ quotaOrder: 'codex' }, 'quotaOrder'],
      [{ quotaOrder: [''] }, 'quotaOrder'],
      [{ worktreeStorage: null }, 'worktreeStorage'],
      [{ worktreeStorage: { mode: 'unknown', directory: null } }, 'worktreeStorage'],
      [{ worktreeStorage: { mode: 'shared', directory: '' } }, 'worktreeStorage'],
      [{ worktreeStorage: { mode: 'shared', directory: '../relative' } }, 'worktreeStorage'],
      [{ worktreeStorage: { mode: 'shared', directory: 'C:relative' } }, 'worktreeStorage'],
      [{ worktreeStorage: { mode: 'shared', directory: '/bad\u0000path' } }, 'worktreeStorage'],
    ];
    for (const [patch, field] of cases) {
      const data = await refusedWith(env.call('settings.set', patch as RpcParams<'settings.set'>), RpcErrorCode.InvalidParams, ['field']);
      same(data.field, field, `the field of ${JSON.stringify(patch)}`);
    }
  },
  'settings.set persists both worktree storage modes and announces changes': async (env) => {
    const directory = await env.newFolder();
    let announced: unknown;
    const off = env.on('settings.updated', settings => { announced = settings.worktreeStorage; });
    try {
      const storage = { mode: 'shared' as const, directory };
      const saved = await env.call('settings.set', { worktreeStorage: storage });
      same(saved.worktreeStorage, storage, 'shared storage');
      same((await env.call('settings.get', {})).worktreeStorage, storage, 'persisted storage');
      same(announced, storage, 'announced storage');
      const project = { mode: 'project' as const, directory: null };
      same((await env.call('settings.set', { worktreeStorage: project })).worktreeStorage, project, 'project storage');
    } finally { off(); }
  },
  'settings.set shares subscription priority and allows restoring the default order': async (env) => {
    let announced: unknown;
    const off = env.on('settings.updated', (settings) => { announced = settings.quotaOrder; });
    try {
      const order = ['work-codex', 'personal-claude'];
      same((await env.call('settings.set', { quotaOrder: [...order, order[0]!] })).quotaOrder, order, 'saved priority');
      same((await env.call('settings.get', {})).quotaOrder, order, 'persistent priority');
      same(announced, order, 'priority event');
      same((await env.call('settings.set', { quotaOrder: [] })).quotaOrder, [], 'default order');
    } finally { off(); }
  },
  'settings.set stores a pasted address and browser origins as bare origins': async (env) => {
    const saved = await env.call('settings.set', { publicUrl: 'https://boite.example/', browserOrigins: ['https://app.example/path', 'https://app.example'] });
    same(saved.publicUrl, 'https://boite.example', 'the public address');
    same(saved.browserOrigins, ['https://app.example'], 'the browser origins');
  },
  'projects.add refuses a folder that does not exist': async (env) => {
    const path = env.missingFolder();
    await refusedWith(env.call('projects.add', { path }), RpcErrorCode.Refused, ['path']);
  },
  'a project whose folder was deleted reads missing and refuses a new thread or a turn': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    const listedBefore = (await env.call('projects.list', {})).find((entry) => entry.id === setup.projectId);
    check(listedBefore?.missing !== true, 'a folder that is there is not missing');
    const gitBefore = await env.call('projects.git', { projectId: setup.projectId });
    check(gitBefore.missing !== true, 'Git status found the registered folder missing');
    const updates = record(env, ['project.updated']);
    try {
      await env.removeFolder(setup.projectPath);
      const gitAfter = await env.call('projects.git', { projectId: setup.projectId });
      same([gitAfter.repository, gitAfter.missing], [false, true], 'Git status for the deleted folder');
      const listed = (await env.call('projects.list', {})).find((entry) => entry.id === setup.projectId);
      same(listed?.missing, true, 'the listed project');
      same(listed?.repository, false, 'a folder that is gone is no repository');
      const data = await refusedWith(thread(env, setup, 'after'), RpcErrorCode.Refused, ['projectId', 'path', 'expected']);
      same(data.path, setup.projectPath, 'the refusal names the folder');
      await refusedWith(env.call('turns.start', { threadId: created.id, prompt: 'hello' }), RpcErrorCode.Refused, ['cwd', 'expected']);
      await until('project.updated says missing', () => updates.events.some((event) => (event.payload as Project).id === setup.projectId && (event.payload as Project).missing === true));
      // What is left of it can still be put away: the project and its thread are removed.
      await env.call('projects.remove', { projectId: setup.projectId });
      check(!(await env.call('projects.list', {})).some((entry) => entry.id === setup.projectId), 'the project is still listed');
    } finally { updates.stop(); }
  },
  'a thread whose folder is gone is refused as cwd-gone, waits with folderGone and threads.recoverFolder puts it in another folder': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    const elsewhere = await env.call('projects.add', { path: await env.newFolder(), name: 'contract elsewhere' });
    same((await env.call('threads.recoverFolder', { threadId: created.id, action: 'check' })).folderGone ?? null, null, 'a folder that is there');
    await refusedWith(env.call('threads.recoverFolder', { threadId: created.id, action: 'nope' as never }), RpcErrorCode.Refused, ['field']);
    const present = await refusedWith(env.call('threads.recoverFolder', { threadId: created.id, action: 'worktree' }), RpcErrorCode.Refused, ['field']);
    same(present.field, 'threadId', 'recovering a folder that is there');

    await env.removeFolder(setup.projectPath);
    const gone = await refusedWith(env.call('turns.start', { threadId: created.id, prompt: 'hello' }), RpcErrorCode.Refused, ['cwd', 'reason', 'expected']);
    same([gone.reason, gone.cwd], ['cwd-gone', created.cwd], 'the missing folder refusal');
    same((await summary(env, created.id)).folderGone?.path, created.cwd, 'the waiting row');
    same((await env.call('threads.recoverFolder', { threadId: created.id, action: 'check' })).folderGone?.path, created.cwd, 'checking a folder still gone');
    const noProject = await refusedWith(env.call('threads.recoverFolder', { threadId: created.id, action: 'folder' }), RpcErrorCode.Refused, ['field']);
    same(noProject.field, 'projectId', 'another folder named no project');
    const noRepository = await refusedWith(env.call('threads.recoverFolder', { threadId: created.id, action: 'worktree' }), RpcErrorCode.Refused, ['field']);
    same(noRepository.field, 'projectId', 'a worktree of a project whose folder is gone');

    const moved = await env.call('threads.recoverFolder', { threadId: created.id, action: 'folder', projectId: elsewhere.id });
    same([moved.projectId, moved.cwd, moved.folderGone ?? null], [elsewhere.id, elsewhere.path, null], 'the recovered row');
    same((await summary(env, created.id)).folderGone ?? null, null, 'the listed row once recovered');
  },
  'projects.add answers the same project for the same folder': async (env) => {
    const added = record(env, ['project.added']);
    const path = await env.newFolder();
    const first = await env.call('projects.add', { path });
    const again = await env.call('projects.add', { path });
    const spelt = env.otherCase(first.path);
    const third = spelt === null ? again : await env.call('projects.add', { path: spelt });
    // A positive sentinel: once this one is announced, any second announcement of the first came before it.
    const sentinel = await env.call('projects.add', { path: await env.newFolder() });
    await until('the sentinel project', () => added.events.some((event) => (event.payload as { id: string }).id === sentinel.id));
    added.stop();
    same([again.id, third.id], [first.id, first.id], 'the ids');
    same(added.events.filter((event) => (event.payload as { id: string }).id === first.id).length, 1, 'project.added for the folder');
  },
  'projects.rename trims and broadcasts the display name, retaining the folder and archive': async (env) => {
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'before' });
    await env.call('projects.archive', { projectId: project.id });
    const updates = record(env, ['project.updated']);
    try {
      const renamed = await env.call('projects.rename', { projectId: project.id, name: '  My project  ' });
      same([renamed.name, renamed.path, renamed.createdAt, renamed.archived], ['My project', project.path, project.createdAt, true], 'renamed project');
      await until('the renamed project', () => updates.events.some(event => (event.payload as Project).name === 'My project'));
      const again = await env.call('projects.add', { path: project.path });
      same([again.id, again.name], [project.id, 'My project'], 'reopening the same folder');
      const listed = (await env.call('projects.list', {})).find(p => p.id === project.id);
      same(listed?.name, 'My project', 'the listed name');
      const longest = 'x'.repeat(PROJECT_NAME_MAX);
      same((await env.call('projects.rename', { projectId: project.id, name: `  ${longest}  ` })).name, longest, 'the maximum trimmed name');
    } finally { updates.stop(); }
  },
  'projects.rename refuses invalid names, missing projects and the system drafts project': async (env) => {
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'before' });
    for (const name of ['  ', 42 as unknown as string, 'x'.repeat(PROJECT_NAME_MAX + 1)]) {
      const data = await refusedWith(env.call('projects.rename', { projectId: project.id, name }), RpcErrorCode.Refused, ['field', 'expected']);
      same(data.field, 'name', 'the refused field');
    }
    const drafts = await env.call('projects.drafts', {});
    await refusedWith(env.call('projects.rename', { projectId: drafts.id, name: 'other' }), RpcErrorCode.Refused, ['field']);
    await refusedWith(env.call('projects.rename', { projectId: 'prj_missing', name: 'other' }), RpcErrorCode.NotFound);
    same((await env.call('projects.list', {})).find(p => p.id === project.id)?.name, 'before', 'the name after refusal');
  },
  'projects.refreshIcon answers the project, and projects.icon refuses one with no image by field': async (env) => {
    const project = await env.call('projects.add', { path: await env.newFolder() });
    const refreshed = await env.call('projects.refreshIcon', { projectId: project.id });
    same([refreshed.id, refreshed.icon], [project.id, undefined], 'an empty folder, refreshed');
    const data = await refusedWith(env.call('projects.icon', { projectId: project.id }), RpcErrorCode.Refused, ['field']);
    same(data['field'], 'projectId', 'the refused field');
    await refusedWith(env.call('projects.refreshIcon', { projectId: 'prj_missing' }), RpcErrorCode.NotFound);
  },
  'accounts.add names an unlabelled account and reads its session': async (env) => {
    const setup = await echo(env);
    const account = await env.call('accounts.add', { providerId: setup.provider.id, label: '', useDefaultLocation: true });
    same([account.label, account.status, account.isolationDir], ['Account', 'ok', null], 'the echo account');
    const { account: isolated } = await unavailable(env);
    same(isolated.status, 'unauthenticated', 'a new isolated account that signs in');
  },
  'a thread whose account was removed waits for an account chosen in it, even with another account of its agent signed in': async (env) => {
    const setup = await echo(env);
    const work = await env.call('accounts.add', { providerId: setup.provider.id, label: 'Work', useDefaultLocation: false });
    const { id: threadId } = await env.call('threads.create', { projectId: setup.projectId, providerId: setup.provider.id, accountId: work.id, title: 'contract' });
    await env.call('accounts.remove', { accountId: work.id });
    const data = await refusedWith(env.call('turns.start', { threadId, prompt: 'hello' }), RpcErrorCode.Refused, ['field']);
    same([data['field'], data['accountId']], ['accountId', work.id], 'the refusal names the removed account');
    same((await summary(env, threadId)).accountId, work.id, 'the thread stays on its removed account');
    same((await env.call('threads.get', { threadId })).turns, [], 'no turn ran on another account');
    same((await env.call('threads.update', { threadId, accountId: setup.account.id })).accountId, setup.account.id, 'the account chosen in the thread');
    const turn = await env.call('turns.start', { threadId, prompt: 'hello' });
    same(turn.execution?.accountId, setup.account.id, 'the turn on the chosen account');
    await until('the turn ends', async () => (await summary(env, threadId)).status === 'idle');
  },
  'accounts.add refuses an unknown provider': async (env) => {
    await refusedWith(env.call('accounts.add', { providerId: 'no-such-provider', label: 'x' }), RpcErrorCode.NotFound);
  },
  'plugins.dev and plugins.command refuse a folder or a command no plugin has, by field': async (env) => {
    const dev = await refusedWith(env.call('plugins.dev', { path: env.missingFolder() }), RpcErrorCode.InvalidParams, ['field', 'expected']);
    same(dev.field, 'path', 'the refused dev field');
    const command = await refusedWith(env.call('plugins.command', { name: 'no-such-command', args: [], cwd: await env.newFolder() }), RpcErrorCode.InvalidParams, ['field', 'expected']);
    same(command.field, 'name', 'the refused command field');
  },
  'plugins.setEnabled and plugins.settings refuse a plugin no one has, by field': async (env) => {
    for (const call of [
      () => env.call('plugins.setEnabled', { id: 'no-such-plugin', enabled: false }),
      () => env.call('plugins.settings.get', { id: 'no-such-plugin' }),
      () => env.call('plugins.settings.set', { id: 'no-such-plugin', values: { on: true } }),
    ]) {
      const refused = await refusedWith(call(), RpcErrorCode.InvalidParams, ['field', 'expected']);
      same(refused.field, 'id', 'the refused plugin field');
    }
  },
  'plugins.setGrants refuses a plugin no list has, by field': async (env) => {
    const unknown = await refusedWith(env.call('plugins.setGrants', { id: 'no-such-plugin', grants: [] }), RpcErrorCode.InvalidParams, ['field', 'expected']);
    same(unknown.field, 'id', 'the refused grants field');
  },
  'plugins.ui answers no interface while no plugin with one is installed': async (env) => {
    same(await env.call('plugins.ui', {}), [], 'the interfaces of a machine with no interface plugin');
  },
  'a plugin card reads a shared repository page as the Plugins page does, once per thread': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup);
    await finishedTurn(env, threadId);
    const asked = await env.call('settings.request', { threadId, reason: 'Adds the standup command', page: 'plugins', plugin: { url: 'github.com/example/standup/releases/tag/v1.2.0?x=1' } });
    same(asked.setting, { kind: 'open', page: 'plugins', section: 'plugins-add', plugin: { url: 'https://github.com/example/standup', ref: 'v1.2.0' } }, 'the plugin card');
    const again = await refusedWith(env.call('settings.request', { threadId, reason: 'Again', page: 'plugins', plugin: { url: 'https://github.com/example/standup.git' } }), RpcErrorCode.Refused, ['field']);
    same(again.field, 'plugin.url', 'the repeated card field');
    const plain = await refusedWith(env.call('settings.request', { threadId, reason: 'Plain http', page: 'plugins', plugin: { url: 'http://example.com/standup' } }), RpcErrorCode.Refused, ['field', 'expected']);
    same(plain.field, 'plugin.url', 'the http card field');
    const elsewhere = await refusedWith(env.call('settings.request', { threadId, reason: 'Wrong page', page: 'general', plugin: { url: 'example/standup' } }), RpcErrorCode.Refused, ['field']);
    same(elsewhere.field, 'page', 'the wrong page field');
  },
  'threads.listChanges resumes changed rows, removals and full lists with validated cursors': async (env) => {
    const setup = await echo(env);
    const pinned = await thread(env, setup, 'pinned');
    const unchanged = await thread(env, setup, 'unchanged');
    const archived = await thread(env, setup, 'archived');
    const removed = await thread(env, setup, 'removed');
    const ids = (threads: ThreadSummary[]) => threads.map(row => row.id).sort();
    const own = (threads: ThreadSummary[]) => threads.filter(row => row.projectId === setup.projectId);
    const first = await env.call('threads.listChanges', {});
    same(first.kind, 'full', 'the first read');
    same(ids(own(first.threads)), [pinned.id, unchanged.id, archived.id, removed.id].sort(), 'the initial project rows');
    // Another scenario's late commit can move a row of the shared core between
    // two reads, so the order is compared where the list held still around it.
    const order = async () => (await env.call('threads.list', {})).map(row => row.id);
    await until('a full list while the list holds still', async () => {
      const before = await order();
      const full = await env.call('threads.listChanges', {});
      check(full.kind === 'full', 'a read without a cursor did not return the full list');
      if (JSON.stringify(before) !== JSON.stringify(await order())) return false;
      same(full.threads.map(row => row.id), before, 'the full list order');
      return true;
    });

    await env.call('threads.pin', { threadId: pinned.id, pinned: true });
    await env.call('threads.archive', { threadId: archived.id, archived: true });
    await env.call('threads.remove', { threadId: removed.id });
    const created = await thread(env, setup, 'created while away');
    const next = await env.call('threads.listChanges', { since: first.cursor });
    check(next.kind === 'changes', 'a retained cursor did not return changes');
    same(next.cursor.run, first.cursor.run, 'the run while resuming');
    check(next.cursor.seq > first.cursor.seq, 'the cursor did not advance after changes');
    same(ids(own(next.threads)), [pinned.id, created.id].sort(), 'only changed project rows');
    same(next.threads.find(row => row.id === pinned.id)?.pinned, true, 'the updated row');
    same(next.removed.filter(id => [archived.id, removed.id].includes(id)).sort(), [archived.id, removed.id].sort(), 'archived and deleted rows');
    check(!next.removed.includes(unchanged.id), 'the unchanged row was removed');

    // Other scenarios share the real core, so unrelated removals may arrive too.
    const other = await thread(env, await echo(env), 'removed elsewhere');
    await env.call('threads.remove', { threadId: other.id });
    const quiet = await env.call('threads.listChanges', { since: next.cursor });
    check(quiet.kind === 'changes', 'the current cursor did not return changes');
    same(own(quiet.threads), [], 'no project row changed again');
    const ownIds = [pinned.id, unchanged.id, archived.id, removed.id, created.id];
    same(quiet.removed.filter(id => ownIds.includes(id)), [], 'no project row was removed again');
    check(quiet.removed.includes(other.id), 'an unrelated removal was not reported');
    // Far ahead: a late commit from another scenario's thread would make seq + 1 a real cursor.
    for (const since of [{ run: 'another-run', seq: 0 }, { ...quiet.cursor, seq: quiet.cursor.seq + 1_000_000 }]) {
      const full = await env.call('threads.listChanges', { since });
      same(full.kind, 'full', 'an unknown cursor falls back to a full list');
      same(ids(own(full.threads)), [pinned.id, unchanged.id, created.id].sort(), 'the fallback project rows');
    }
    for (const [since, field] of [[null, 'since'], [{ run: '', seq: 0 }, 'since.run'], [{ ...quiet.cursor, seq: -1 }, 'since.seq']] as const) {
      const data = await refusedWith(env.call('threads.listChanges', { since: since as RpcParams<'threads.listChanges'>['since'] }), RpcErrorCode.InvalidParams, ['field', 'expected']);
      same(data.field, field, 'the malformed cursor field');
    }
  },
  'threads.markRead on a read thread announces nothing': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    const other = await thread(env, setup, 'another conversation');
    const updates = record(env, ['thread.updated']);
    try {
      // The shared core can announce another conversation while this scenario runs.
      await env.call('threads.archive', { threadId: other.id, archived: true });
      await until('the unrelated archive', () => updates.events.some((event) => (event.payload as ThreadSummary).id === other.id));
      await env.call('threads.markRead', { threadId: created.id });
      await env.call('threads.pin', { threadId: created.id, pinned: true });
      await until('the pin', () => updates.events.some((event) => {
        const thread = event.payload as ThreadSummary;
        return thread.id === created.id && thread.pinned;
      }));
      const own = updates.events.map((event) => event.payload as ThreadSummary).filter((thread) => thread.id === created.id);
      same(own.length, 1, 'only the pin announces this thread');
      check(own[0]!.pinned, 'threads.markRead announced a thread that was already read');
    } finally { updates.stop(); }
  },
  'threads.archive announces the archived thread': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    const updates = record(env, ['thread.updated']);
    const answer = await env.call('threads.archive', { threadId: created.id, archived: true });
    await until('the archive', () => updates.events.some((event) => (event.payload as ThreadSummary).archived));
    updates.stop();
    check(answer.archived, 'the answer is not archived');
  },
  'threads.archive onlyIfIdle refuses pending work and preserves restore': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    await env.call('turns.start', { threadId: created.id, prompt: '[permission]' });
    await until('the pending permission', async () => (await env.call('threads.get', { threadId: created.id })).status === 'waiting');
    const data = await refusedWith(env.call('threads.archive', { threadId: created.id, onlyIfIdle: true }), RpcErrorCode.Refused, ['threadId', 'expected', 'activeThreadId']);
    same(data.activeThreadId, created.id, 'the active family member');
    const kept = await env.call('threads.get', { threadId: created.id });
    check(!kept.archived && kept.status === 'waiting', 'Done interrupted pending work');
    await env.call('turns.stop', { threadId: created.id });
    await until('the stopped turn', async () => (await env.call('threads.get', { threadId: created.id })).status === 'idle');
    check((await env.call('threads.archive', { threadId: created.id, onlyIfIdle: true })).archived, 'the idle thread was not put away');
    check(!(await env.call('threads.archive', { threadId: created.id, archived: false })).archived, 'the completed thread was not restored');
  },
  'collaboration.unarchive rechecks access and reopens both Done and archived threads': async (env) => {
    const setup = await echo(env);
    const { id: threadId } = await thread(env, setup, 'organizer');
    const config = (await env.call('collaboration.get', { threadId })).config;
    for (const done of [true, false]) {
      const { id: target } = await thread(env, setup, done ? 'finished' : 'saved');
      await env.call('threads.archive', { threadId: target, onlyIfIdle: done });
      const listed = (await env.call('collaboration.archived', { threadId })).find(row => row.id === target);
      check(listed?.archived === true && (listed.done ?? false) === done, 'missing or misclassified archive');
      await env.call('collaboration.configure', { threadId, config: { ...config, mode: 'off' } });
      await refusedWith(env.call('collaboration.unarchive', { threadId, target }), RpcErrorCode.Refused);
      await env.call('collaboration.configure', { threadId, config });
      same(await env.call('collaboration.unarchive', { threadId, target }), { id: target }, 'reopened thread');
      const restored = await summary(env, target);
      check(!restored.archived && restored.doneAt == null, 'the thread is still archived or Done');
    }
  },
  'threads.remove hides conversations and undo restores history and the prior archive state': async (env) => {
    const setup = await echo(env);
    const kept = await thread(env, setup);
    for (const archived of [false, true]) {
      const created = await thread(env, setup);
      await env.call('turns.start', { threadId: created.id, prompt: 'a conversation to delete' });
      if (archived) await env.call('threads.archive', { threadId: created.id });
      const events = record(env, ['thread.removed', 'project.updated']);
      same(await env.call('threads.remove', { threadId: created.id }), { ok: true }, 'the removal');
      await until('thread.removed', () => events.events.some(event => event.name === 'thread.removed' && (event.payload as { threadId: string }).threadId === created.id));
      events.stop();
      await refusedWith(env.call('threads.get', { threadId: created.id }), RpcErrorCode.NotFound, ['threadId']);
      await refusedWith(env.call('threads.archive', { threadId: created.id, archived: false }), RpcErrorCode.NotFound, ['threadId']);
      check(!(await env.call('threads.list', { includeArchived: true })).some(t => t.id === created.id), 'the removed conversation is still listed');
      same((await env.call('threads.get', { threadId: kept.id })).id, kept.id, 'the other conversation');
      const project = (await env.call('projects.list', {})).find(p => p.id === setup.projectId);
      check(project !== undefined && !project.archivedThreads, 'the project is gone or still counts the removed archive');
      check((await env.call('threads.deleted', {})).some(t => t.id === created.id), 'the session deletion is not offered for undo');
      const restored = await env.call('threads.restore', { threadId: created.id });
      same(restored.archived, archived, 'the restored archive flag');
      check((await env.call('threads.get', { threadId: created.id })).messages.some(m => m.role === 'user' && m.parts.some(p => p.type === 'text' && p.text === 'a conversation to delete')), 'undo lost the conversation history');
      check(!(await env.call('threads.deleted', {})).some(t => t.id === created.id), 'the restored conversation is still offered for undo');
    }
    const open = await thread(env, setup);
    const done = await thread(env, setup);
    await env.call('threads.archive', { threadId: done.id });
    await env.call('threads.remove', { threadId: kept.id });
    await env.call('projects.remove', { projectId: setup.projectId });
    check(!(await env.call('threads.deleted', {})).some(t => t.id === kept.id), 'a removed project still offers its deletion');
    await refusedWith(env.call('threads.restore', { threadId: kept.id }), RpcErrorCode.NotFound, ['threadId']);
    // The folder added again brings the project back whole: its deletion, its open thread, its archive.
    same((await env.call('projects.add', { path: setup.projectPath })).id, setup.projectId, 'the project added again');
    check(!(await env.call('threads.get', { threadId: open.id })).archived, 'the open thread did not reopen');
    check((await env.call('threads.get', { threadId: done.id })).archived, 'the archived thread reopened');
    check((await env.call('threads.deleted', {})).some(t => t.id === kept.id), 'the deletion did not come back with its project');
    same((await env.call('threads.restore', { threadId: kept.id })).id, kept.id, 'the deletion restored after the project came back');
    await refusedWith(env.call('threads.remove', { threadId: 'thr_missing' }), RpcErrorCode.NotFound, ['threadId']);
  },
  'threads.stats counts the prompts sent and refuses a missing conversation': async env => {
    const setup = await echo(env), created = await thread(env, setup);
    same(await env.call('threads.stats', { threadId: created.id }), { threadId: created.id, compactions: 0, prompts: 0 }, 'a new conversation');
    await finishedTurn(env, created.id);
    await finishedTurn(env, created.id);
    same(await env.call('threads.stats', { threadId: created.id }), { threadId: created.id, compactions: 0, prompts: 2 }, 'after two echo turns');
    await refusedWith(env.call('threads.stats', { threadId: 'thr_missing' }), RpcErrorCode.NotFound, ['threadId']);
  },
  'projects.remove archives each thread before removing it': async (env) => {
    const setup = await echo(env);
    const created = await thread(env, setup);
    await finishedTurn(env, created.id, 'Keep this conversation');
    const archived = await thread(env, setup);
    const done = await env.call('threads.archive', { threadId: archived.id, archived: true, onlyIfIdle: true });
    check(typeof done.doneAt === 'number', 'the second conversation was marked done');
    const events = record(env, ['thread.updated', 'thread.removed', 'project.removed']);
    await env.call('projects.remove', { projectId: setup.projectId });
    await until('project.removed', () => events.events.some((event) => event.name === 'project.removed'));
    events.stop();
    const order = events.events
      .filter((event) => event.name === 'project.removed' || (event.payload as { id?: string; threadId?: string }).id === created.id || (event.payload as { threadId?: string }).threadId === created.id)
      .map((event) => (event.name === 'thread.updated' ? `thread.updated archived=${(event.payload as ThreadSummary).archived}` : event.name));
    same(order.filter((entry, index) => index === 0 || entry !== order[index - 1]), ['thread.updated archived=true', 'thread.removed', 'project.removed'], 'the events');
    check(!events.events.some(event => event.name === 'thread.updated' && (event.payload as ThreadSummary).id === done.id),
      'the already archived conversation was archived again');
    await refusedWith(env.call('threads.get', { threadId: created.id }), RpcErrorCode.NotFound);
    const project = await env.call('projects.add', { path: setup.projectPath });
    same(project.id, setup.projectId, 'the re-added project id');
    same(project.doneThreads, 1, 'the restored project keeps its Done count');
    const restored = await env.call('threads.get', { threadId: created.id });
    check(!restored.archived && restored.messages.some(message => message.role === 'user' &&
      message.parts.some(part => part.type === 'text' && part.text === 'Keep this conversation')), 'the restored project lost its conversation');
    same((await env.call('threads.get', { threadId: done.id })).doneAt, done.doneAt, 'the re-added conversation keeps its Done time');
  },
  'projects.remove refuses the drafts project, which keeps its open threads': async (env) => {
    const setup = await echo(env);
    const drafts = await env.call('projects.drafts', {});
    const created = await thread(env, { ...setup, projectId: drafts.id });
    await refusedWith(env.call('projects.remove', { projectId: drafts.id }), RpcErrorCode.Refused, ['field', 'projectId']);
    const again = await env.call('projects.drafts', {});
    same([again.id, again.kind], [drafts.id, 'drafts'], 'the drafts project');
    same((await summary(env, created.id)).archived, false, 'its open thread');
  },
  'a group is created, invites, refuses what names the wrong machine, and is left': async (env) => {
    same(await env.call('group.get', {}), null, 'the group before any');
    await refusedWith(env.call('group.invite', {}), RpcErrorCode.Refused);
    await refusedWith(env.call('group.leave', {}), RpcErrorCode.Refused);
    await refusedWith(env.call('group.ticket', { coreId: 'f'.repeat(64) }), RpcErrorCode.Refused);
    await refusedWith(env.call('group.create', { name: '   ' }), RpcErrorCode.InvalidParams, ['field']);
    await refusedWith(env.call('group.join', { invite: 'http://127.0.0.1:1/?grant=abc' }), RpcErrorCode.InvalidParams, ['field']);

    const events = record(env, ['group.updated']);
    const group = await env.call('group.create', { name: ' Home ' });
    same(group.name, 'Home', 'the trimmed name');
    same(group.cores.map((core) => core.coreId), [group.self], 'the members');
    same(group.devices, [], 'the devices');
    check(group.cores[0]!.addresses.length > 0, 'the only member gives no address');
    same(await env.call('group.get', {}), group, 'the group read back');
    await until('group.updated after create', () => events.events.length >= 1);
    await refusedWith(env.call('group.create', { name: 'Other' }), RpcErrorCode.Refused);

    const { invite, expiresAt } = await env.call('group.invite', {});
    check(invite.startsWith(GROUP_INVITE_PREFIX), `the invitation does not start with ${GROUP_INVITE_PREFIX}`);
    // The in-memory core keeps a clock of its own: the date is read as a date, not against this one.
    check(Number.isSafeInteger(expiresAt) && expiresAt > 0, 'the invitation has no expiry');
    // A member joins nothing, not even its own invitation.
    await refusedWith(env.call('group.join', { invite }), RpcErrorCode.Refused);
    same((await refusedWith(env.call('group.ticket', { coreId: group.self }), RpcErrorCode.Refused, ['field'])).field, 'coreId', 'the ticket refusal');
    same((await refusedWith(env.call('group.remove', { coreId: group.self }), RpcErrorCode.Refused, ['field'])).field, 'coreId', 'removing itself');
    same((await refusedWith(env.call('group.remove', { coreId: 'f'.repeat(64) }), RpcErrorCode.Refused, ['field'])).field, 'coreId', 'removing a stranger');

    const seen = events.events.length;
    same(await env.call('group.leave', {}), { ok: true }, 'leaving');
    same(await env.call('group.get', {}), null, 'the group after leaving');
    await until('group.updated after leave', () => events.events.length > seen);
    events.stop();
    // The invitation it minted names this machine: pasted here, it is refused by field.
    same((await refusedWith(env.call('group.join', { invite }), RpcErrorCode.Refused, ['field'])).field, 'invite', 'joining its own invitation');
  },
  'resources.keepAwake says whether the machine is held awake and whether it can be, to the owner only': async (env) => {
    const status = await env.call('resources.keepAwake', {});
    same(Object.keys(status).sort(), ['available', 'held'], 'the keys');
    same(status.held, false, 'held with no turn');
    check(typeof status.available === 'boolean', 'available is not a boolean');
    const setup = await echo(env);
    const own = await thread(env, setup, 'own');
    const agent = await env.peer({ agentThreadId: own.id });
    await refusedWith(agent.call('resources.keepAwake', {}), RpcErrorCode.Refused);
  },
  'subscriptionProxy.logo refuses by field a logo that no quota names': async (env) => {
    same((await refusedWith(env.call('subscriptionProxy.logo', { version: 'none' }), RpcErrorCode.Refused, ['field'])).field, 'version', 'a logo nobody named');
  },
};

/**
 * Scenarios allowed to fail on one side, each with why. A runner fails a
 * listed scenario that passes, so a fixed drift leaves the list with its fix.
 */
export const KNOWN_DIVERGENCES: Record<string, { side: 'core' | 'fake'; reason: string }> = {
  'questions.askAndWait has the answer, which is no message then': { side: 'core', reason: 'the TypeScript core gets no new method' },
  'questions.withdraw closes a card of its own conversation, which says so': { side: 'core', reason: 'the TypeScript core gets no new method' },
  'subscriptionProxy.logo refuses by field a logo that no quota names': { side: 'core', reason: 'the TypeScript core gets no new method' },
  'an incident waits for the pull request that fixes it, and an answer of incidents.fix says nothing else': { side: 'core', reason: 'the TypeScript core gets no new method' },
  'messages.find reads a whole conversation, keeps the place of every part and refuses by field a query that is no text': { side: 'core', reason: 'the TypeScript core gets no new method' },
  'screens are those of a conversation: one that is not there has ended, nobody controls it, and an agent sees none': { side: 'core', reason: 'the TypeScript core gets no new method' },
};
