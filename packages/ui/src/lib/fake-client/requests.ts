/** Permission requests and questions: asked by a turn, answered by the user. */
import { RpcErrorCode, ROOT_COMMAND_TOOL, DECISION_OPTIONS, decisionAnswerText, mailAccessAnswerText, type AgentMailAccessAsk, type DecisionAsk, agentSettingAnswerText, checkClientPreferences, checkSettingRequest, effectiveExperiments, withFinished, experimentalSettingRefusal, isMachineSetting, MACHINE_SETTINGS, settledMachineSetting, settledExperiment, type SettingMachine, type ClientPreferences, type ExperimentId, checkSettingsPatch, readSettings, settingAnswerText, settledSetting, type Message, type MessagePart, type PermissionRequest, type QuestionAnswer, type QuestionOption, type QuestionRequest, type QuestionWaited, type RpcParams, type AgentSettingAsk, type SettingAsk, type SettingCardAsk, type SettingRequestParams, type Settings, type Thread, type ThreadId, type Turn, callPath, pathInside, rememberedCall } from '@boite/contracts';
import { RpcFailure } from '../client';
import { fakeCore } from './coordination';
import { checkAnswer, checkAsk } from './checks';
import { checkDecision, ownerAnswers, ownerCards, recordDecision, settledDecision, type SurfaceCheck } from './decisions';
import { QUESTION_OPTIONS, QUESTION_TEXT } from './conversation';
import type { FakeContext, FakeMethods } from './context';

const ASKED_WRITE = { toolName: 'Write', description: 'Write a file inside the working directory' };
/** `[permission-file:<path>]`: a read of that file, whose card offers its folder as the core's does. */
const ASKED_READ = { toolName: 'Read', description: 'Read the file you named' };

/** A Windows path is matched as the core matches it on Windows: either separator, any case. */
const windowsPath = (path: string): boolean => /^[a-zA-Z]:[\\/]|^\\\\/.test(path);

/** The folder a read of `path` offers, as the core's without the disk: its parent, never a root or a home folder. */
function fakeFolder(path: string): string | null {
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'));
  const folder = cut <= 0 ? null : path.slice(0, cut);
  if (folder === null || /^[a-zA-Z]:$/.test(folder) || /^(\/(home|Users)\/[^/]+|\/root)$/.test(folder)) return null;
  if (/^[a-z]:[\\/]users[\\/][^\\/]+$/i.test(folder)) return null;
  return folder;
}

/** As the core: the folder grant of this thread that lets `toolName` reach `path`, if any. */
function folderGrant(ctx: FakeContext, threadId: ThreadId, toolName: string, path: string | null): boolean {
  if (path === null) return false;
  return (ctx.alwaysFolders.get(threadId) ?? []).some(grant => grant.tool === toolName && pathInside(path, grant.folder, windowsPath(grant.folder)));
}

export async function askPermission(ctx: FakeContext, thread: Thread, turn: Turn, message: Message, readPath?: string): Promise<void> {
  // As the echo agent: Auto and No limits ask nothing.
  if (thread.permissionMode === 'yolo' || thread.permissionMode === 'bypassPermissions') return;
  const asked = readPath === undefined ? ASKED_WRITE : ASKED_READ;
  const input = readPath === undefined ? { path: `${thread.cwd}\\notes.md`, contents: 'the thing you asked for' } : { file_path: readPath };
  const folder = readPath === undefined ? null : fakeFolder(readPath);
  const requestId = `req-${++ctx.seq}`;
  const partIndex = message.parts.length;
  // As the core: a call the user always allows here runs without a card, its part already Allowed.
  if (ctx.alwaysAllowed.get(thread.id)?.has(rememberedCall(asked.toolName, input)) || folderGrant(ctx, thread.id, asked.toolName, readPath ?? null)) {
    const allowed: MessagePart = { type: 'permission', requestId, toolName: asked.toolName, decision: 'allow' };
    message.parts.push(allowed);
    ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex, part: structuredClone(allowed) });
    return;
  }
  const part: MessagePart = {
    type: 'permission',
    requestId,
    toolName: asked.toolName,
    decision: null
  };
  message.parts.push(part);
  ctx.emitToThread(thread.id, 'message.part', {
    threadId: thread.id,
    messageId: message.id,
    partIndex,
    part: structuredClone(part)
  });

  const request: PermissionRequest = {
    id: requestId,
    threadId: thread.id,
    turnId: turn.id,
    toolName: asked.toolName,
    input,
    description: asked.description,
    createdAt: ctx.now(),
    ...(folder === null ? {} : { folder })
  };
  thread.status = 'waiting';
  ctx.touch(thread);
  ctx.emit('permission.requested', structuredClone(request));

  const [decision, unanswered] = await new Promise<['allow' | 'deny', boolean]>((resolve) => {
    ctx.pendingPermissions.set(requestId, { request, resolve: (answer, left = false) => resolve([answer, left]) });
  });

  settlePermission(ctx, thread, message, partIndex, request, decision, unanswered);
  // As the core: time on the user's answer is the turn's wait, not its work (`Turn.waited`).
  turn.waited = (turn.waited ?? 0) + Math.max(0, ctx.now() - request.createdAt);
  thread.status = 'running';
  ctx.touch(thread);
}

export async function askQuestion(ctx: FakeContext, thread: Thread, turn: Turn, message: Message): Promise<void> {
  const questionId = `qst-${++ctx.seq}`;
  const partIndex = message.parts.length;
  const asked = {
    text: QUESTION_TEXT,
    options: QUESTION_OPTIONS,
    allowText: true,
    multiple: false
  };
  const part: MessagePart = { type: 'question', questionId, ...asked, answer: null };
  message.parts.push(part);
  ctx.emitToThread(thread.id, 'message.part', {
    threadId: thread.id,
    messageId: message.id,
    partIndex,
    part: structuredClone(part)
  });

  const request: QuestionRequest = {
    id: questionId,
    threadId: thread.id,
    turnId: turn.id,
    ...asked,
    createdAt: ctx.now()
  };
  thread.status = 'waiting';
  ctx.touch(thread);
  ctx.emit('question.asked', structuredClone(request));

  const answer = await new Promise<QuestionAnswer | null>((resolve) => {
    ctx.pendingQuestions.set(questionId, { request, resolve });
  });

  settleQuestion(ctx, thread, message, partIndex, request, answer);
  turn.waited = (turn.waited ?? 0) + Math.max(0, ctx.now() - request.createdAt);
  thread.status = 'running';
  ctx.touch(thread);
}

/** The questions their own agent took back (`questions.withdraw`). */
const withdrawn = new WeakSet<QuestionRequest>();

/** The answer written into the part, then the event, whichever path answered. */
export function settleQuestion(
  ctx: FakeContext,
  thread: Thread,
  message: Message,
  partIndex: number,
  request: QuestionRequest,
  answer: QuestionAnswer | null
): void {
  const stored = message.parts[partIndex];
  const ended = { answer, ...(withdrawn.has(request) ? { withdrawn: true } : {}) };
  if (stored && stored.type === 'question') Object.assign(stored, ended);
  ctx.emitToThread(thread.id, 'message.part', {
    threadId: thread.id,
    messageId: message.id,
    partIndex,
    part: {
      type: 'question',
      questionId: request.id,
      text: request.text,
      options: request.options,
      allowText: request.allowText,
      multiple: request.multiple,
      ...(request.async === true ? { async: true } : {}),
      ...(request.setting === undefined ? {} : { setting: request.setting }),
      ...(request.agentSetting === undefined ? {} : { agentSetting: request.agentSetting }),
      ...(request.open === undefined ? {} : { open: request.open }),
      ...(request.decision === undefined ? {} : { decision: request.decision }),
      ...(request.mailAccess === undefined ? {} : { mailAccess: request.mailAccess }),
      ...ended
    }
  });
  ctx.emit('question.answered', { questionId: request.id, threadId: thread.id, answer });
}

/**
 * The core's `askAsync`: the card goes on the running message, or on a new
 * assistant message of the last turn, and nothing waits on it. The answer
 * comes back as a prompt quoting the question, once the thread is free.
 */
export function askAsync(ctx: FakeContext, thread: Thread, turn: Turn, running: Message | null, text: string, labels: string[], multiple: boolean, open?: string, pressing?: true): string {
  return drawAsync(ctx, thread, turn, running, { text, options: labels.map((label, index) => ({ id: String(index + 1), label })), allowText: true, multiple, ...(open === undefined ? {} : { open: { url: open } }), ...(pressing ? { pressing } : {}) });
}

/** The core's `requestSetting`: a settings card, drawn and answered like any card asked without stopping. */
export function askSetting(ctx: FakeContext, thread: Thread, turn: Turn, reason: string, options: QuestionOption[], setting: SettingCardAsk): string {
  return drawAsync(ctx, thread, turn, null, { text: reason, options, allowText: false, multiple: false, setting });
}

/** The core's `AgentSettingCards.request`: an agent setting card, drawn and answered like any card asked without stopping. */
export function askAgentSetting(ctx: FakeContext, thread: Thread, turn: Turn, reason: string, options: QuestionOption[], agentSetting: AgentSettingAsk): string {
  return drawAsync(ctx, thread, turn, null, { text: reason, options, allowText: false, multiple: false, agentSetting });
}


/** As the core's `AgentSettingCards.answerText`: what the asking thread reads, projects by name. */
function agentSettingText(ctx: FakeContext, setting: AgentSettingAsk, answer: QuestionAnswer): string {
  const names = new Map(ctx.projects.map((project) => [project.id, project.name]));
  return agentSettingAnswerText(setting, answer, (value) => JSON.stringify(setting.key === 'projects' && Array.isArray(value) ? value.map((id) => names.get(String(id)) ?? id) : value ?? null));
}

/**
 * As the core's `settleSettings`, or `settleClient` with `report`: a core
 * setting's card closes once its setting left the value it was asked from, an
 * experiment's once an app flipped its switch.
 */
export function settleSettings(ctx: FakeContext, settings: Settings, report?: { preferences: ClientPreferences; before: readonly ExperimentId[] | null }): void {
  settleWith(ctx, setting => (report ? settledExperiment(setting, report.preferences, report.before) : settledSetting(setting, settings, ctx.core.version)));
}

/** As the core's `setting.changed`: the cards of `ctx` about that machine's setting settle. */
export function settleMachineSetting(ctx: FakeContext, coreId: string, key: string, value: unknown): void {
  settleWith(ctx, setting => settledMachineSetting(setting, coreId, key, value));
}

function settleWith(ctx: FakeContext, pick: (setting: SettingCardAsk) => QuestionAnswer | null): void {
  for (const [questionId, pending] of [...ctx.pendingQuestions]) {
    const setting = pending.request.setting;
    const answer = setting === undefined ? null : pick(setting);
    if (answer === null) continue;
    ctx.pendingQuestions.delete(questionId);
    pending.resolve(answer);
  }
}

/** Another fake core of this page's group, as `memberNamed` finds it: by name, core id or a prefix of six hex digits. */
export function fakeMember(ctx: FakeContext, query: string, method: string): SettingMachine {
  const wanted = query.trim();
  const fold = (name: string) => name.trim().replace(/\s+/g, '-').toLowerCase();
  const roster = ctx.roster;
  if (roster === null) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${method}.machine: this machine is in no group; --machine names another machine of its group`, data: { field: 'machine' } });
  const refuse = (message: string, expected?: string[]) => new RpcFailure({ code: RpcErrorCode.Refused, message: `${method}.machine: ${message}`, data: { field: 'machine', ...(expected === undefined ? {} : { expected }) } });
  const others = roster.cores.filter(core => core.coreId !== ctx.identity.coreId);
  const found = others.filter(core => core.coreId === wanted || fold(core.name) === fold(wanted) || (/^[0-9a-f]{6,}$/.test(wanted) && core.coreId.startsWith(wanted)));
  const self = roster.cores.find(core => core.coreId === ctx.identity.coreId);
  if (self !== undefined && (self.coreId === wanted || (fold(self.name) === fold(wanted) && found.length === 0))) throw refuse(`${self.name} is this machine; leave --machine out`);
  if (found.length === 1) return { coreId: found[0]!.coreId, name: found[0]!.name };
  const names = others.map(core => roster.cores.some(other => other.coreId !== core.coreId && fold(other.name) === fold(core.name)) ? core.coreId.slice(0, 8) : core.name.replace(/\s+/g, '-'));
  if (found.length === 0) throw refuse(`no machine ${wanted} in this group; ${names.length === 0 ? 'it has no other machine' : `the others are ${names.join(', ')}`}`, names);
  throw refuse(`${found.length} machines are named ${wanted}; name one by a core id prefix: ${found.map(core => core.coreId.slice(0, 8)).join(', ')}`);
}

/** `settings.request` on a thread whose turn is known; the fake agent's `[settings]` markers come here too. */
export function requestSetting(ctx: FakeContext, thread: Thread, turn: Turn, params: SettingRequestParams): { questionId: string; setting: SettingAsk } {
  const open = [...ctx.pendingQuestions.values()].flatMap((pending) => (pending.request.threadId === thread.id && pending.request.setting ? [pending.request.setting] : []));
  // As the core: a card reads the settings in force, and proposes nothing the save would refuse.
  let settings = ctx.settingsInForce();
  let machine: SettingMachine | null = null;
  if (params.machine !== undefined) {
    if (!isMachineSetting(params.key)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${String(params.key)} is this machine's own; a card for another machine asks about ${MACHINE_SETTINGS.join(', ')}`, data: { field: 'key' } });
    machine = fakeMember(ctx, params.machine, 'settings.request');
    const other = fakeCore(machine.coreId);
    if (other === undefined) throw new RpcFailure({ code: RpcErrorCode.Unavailable, message: `${machine.name} did not answer`, data: { field: 'machine' } });
    settings = { ...settings, [params.key]: other.settings[params.key] };
  }
  const checked = checkSettingRequest(params, settings, (patch) => {
    const result = checkSettingsPatch(patch);
    const experiment = result.ok ? experimentalSettingRefusal(result.patch, ctx.core.version) : null;
    if (experiment !== null) return { ok: false, message: experiment.message, field: experiment.key };
    return result.ok ? { ok: true, patch: result.patch } : { ok: false, message: result.message, field: result.field };
  }, open, ctx.clientPreferences, machine, ctx.core.version, ctx.core.features?.fleet === true);
  if (!checked.ok) throw new RpcFailure({ code: RpcErrorCode.Refused, message: checked.message, data: checked.data });
  return { questionId: askSetting(ctx, thread, turn, checked.reason, checked.options, checked.setting), setting: checked.setting };
}

/** As the core: the longest a command waits for an answer. */
const QUESTION_WAIT_MS = 300_000;
/** The questions a command waits for (`questions.askAndWait`), each with what takes its answer, or null when there is none. */
const awaited = new WeakMap<QuestionRequest, (words: string | null) => void>();

/** A card asked without stopping, as the core's `ThreadCards.drawAsync`; `agent-mail.ts` draws its plan and access cards with it. */
export function drawAsync(
  ctx: FakeContext,
  thread: Thread,
  turn: Pick<Turn, 'id'>,
  running: Message | null,
  asked: { modelSwitch?: true; pressing?: true; text: string; options: QuestionOption[]; allowText: boolean; multiple: boolean; setting?: SettingCardAsk; agentSetting?: AgentSettingAsk; open?: { url: string }; decision?: DecisionAsk; mailAccess?: AgentMailAccessAsk },
  ownerDecision?: (answer: QuestionAnswer | null) => void,
): string {
  const questionId = `qst-${++ctx.seq}`;
  const text = asked.text;
  let message = running;
  if (message === null) {
    message = { id: `m-${++ctx.seq}`, threadId: thread.id, turnId: turn.id, role: 'assistant', parts: [], state: 'complete', createdAt: ctx.now() };
    thread.messages.push(message);
    ctx.emitToThread(thread.id, 'message.started', structuredClone(message));
  }
  const host = message;
  const partIndex = host.parts.length;
  const { pressing, ...drawn } = asked;
  const part: MessagePart = { type: 'question', questionId, ...drawn, async: true, answer: null };
  host.parts.push(part);
  ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: host.id, partIndex, part: structuredClone(part) });
  const request: QuestionRequest = { id: questionId, threadId: thread.id, turnId: turn.id, ...asked, async: true, createdAt: ctx.now() };
  if (ownerDecision) ownerCards.add(request);
  ctx.emit('question.asked', structuredClone(request));
  ctx.pendingQuestions.set(questionId, {
    request,
    resolve: (answer) => {
      settleQuestion(ctx, thread, host, partIndex, request, answer);
      countOpenQuestions(ctx, thread);
      if (ownerDecision) { ownerDecision(answer); return; }
      if (asked.modelSwitch) { ctx.agentModels.answer(questionId, answer?.optionIds[0]); return; }
      if (answer === null) { awaited.get(request)?.(null); return; }
      // A command can outlive its turn, and nobody reads what it prints then.
      const waits = thread.turns.some((entry) => entry.id === request.turnId && entry.status === 'running') ? awaited.get(request) : undefined;
      settledDecision(ctx, request, answer);
      // The command that waits for it has it, and no message as well.
      const tell = waits ?? ((words: string) => holdAnswer(ctx, thread, `> ${text}\n\n${words}`));
      if (asked.decision) { tell(decisionAnswerText(questionId, answer)); return; }
      if (asked.mailAccess) { tell(mailAccessAnswerText(answer)); return; }
      if (asked.setting) { tell(settingAnswerText(asked.setting, answer)); return; }
      if (asked.agentSetting) { tell(agentSettingText(ctx, asked.agentSetting, answer)); return; }
      const picked = answer.optionIds.map((id) => asked.options.find((option) => option.id === id)?.label ?? id).join(', ');
      const files = (answer.attachments ?? []).map((file) => `[file ${file.mimeType}, ${file.bytes} bytes, ${file.name ?? 'attachment'}]`).join('\n');
      tell([picked, answer.text ?? '', files].filter((line) => line.length > 0).join('\n'));
    }
  });
  countOpenQuestions(ctx, thread);
  return questionId;
}

/** A question of the agent of a thread, as `questions.ask` takes it without a decision. */
function askPlain(ctx: FakeContext, params: Omit<RpcParams<'questions.ask'>, 'decision'>, pressing?: true): string {
  const thread = ctx.thread(params.threadId);
  if (thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot ask on an archived thread', data: { threadId: thread.id } });
  const asked = checkAsk(params);
  const turn = thread.turns.find((entry) => entry.status === 'running') ?? thread.turns.at(-1);
  if (!turn) {
    throw new RpcFailure({
      code: RpcErrorCode.Refused,
      message: 'the thread has no turn to ask in yet',
      data: { threadId: params.threadId }
    });
  }
  return askAsync(ctx, thread, turn, null, asked.text, asked.labels, asked.multiple, params.open, pressing);
}

/** As the core's `openQuestions`: the cards asked without stopping still open, sent with the row. */
function countOpenQuestions(ctx: FakeContext, thread: Thread): void {
  thread.openQuestions = [...ctx.pendingQuestions.values()].filter(pending => pending.request.threadId === thread.id && pending.request.async === true).length;
  ctx.touch(thread);
}

/** As the core's deferred answers: the ones given while a turn runs start one turn together after it. */
export function holdAnswer(ctx: FakeContext, thread: Thread, prompt: string): void {
  const held = ctx.heldAnswers.get(thread.id);
  if (held) {
    held.push(prompt);
    thread.pendingAnswers = [...held];
    ctx.touch(thread);
    return;
  }
  ctx.heldAnswers.set(thread.id, [prompt]);
  thread.pendingAnswers = [prompt];
  ctx.touch(thread);
  void flushAnswers(ctx, thread);
}

async function flushAnswers(ctx: FakeContext, thread: Thread): Promise<void> {
  for (let running = ctx.inFlight.get(thread.id); running; running = ctx.inFlight.get(thread.id)) {
    await running.done.catch(() => undefined);
  }
  const held = ctx.heldAnswers.get(thread.id) ?? [];
  ctx.heldAnswers.delete(thread.id);
  thread.pendingAnswers = [];
  ctx.touch(thread);
  if (held.length > 0 && !thread.archived) ctx.startTurn(thread.id, held.join('\n\n'));
}

/** Writes the answer into the part and tells everyone, whichever path asked. */
export function settlePermission(
  ctx: FakeContext,
  thread: Thread,
  message: Message,
  partIndex: number,
  request: PermissionRequest,
  decision: 'allow' | 'deny',
  unanswered = false
): void {
  const left = unanswered && decision === 'deny' ? { unanswered: true as const } : {};
  const part: MessagePart = { type: 'permission', requestId: request.id, toolName: request.toolName, decision, ...left };
  const stored = message.parts[partIndex];
  if (stored && stored.type === 'permission') message.parts[partIndex] = structuredClone(part);
  ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex, part });
  ctx.emit('permission.resolved', { requestId: request.id, threadId: thread.id, decision, ...left });
}

/**
 * What the core's recovery does to a thread whose turn it ends: every
 * request still waiting is settled and dropped, the question with a null
 * answer and the permission with a deny (`packages/core/src/threads.ts`).
 */
export function clearRequestsOf(ctx: FakeContext, threadId: ThreadId): void {
  for (const [questionId, pending] of [...ctx.pendingQuestions]) {
    if (pending.request.threadId !== threadId || pending.request.async === true) continue;
    ctx.pendingQuestions.delete(questionId);
    ctx.emit('question.answered', { questionId, threadId, answer: null });
    pending.resolve(null);
  }
  for (const [requestId, pending] of [...ctx.pendingPermissions]) {
    if (pending.request.threadId !== threadId) continue;
    ctx.pendingPermissions.delete(requestId);
    // As the core on a stop: the card closes denied for the user, who never answered it.
    ctx.emit('permission.resolved', { requestId, threadId, decision: 'deny', unanswered: true });
    pending.resolve('deny', true);
  }
}

export function requestMethods(ctx: FakeContext, checkSurface: SurfaceCheck) {
  return {
    'permissions.list': async (params) => {
      const requests = [...ctx.pendingPermissions.values()]
        .map((pending) => pending.request)
        .filter((request) => params.threadId === undefined || request.threadId === params.threadId)
        .sort((a, b) => a.createdAt - b.createdAt);
      return structuredClone(requests);
    },
    'permissions.answer': async (params) => {
      const pending = ctx.pendingPermissions.get(params.requestId);
      if (!pending) throw ctx.notFound('permission request', params.requestId);
      if (params.always === true && pending.request.toolName === ROOT_COMMAND_TOOL) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'a root command is allowed once: always is refused for it' });
      if (params.always !== undefined && typeof params.always !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'always must be a boolean' });
      if (params.always === true && params.decision !== 'allow') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'always goes with allow: a deny is never remembered' });
      if (params.scope !== undefined && params.scope !== 'call' && params.scope !== 'folder') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `scope must be 'call' or 'folder', got ${JSON.stringify(params.scope)}` });
      const folder = params.always === true && params.scope === 'folder' ? pending.request.folder ?? null : null;
      if (params.always === true && params.scope === 'folder' && folder === null) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `scope 'folder' needs a request with a folder: request ${params.requestId} has no folder field` });
      ctx.pendingPermissions.delete(params.requestId);
      pending.resolve(params.decision);
      if (params.always === true) {
        const { threadId, toolName, input } = pending.request;
        const call = rememberedCall(toolName, input);
        if (folder === null) {
          const calls = ctx.alwaysAllowed.get(threadId) ?? new Set<string>();
          calls.add(call);
          ctx.alwaysAllowed.set(threadId, calls);
        } else ctx.alwaysFolders.set(threadId, [...ctx.alwaysFolders.get(threadId) ?? [], { tool: toolName, folder }]);
        // As the core: a call already waiting on another card that the rule just granted covers goes with it.
        for (const [requestId, other] of [...ctx.pendingPermissions]) {
          if (other.request.threadId !== threadId) continue;
          const covered = folder === null
            ? rememberedCall(other.request.toolName, other.request.input) === call
            : other.request.toolName === toolName && other.request.folder !== undefined && folderGrant(ctx, threadId, toolName, callPath(other.request.input));
          if (!covered) continue;
          ctx.pendingPermissions.delete(requestId);
          other.resolve('allow');
        }
      }
      return { ok: true };
    },
    'questions.list': async (params) => {
      const requests = [...ctx.pendingQuestions.values()]
        .map((pending) => pending.request)
        .filter((request) => params.threadId === undefined || request.threadId === params.threadId)
        .sort((a, b) => a.createdAt - b.createdAt);
      return structuredClone(requests);
    },
    'questions.ask': async (params) => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot ask on an archived thread', data: { threadId: thread.id } });
      if (params.decision !== undefined) {
        // As the core: a mochi's decision card, Go or Not yet, written down by its book.
        const { agentId, text, decision } = checkDecision(ctx, thread, params, checkSurface);
        const turn = thread.turns.find((entry) => entry.status === 'running') ?? thread.turns.at(-1);
        if (!turn) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the thread has no turn to ask in yet', data: { threadId: params.threadId } });
        const questionId = drawAsync(ctx, thread, turn, null, { text, options: DECISION_OPTIONS.map((option) => ({ ...option })), allowText: false, multiple: false, decision });
        recordDecision(ctx, agentId, questionId, decision);
        return { questionId };
      }
      return { questionId: askPlain(ctx, params) };
    },
    'questions.askAndWait': async ({ timeoutMs, ...params }) => {
      if (!(timeoutMs >= 0 && timeoutMs <= QUESTION_WAIT_MS)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `timeoutMs: expected 0 to ${QUESTION_WAIT_MS}` });
      const questionId = askPlain(ctx, params, true);
      const { request } = ctx.pendingQuestions.get(questionId)!;
      return new Promise((resolve) => {
        const over = (waited: Omit<QuestionWaited, 'questionId'>) => { clearTimeout(timer); awaited.delete(request); resolve({ questionId, ...waited }); };
        const timer = setTimeout(() => over({ state: 'waiting' }), timeoutMs);
        awaited.set(request, (text) => over(text === null ? { state: 'skipped' } : { state: 'answered', text }));
      });
    },
    'settings.request': async (params) => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot ask on an archived thread', data: { threadId: thread.id } });
      const turn = thread.turns.find((entry) => entry.status === 'running') ?? thread.turns.at(-1);
      if (!turn) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the thread has no turn to ask in yet', data: { threadId: params.threadId } });
      return requestSetting(ctx, thread, turn, params);
    },
    'agent.settings': async () => ({
      app: ctx.clientPreferences === null ? null : { language: ctx.clientPreferences.language, device: null, client: null },
      settings: readSettings(ctx.settingsInForce(), ctx.clientPreferences, ctx.core.version, ctx.core.features?.fleet === true),
    }),
    'client.preferences': async (params) => {
      const checked = checkClientPreferences(params);
      if (!checked.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: checked.message, data: { field: checked.field } });
      const before = ctx.clientApps.get(checked.preferences.app)?.experiments ?? null;
      // As the core: what the app chose, read for the build this core is.
      const preferences = { ...checked.preferences, experiments: effectiveExperiments(checked.preferences.experiments, ctx.core.version) };
      ctx.clientApps.set(preferences.app, preferences);
      ctx.clientPreferences = preferences;
      settleSettings(ctx, ctx.settingsInForce(), { preferences, before });
      return { ok: true, desktop: ctx.desktopExperiments === null ? null : withFinished(effectiveExperiments(ctx.desktopExperiments, ctx.core.version)), desktopChosen: ctx.desktopExperiments === null ? null : withFinished(ctx.desktopExperiments) };
    },
    'questions.skip': async (params) => {
      const pending = ctx.pendingQuestions.get(params.questionId);
      if (!pending) throw ctx.notFound('question', params.questionId);
      ownerAnswers(pending.request, ctx.bus.principal);
      if (pending.request.threadId !== params.threadId) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the question belongs to another thread', data: { ...params, expected: pending.request.threadId } });
      }
      ctx.pendingQuestions.delete(params.questionId);
      settledDecision(ctx, pending.request, null);
      pending.resolve(null);
      return { ok: true };
    },
    'questions.withdraw': async ({ threadId, questionId }) => {
      const pending = ctx.pendingQuestions.get(questionId);
      if (!pending || pending.request.threadId !== threadId) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `no question ${questionId} waits in this conversation; boite ask list has those that do`, data: { questionId } });
      const { async: aside, setting, agentSetting, modelSwitch, mailAccess, decision } = pending.request;
      if (aside !== true || setting || agentSetting || modelSwitch || mailAccess || decision?.mail) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `question ${questionId} is not a card of boite ask: only the user closes it`, data: { questionId } });
      ctx.pendingQuestions.delete(questionId);
      withdrawn.add(pending.request);
      settledDecision(ctx, pending.request, null);
      pending.resolve(null);
      return { ok: true };
    },
    'questions.answer': async (params) => {
      const pending = ctx.pendingQuestions.get(params.questionId);
      if (!pending) throw ctx.notFound('question', params.questionId);
      // Every refusal comes before the delete, so a refused answer leaves the card pending.
      ownerAnswers(pending.request, ctx.bus.principal);
      checkAnswer(pending.request, params);
      ctx.pendingQuestions.delete(params.questionId);
      const text = params.text ?? '';
      const answer: QuestionAnswer =
        text.length > 0 ? { optionIds: [...params.optionIds], text } : { optionIds: [...params.optionIds] };
      // The core writes the bytes to its disk and keeps this list on the card.
      const files = params.attachments ?? [];
      if (files.length > 0) answer.attachments = files.map((file) => ({ kind: file.kind, mimeType: file.mimeType, name: file.name, bytes: Math.floor(file.data.length * 3 / 4) - (file.data.match(/=*$/)?.[0].length ?? 0) }));
      pending.resolve(answer);
      return { ok: true };
    },
  } satisfies Partial<FakeMethods>;
}
