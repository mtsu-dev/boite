/**
 * The commands that drive other threads: list them, read one, send it a
 * message, stop, archive, rename, move or delete it, answer what it asks and
 * decide its permissions.
 *
 * The same words serve two callers. The owner at a terminal (no agent
 * environment, `core.json` or `--core` with `BOITE_TOKEN`) reaches every
 * thread through the owner methods, and a message it sends is the user's own
 * prompt. A personal mochi uses `resident.*`
 * and coordination from its own thread: the core checks live project access,
 * and its messages reach a thread marked as its own, never as the user's.
 * Any other thread lists and shows what coordination lets it reach. Deleting threads
 * and deciding permissions stay the owner's.
 *
 * A bot also names a thread on another machine of the group
 * as `<machine>/<thread-id>`; that machine checks it again.
 */
import type { ArchivedContact, AgentContact, AgentSpawn, AgentWatch, PermissionRequest, Project, ProjectThreadDetail, ProjectThreadRow, QuestionRequest, RpcParams, RpcResult, ThreadSummary, ThreadWake } from '@boite/contracts';
import { isMethodNotFound, type CoreClient } from './client.ts';
import { contactLine, INACTIVE_CONTACT_WARNING, inactiveContact, NO_CONTACT, resolveAgent, threadArgument } from './agents-cli.ts';
import { requiredText, Usage, type Parsed } from './cli-args.ts';
import { THREAD_ACTIONS } from './cli-commands.ts';

type Printer = (lines: string[], value: unknown) => void;
export type Caller = 'owner' | 'agent';

/** The thread an agent started, with the address that reaches it on its machine. */
export function spawnedLines(spawned: AgentSpawn, machine: string | undefined, persistent: boolean): string[] {
  const ref = machine === undefined ? spawned.thread.id : `${machine}/${spawned.thread.id}`;
  return [
    `thread: ${spawned.thread.id}`, `title: ${spawned.thread.title}`, `project: ${spawned.project}`,
    ...(machine === undefined ? [] : [`machine: ${machine}`]), `cwd: ${spawned.thread.cwd}`,
    ...(spawned.thread.branch ? [`branch: ${spawned.thread.branch}`] : []),
    `agent: ${spawned.thread.providerId} ${spawned.thread.model ?? 'default'}`,
    `address: ${spawned.address.coreId}/${spawned.address.threadId}`,
    persistent
      ? `It is on your desk; each turn it ends wakes you with an event, so do not poll. boite send ${ref} <text> steers it.`
      : 'Its first answer comes back to you as a message; do not poll. boite send <address> <text> steers it.',
  ];
}

/** What an agent's own `thread done` prints. */
function doneLine(done: { when: 'turn-end' | 'read' | 'done' }, now: boolean): string {
  if (done.when === 'turn-end') {
    return now ? 'This thread goes to Done when this turn ends, read or not; the user can restore it.'
      : 'This thread goes to Done when this turn ends, or once the user has read your answer if they have not yet; the user can restore it.';
  }
  return done.when === 'read' ? 'This thread goes to Done once the user has read your answer; the user can restore it.' : 'This thread is in Done; the user can restore it.';
}

/** `<machine>/<thread-id>` names a thread of another machine of the group; a bare id is one here. */
export function targetOf(value: string): { target: string; machine?: string } {
  const slash = value.lastIndexOf('/');
  return slash <= 0 ? { target: value } : { target: value.slice(slash + 1), machine: value.slice(0, slash) };
}

function machineOf(machine: string | undefined): { machine?: string } {
  return machine === undefined ? {} : { machine };
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

const fold = (name: string): string => name.trim().replace(/\s+/g, '-').toLowerCase();

/**
 * Whether `query` names a project of another machine as `<machine>/<name>`.
 * The machine part is taken as `--machine` takes it: spaces and dashes alike,
 * any case, or a prefix of at least six hex digits of its core id.
 */
function awayNamed(entry: { id: string; name: string; machine?: string }, query: string): boolean {
  const slash = query.indexOf('/');
  if (slash <= 0 || entry.machine === undefined) return false;
  const machine = query.slice(0, slash).trim();
  const name = query.slice(slash + 1).trim().toLowerCase();
  const coreId = entry.id.slice(0, entry.id.indexOf('/'));
  const projectName = (entry.name.startsWith(`${entry.machine}/`) ? entry.name.slice(entry.machine.length + 1) : entry.name).toLowerCase();
  return name === projectName && (fold(machine) === fold(entry.machine) || (/^[0-9a-f]{6,}$/.test(machine) && coreId.startsWith(machine)));
}

function statusOf(row: { status: string; archived: boolean; done?: true }): string {
  return row.archived ? `${row.status},${row.done ? 'done' : 'archived'}` : row.status;
}

type ListedThread = ArchivedContact & Partial<ProjectThreadRow>;

function threadLine(row: ListedThread): string {
  const facts = [
    row.project ? `project=${JSON.stringify(row.project)}` : null,
    row.branch ? `branch=${row.branch}` : null,
    row.questions ? `questions=${row.questions}` : null,
    row.permissions ? `permissions=${row.permissions}` : null,
    row.pullRequest ? `pr=#${row.pullRequest.number}:${row.pullRequest.state}` : null,
    row.folderGone ? `folder-gone=${JSON.stringify(row.folderGone)}` : null,
  ].filter(Boolean).join(' ');
  return `${row.machine ? `${row.machine}/` : ''}${row.id} ${statusOf(row)} ${JSON.stringify(row.title)}${facts ? ` ${facts}` : ''}`;
}

/** What a recovery left: still the missing folder, or where the thread works now. */
function recoveredLines(gone: string | null, cwd: string | null): string[] {
  if (gone !== null) return [`folder still gone: ${gone}`, 'Put it back and check again, or continue in a fresh worktree or another project\'s folder.'];
  return cwd === null ? ['folder: in place'] : [`cwd: ${cwd}`];
}

function listLine(row: ListedThread): string {
  return `${threadLine(row)} machine=${row.machine ?? 'here'}`;
}

function questionLines(question: QuestionRequest): string[] {
  const options = question.options.map(option => `  option ${option.id}: ${option.label}`);
  const kind = question.options.length === 0 ? 'free text' : question.multiple ? 'several options' : 'one option';
  // A decision card: what goes and what does not, for the owner only to answer.
  const decision = question.decision === undefined ? [] : [...question.decision.lines.map(line => `  goes: ${line}`), `  not done: ${question.decision.notDone}`, '  only the owner answers it'];
  return [`question ${question.id} (${question.threadId}, ${kind}${question.allowText && question.options.length ? ', or text' : ''}): ${question.text}`, ...decision, ...options];
}

/** The turn the agent scheduled for itself with ScheduleWakeup, when one is pending. */
function wakeLines(wake: ThreadWake | null | undefined): string[] {
  return wake ? [`wake: due ${new Date(wake.at).toISOString()}${wake.reason ? ` (${wake.reason})` : ''}`] : [];
}

function permissionLine(request: PermissionRequest): string {
  return `permission ${request.id} (${request.threadId}): ${request.toolName}${request.description ? ` ${request.description}` : ''}`;
}

/** Option ids or labels become `optionIds`; anything else is free text. */
export function answerOf(question: QuestionRequest, words: string[], note?: string): { optionIds: string[]; text?: string } {
  if (note !== undefined && !question.allowText) throw new Usage(`question ${question.id} does not accept text`);
  const extra = note === undefined ? {} : { text: note };
  if (words.length && question.options.length > 0) {
    const ids = words.map(word => question.options.find(option => option.id === word || option.label.toLowerCase() === word.toLowerCase())?.id);
    if (ids.every((id): id is string => id !== undefined)) {
      if (!question.multiple && ids.length > 1) throw new Usage(`question ${question.id} takes one option`);
      return { optionIds: ids, ...extra };
    }
    const whole = words.join(' ');
    const label = question.options.find(option => option.label.toLowerCase() === whole.toLowerCase());
    if (label) return { optionIds: [label.id], ...extra };
    if (!question.allowText) throw new Usage(`question ${question.id} expects ${question.options.map(option => option.id).join(', ')}`);
  }
  if (note !== undefined && words.length) throw new Usage('answer --text expects only option ids or labels before the note');
  return { optionIds: [], text: note ?? words.join(' ') };
}

/** A project by id, name (any case) or folder, among the owner's list, as the core's own finder does. */
function projectOf<T extends { id: string; name: string; path: string }>(projects: T[], query: string): T {
  const byId = projects.find(project => project.id === query);
  if (byId) return byId;
  const byPath = projects.find(project => project.path === query);
  if (byPath) return byPath;
  const byName = projects.filter(project => project.name.toLowerCase() === query.toLowerCase());
  if (byName.length > 1) throw new Error(`${byName.length} projects are named ${query}; name one by its id: ${byName.map(project => project.id).join(', ')}`);
  if (byName.length === 0) throw new Error(`no project ${query}; boite projects lists them`);
  return byName[0]!;
}

/** A thread on a bot's desk outside the projects it lists: the desk's own state, from the thread. */
function deskLine(watch: AgentWatch): string {
  const facts = [
    `desk=${watch.origin}`, watch.pullRequest ? `pr=#${watch.pullRequest.number}:${watch.pullRequest.state}` : null, watch.stalledSince ? 'stalled' : null,
    `machine=${watch.machine ?? 'here'}`, watch.unreachable ? `unreachable=${JSON.stringify(watch.unreachable)}` : null,
  ].filter(Boolean).join(' ');
  return `${watch.machine ? `${watch.machine}/` : ''}${watch.threadId} ${watch.state} ${JSON.stringify(watch.title)} ${facts}`;
}

/**
 * List active projects here and on the group members, then any
 * additional threads on the mochi's desk. A
 * machine that does not answer is named with its reason, never skipped.
 */
async function botRows(client: CoreClient, threadId: string, watches: AgentWatch[], project: string | undefined, archived: boolean): Promise<{ rows: ProjectThreadRow[]; desk: AgentWatch[]; unavailable: string[] }> {
  const view = await client.call('resident.view', { threadId });
  const local = view.projects.filter(entry => entry.machine === undefined);
  // A project of another machine is named by its `<machine>/<name>` or its id.
  const away = project === undefined ? undefined : view.projects.find(entry => entry.machine !== undefined && (entry.id === project || awayNamed(entry, project)));
  const projectId = project === undefined || away ? undefined : projectOf(await client.call('agent.projects', { threadId }), project).id;
  const includeLocal = local.length > 0 && away === undefined && (projectId === undefined || local.some(entry => entry.id === projectId));
  const here = includeLocal ? await client.call('resident.threads', { threadId, ...(projectId === undefined ? {} : { project: projectId }), ...(archived ? { archived: true } : {}) }) : [];
  const machines = away ? [away.machine!] : project === undefined ? [...new Set(view.projects.flatMap(entry => entry.machine === undefined ? [] : [entry.machine]))] : [];
  const unavailable: string[] = [];
  const there = await Promise.all(machines.map(machine => client.call('resident.threads', {
    threadId, machine, ...(away ? { project: away.id.slice(away.id.indexOf('/') + 1) } : {}), ...(archived ? { archived: true } : {}),
  }).catch((error: unknown) => { unavailable.push(messageOf(error)); return []; })));
  const rows = [...here, ...there.flat()];
  const listed = new Set(rows.map(row => `${row.machine ?? ''}/${row.id}`));
  const desk = watches.filter(watch => !listed.has(`${watch.machine ?? ''}/${watch.threadId}`)
    && (away ? watch.projectId === away.id : projectId === undefined || watch.projectId === projectId)
    && (watch.state === 'archived' || watch.state === 'done') === archived);
  return { rows, desk, unavailable };
}

export async function controlCommand(client: CoreClient, caller: Caller, threadId: string, parsed: Parsed, print: Printer): Promise<void> {
  const [command, ...rest] = parsed.positional;
  const want = (index: number, what: string): string => {
    const value = rest[index];
    if (value === undefined || value.length === 0) throw new Usage(`${command} needs ${what}`);
    return value;
  };
  const owner = caller === 'owner';
  const ownerOnly = (what: string): void => {
    if (!owner) throw new Error(`${what} is the owner's; ask the user`);
  };

  /** Owner rows in the same shape an agent reads, so both print alike. */
  const ownerRows = async (projectQuery: string | undefined, archived: boolean): Promise<ProjectThreadRow[]> => {
    const projects = await client.call('projects.list', {});
    const projectId = projectQuery === undefined ? undefined : projectOf(projects, projectQuery).id;
    const [threads, questions, permissions] = await Promise.all([
      client.call('threads.list', { ...(projectId === undefined ? {} : { projectId }), includeArchived: archived }),
      client.call('questions.list', {}),
      client.call('permissions.list', {}),
    ]);
    return threads
      .filter(thread => thread.archived === archived && !thread.parentThreadId && !thread.agentSessionId)
      .sort((a, b) => b.updatedAt - a.updatedAt).slice(0, 200)
      .map(thread => ownerRow(thread, projects, questions, permissions));
  };
  const ownerRow = (thread: ThreadSummary, projects: Project[], questions: QuestionRequest[], permissions: PermissionRequest[]): ProjectThreadRow => ({
    id: thread.id, title: thread.title, projectId: thread.projectId,
    project: projects.find(project => project.id === thread.projectId)?.name ?? null,
    status: thread.status, archived: thread.archived, ...(thread.archived && thread.doneAt != null ? { done: true as const } : {}), branch: thread.branch,
    questions: questions.filter(question => question.threadId === thread.id).length,
    permissions: permissions.filter(request => request.threadId === thread.id).length,
    pullRequest: thread.pullRequest ?? null, updatedAt: thread.updatedAt, lastCompletedAt: null,
    ...(thread.folderGone ? { folderGone: thread.folderGone.path } : {}),
  });
  const ownerThread = async (id: string): Promise<ThreadSummary> => {
    const found = (await client.call('threads.list', { includeArchived: true })).find(thread => thread.id === id);
    if (!found) throw new Error(`no thread ${id}; boite threads lists them`);
    return found;
  };
  /** A thread of this machine for the owner, who drives another machine's threads from that machine. */
  const here = (value: string): string => {
    const { target, machine } = targetOf(value);
    if (owner && machine !== undefined) throw new Usage(`${value} is a thread of ${machine}; the owner drives it from that machine`);
    return target;
  };
  /** Pending requests carry the `<machine>/` of their thread, so `boite answer` takes the id they print. */
  const named = <T extends { threadId: string }>(machine: string | undefined, items: T[]): T[] =>
    machine === undefined ? items : items.map(item => ({ ...item, threadId: `${machine}/${item.threadId}` }));
  const residentDetail = (value: string): Promise<ProjectThreadDetail> => {
    const { target, machine } = targetOf(value);
    return client.call('resident.thread', { threadId, target, ...machineOf(machine) });
  };
  /**
   * A thread as a thread that is not a mochi's sees it: the contact
   * `boite threads` lists, here or on another machine, and its last answer as
   * `threads read` reads it. Its questions and permissions stay its owner's.
   */
  const contactDetail = async (value: string): Promise<{ contact: AgentContact; selfCore: string; lastAnswer: string | null }> => {
    const [{ self }, { agents }] = await Promise.all([
      client.call('collaboration.get', { threadId }),
      /^[0-9a-f]{64}\//.test(value) ? Promise.resolve({ agents: [] as AgentContact[] }) : client.call('collaboration.directory', { threadId }),
    ]);
    const target = resolveAgent(value, agents, self.coreId);
    const page = await client.call('collaboration.read', { threadId, target, limit: 20 });
    const last = page.entries.findLast(entry => entry.role === 'assistant' && entry.text.trim().length > 0);
    // A page carries the start of each entry; the answer itself is read whole, to the limit the owner sees.
    const whole = last === undefined || last.length === undefined ? last : (await client.call('collaboration.read', { threadId, target, entry: last.id })).entries[0];
    const answer = whole?.text.trim() || null;
    return { contact: page.contact, selfCore: self.coreId, lastAnswer: answer && answer.length > 4000 ? `${answer.slice(0, 3900)}\n[Truncated.]` : answer };
  };
  /**
   * The details of a bot's threads with something pending, here and on each
   * machine its projects are on; a machine that does not answer is named.
   */
  const residentPending = async (pending: (row: ProjectThreadRow) => boolean): Promise<{ details: ProjectThreadDetail[]; unavailable: string[] }> => {
    const view = await client.call('resident.view', { threadId });
    // A thread that is not a bot keeps the refusal of `resident.threads`.
    const local = view.projects.length === 0 || view.projects.some(entry => entry.machine === undefined) ? await client.call('resident.threads', { threadId }) : [];
    const machines = [...new Set(view.projects.flatMap(entry => entry.machine === undefined ? [] : [entry.machine]))];
    const unavailable: string[] = [];
    const remote = await Promise.all(machines.map(machine => client.call('resident.threads', { threadId, machine }).catch((error: unknown) => { unavailable.push(messageOf(error)); return []; })));
    // A machine that stops answering between the two calls is named; a local thread gone meanwhile is skipped.
    const found = await Promise.all([...local, ...remote.flat()].filter(pending).map(row => client.call('resident.thread', { threadId, target: row.id, ...machineOf(row.machine) })
      .catch((error: unknown) => {
        if (row.machine !== undefined) unavailable.push(messageOf(error));
        return null;
      })));
    return { details: found.filter((detail): detail is ProjectThreadDetail => detail !== null), unavailable: [...new Set(unavailable)] };
  };
  const pendingQuestions = async (value: string | undefined): Promise<{ items: QuestionRequest[]; unavailable: string[] }> => {
    if (owner) return { items: await client.call('questions.list', value === undefined ? {} : { threadId: here(value) }), unavailable: [] };
    if (value === threadId) return { items: await client.call('questions.list', { threadId }), unavailable: [] };
    if (value !== undefined) return { items: named(targetOf(value).machine, (await residentDetail(value)).questions), unavailable: [] };
    const { details, unavailable } = await residentPending(row => row.questions > 0);
    return { items: details.flatMap(detail => named(detail.thread.machine, detail.questions)), unavailable };
  };
  const pendingPermissions = async (value: string | undefined): Promise<{ items: PermissionRequest[]; unavailable: string[] }> => {
    if (owner) return { items: await client.call('permissions.list', value === undefined ? {} : { threadId: here(value) }), unavailable: [] };
    if (value !== undefined) return { items: named(targetOf(value).machine, (await residentDetail(value)).permissions), unavailable: [] };
    const { details, unavailable } = await residentPending(row => row.permissions > 0);
    return { items: details.flatMap(detail => named(detail.thread.machine, detail.permissions)), unavailable };
  };

  switch (command) {
    case 'threads': {
      if (rest.length > 1) throw new Usage('threads lists with no more words; threads find <words> searches');
      const project = parsed.project;
      if (owner) {
        const rows = await ownerRows(project, parsed.archived);
        print(rows.length === 0 ? ['threads: none'] : rows.map(listLine), rows);
        return;
      }
      const bot = await client.call('agents.snapshot', { threadId }).catch(() => null);
      if (bot !== null && bot.profiles.length > 0) {
        const listed = await botRows(client, threadId, bot.watches, project, parsed.archived);
        const lines = [...listed.rows.map(listLine), ...listed.desk.map(deskLine)];
        print([...(lines.length === 0 ? ['threads: none'] : lines), ...listed.unavailable.map(reason => `unavailable: ${reason}`)], listed);
        return;
      }
      if (parsed.archived) {
        const rows = await client.call('collaboration.archived', { threadId });
        const shown = project === undefined ? rows : rows.filter(row => row.project?.toLowerCase() === project.toLowerCase());
        print(shown.length === 0 ? ['threads: none'] : shown.map(listLine), shown);
        return;
      }
      const [{ self }, result] = await Promise.all([client.call('collaboration.get', { threadId }), client.call('collaboration.directory', { threadId })]);
      const shown = project === undefined ? result.agents : result.agents.filter(contact => contact.project?.toLowerCase() === project.toLowerCase());
      const now = Date.now();
      const lines = shown.map(contact => contactLine(contact, self.coreId, now, false));
      if (lines.length === 0) lines.push(project === undefined ? NO_CONTACT : `no thread you may reach is in a project named ${project}`);
      else if (shown.some(contact => inactiveContact(contact, now))) lines.push(INACTIVE_CONTACT_WARNING);
      print([...lines, ...result.unavailable.map(name => `unavailable: ${name}`)], { ...result, agents: shown });
      return;
    }
    case 'thread': {
      const action = want(0, `one of ${THREAD_ACTIONS.join(', ')} or move`);
      if (action === 'deleted') {
        ownerOnly('listing deleted conversations');
        if (rest.length > 1) throw new Usage('thread deleted takes no arguments');
        const rows = await client.call('threads.deleted', {});
        print(rows.length ? rows.map(row => `${row.id} ${JSON.stringify(row.title)} deleted ${new Date(row.deletedAt).toISOString()}`) : ['deleted conversations: none'], rows);
        return;
      }
      if (action === 'restore') {
        ownerOnly('restoring a deleted conversation');
        if (rest.length > 2) throw new Usage('thread restore takes one id');
        const target = here(want(1, 'an id from boite thread deleted'));
        const restored = await client.call('threads.restore', { threadId: target });
        print([`restored: ${target}`], restored);
        return;
      }
      const now = parsed.now === true;
      if (action === 'done' && rest.length === 1) {
        if (owner) throw new Usage('thread done needs a thread id (boite threads lists them)');
        const done = await client.call('agent.done', { threadId, ...(now ? { now } : {}) });
        print([doneLine(done, now)], done);
        return;
      }
      if (action === 'move') {
        const project = want(1, 'a project');
        const value = want(2, 'a thread id');
        if (owner) {
          const projects = await client.call('projects.list', {});
          const moved = await client.call('threads.move', { threadId: here(value), projectId: projectOf(projects, project).id });
          print([`moved: ${moved.id}`, `project: ${projectOf(projects, project).name}`, `cwd: ${moved.cwd}`], moved);
        } else {
          // On another machine, the project is one of the bot's projects there.
          const { target, machine } = targetOf(value);
          const result = await client.call('resident.act', { threadId, target, action: 'move', project, ...machineOf(machine) });
          print([threadLine(result.thread)], result);
        }
        return;
      }
      const value = want(1, 'a thread id (boite threads lists them)');
      const { target, machine } = owner ? { target: here(value), machine: undefined } : targetOf(value);
      const remote = machineOf(machine);
      if (action === 'show') {
        if (owner) {
          const thread = await ownerThread(target);
          const [projects, questions, permissions, page] = await Promise.all([
            client.call('projects.list', {}), client.call('questions.list', { threadId: target }), client.call('permissions.list', { threadId: target }),
            client.call('threads.get', { threadId: target, limit: 20, compactTools: true, compactFiles: true, compactImages: true }),
          ]);
          const last = page.messages.findLast(message => message.role === 'assistant'
            && message.parts.some(part => part.type === 'text' && part.text.trim()));
          const answer = last?.parts.flatMap(part => part.type === 'text' ? [part.text] : []).join('\n').trim() || null;
          const detail = { thread: ownerRow(thread, projects, questions, permissions), questions, permissions, lastAnswer: answer && answer.length > 4000 ? `${answer.slice(0, 3900)}\n[Truncated.]` : answer, wake: thread.wake ?? null };
          print([threadLine(detail.thread), `cwd: ${thread.cwd}`, ...wakeLines(detail.wake), ...questions.flatMap(questionLines), ...permissions.map(permissionLine), `last answer: ${detail.lastAnswer ?? '(none)'}`], detail);
        } else {
          // Only a personal mochi's view names it. The Contacts mochi drives the threads it started all the same, and a refusal means the thread is a contact's.
          const personal = (await client.call('resident.view', { threadId })).agentId !== null;
          const found = personal ? await client.call('resident.thread', { threadId, target, ...remote })
            : machine === undefined ? await client.call('resident.thread', { threadId, target }).catch(() => null) : null;
          if (found === null) {
            const detail = await contactDetail(value);
            print([contactLine(detail.contact, detail.selfCore), `last answer: ${detail.lastAnswer ?? '(none)'}`], { contact: detail.contact, lastAnswer: detail.lastAnswer });
            return;
          }
          // The JSON carries the same `<machine>/<thread-id>` the text prints, so `boite answer` takes either.
          const detail = { ...found, questions: named(machine, found.questions), permissions: named(machine, found.permissions) };
          print([threadLine(detail.thread), ...wakeLines(detail.wake), ...detail.questions.flatMap(questionLines), ...detail.permissions.map(permissionLine), `last answer: ${detail.lastAnswer ?? '(none)'}`], detail);
        }
        return;
      }
      if (action === 'send') {
        const text = requiredText(rest, 2, 'thread send needs a text after the thread id');
        if (owner) {
          const clientRequestId = parsed.requestId ?? crypto.randomUUID();
          const params = { threadId: target, prompt: text, clientRequestId };
          const result = await client.call('composer.enqueue', params).catch(async (error: unknown): Promise<RpcResult<'composer.enqueue'>> => {
            if (!isMethodNotFound(error)) throw error;
            const turn = await client.call('turns.start', params);
            return { requestId: clientRequestId, status: 'sent', turnId: turn.id };
          });
          print([`request: ${result.requestId}`, `status: ${result.status}`, ...(result.turnId ? [`turn: ${result.turnId}`] : []),
            ...(result.reason ? [result.reason] : [])], result);
        } else if (machine !== undefined) {
          // That machine checks the thread is one of the bot's projects there and marks the message as the bot's.
          const letter = await client.call('resident.send', { threadId, machine, target, text, requestId: parsed.requestId ?? crypto.randomUUID() });
          print([`message: ${letter.id}`, `status: ${letter.status}`, 'as: a personal mochi', 'Only a started, entrusted or watched thread wakes you. Do not poll.'], letter);
        } else {
          const self = (await client.call('collaboration.get', { threadId })).self;
          const letter = await client.call('collaboration.send', { threadId, to: { coreId: self.coreId, threadId: target }, text, requestId: parsed.requestId ?? crypto.randomUUID() });
          print(letter.origin === 'resident'
            ? [`message: ${letter.id}`, `status: ${letter.status}`, 'as: a personal mochi', 'Only a started, entrusted or watched thread wakes you. Do not poll.']
            : [`message: ${letter.id}`, `status: ${letter.status}`, 'as: agent', 'Its answer comes back as an agent message; do not poll.'], letter);
        }
        return;
      }
      if (action === 'recover') {
        const recovery = want(2, 'check, worktree or folder');
        if (recovery !== 'check' && recovery !== 'worktree' && recovery !== 'folder') throw new Usage(`thread recover: ${recovery} is not check, worktree or folder`);
        const project = recovery === 'folder' ? requiredText(rest, 3, 'thread recover <id> folder needs the project to work in') : undefined;
        if (recovery !== 'folder' && rest.length > 3) throw new Usage(`thread recover ${recovery} takes no project`);
        if (owner) {
          const projects = await client.call('projects.list', {});
          const thread = await client.call('threads.recoverFolder', { threadId: target, action: recovery, ...(project === undefined ? {} : { projectId: projectOf(projects, project).id }) });
          print([`thread: ${thread.id}`, ...recoveredLines(thread.folderGone?.path ?? null, thread.cwd)], thread);
        } else {
          const result = await client.call('resident.act', { threadId, target, action: 'recover', recovery, ...(project === undefined ? {} : { project }), ...remote });
          print([threadLine(result.thread), ...recoveredLines(result.thread.folderGone ?? null, null)], result);
        }
        return;
      }
      if (action === 'rename') {
        const title = requiredText(rest, 2, 'thread rename needs a title after the thread id');
        if (owner) {
          const thread = await client.call('threads.update', { threadId: target, title });
          print([`renamed: ${thread.id} ${JSON.stringify(thread.title)}`], thread);
        } else {
          const result = await client.call('resident.act', { threadId, target, action: 'rename', title, ...remote });
          print([threadLine(result.thread)], result);
        }
        return;
      }
      if (action !== 'stop' && action !== 'done' && action !== 'archive' && action !== 'unarchive' && action !== 'remove') throw new Usage(`thread: unknown action ${action}`);
      if (!owner && action === 'done' && target === threadId && machine === undefined) {
        const done = await client.call('agent.done', { threadId, ...(now ? { now } : {}) });
        print([doneLine(done, now)], done);
        return;
      }
      if (now) throw new Usage('thread done --now is for an agent\'s own thread: boite thread done --now');
      if (!owner) {
        if (action === 'remove') ownerOnly('deleting a thread');
        if (action === 'unarchive' && (await client.call('resident.view', { threadId })).agentId === null) {
          if (machine !== undefined) throw new Usage('thread unarchive needs a local id from boite threads --archived');
          // As in `thread show`: the Contacts mochi reopens a thread it started, and any other conversation the ones it reaches.
          const started = await client.call('resident.act', { threadId, target, action }).catch(() => null);
          if (started === null) {
            const result = await client.call('collaboration.unarchive', { threadId, target: threadArgument(target) });
            print([`unarchived: ${result.id}`], result);
          } else print([threadLine(started.thread)], started);
          return;
        }
        const result = await client.call('resident.act', { threadId, target, action: action as Exclude<typeof action, 'remove'>, ...remote });
        print([threadLine(result.thread)], result);
        return;
      }
      if (action === 'stop') {
        const result = await client.call('turns.stop', { threadId: target });
        print([
          `stopped: ${result.stopped ? 'yes' : 'no, nothing was running'}`,
          ...(result.pending ? [`stops awaiting another machine: ${result.pending}`] : []),
        ], result);
      } else if (action === 'done') {
        const thread = await client.call('threads.archive', { threadId: target, archived: true, onlyIfIdle: true });
        print([`done: ${thread.id}`], thread);
      } else if (action === 'remove') {
        const result = await client.call('threads.remove', { threadId: target });
        print([`removed: ${target}`], result);
      } else {
        const thread = await client.call('threads.archive', { threadId: target, archived: action === 'archive' });
        print([`${action}d: ${thread.id}`, ...(thread.pendingRemoteStops ? [`stops awaiting another machine: ${thread.pendingRemoteStops}`] : [])], thread);
      }
      return;
    }
    case 'questions': {
      const { items, unavailable } = await pendingQuestions(rest[0]);
      // A bot's JSON across its machines names those it could not read, so an empty list is never taken for none pending.
      print([...(items.length === 0 ? ['questions: none'] : items.flatMap(questionLines)), ...unavailable.map(reason => `unavailable: ${reason}`)], owner || rest[0] !== undefined ? items : { questions: items, unavailable });
      return;
    }
    case 'answer': {
      const value = want(0, 'a thread id');
      const questionId = want(1, 'a question id (boite questions lists them)');
      const question = (await pendingQuestions(value)).items.find(pending => pending.id === questionId);
      if (!question) throw new Error(`no pending question ${questionId} in ${value}`);
      const { target, machine } = owner ? { target: here(value), machine: undefined } : targetOf(value);
      if (parsed.skip) {
        if (parsed.answerText !== undefined) throw new Usage('answer --skip takes no --text');
        if (owner) await client.call('questions.skip', { threadId: target, questionId });
        else await client.call('resident.answer', { threadId, target, questionId, optionIds: [], skip: true, ...machineOf(machine) });
        print([`skipped: ${questionId}`], { ok: true });
        return;
      }
      const words = rest.slice(2);
      if (words.length === 0 && parsed.answerText === undefined) throw new Usage('answer needs option ids, labels or text after the question id');
      const answer = answerOf(question, words, parsed.answerText);
      if (owner) await client.call('questions.answer', { threadId: target, questionId, ...answer });
      else await client.call('resident.answer', { threadId, target, questionId, ...answer, ...machineOf(machine) });
      print([`answered: ${questionId}`], { ok: true, ...answer });
      return;
    }
    case 'permissions': {
      const { items, unavailable } = await pendingPermissions(rest[0]);
      print([...(items.length === 0 ? ['permissions: none'] : items.map(permissionLine)), ...unavailable.map(reason => `unavailable: ${reason}`)], owner || rest[0] !== undefined ? items : { permissions: items, unavailable });
      return;
    }
    case 'allow':
    case 'deny': {
      const target = want(0, 'a thread id');
      const requestId = want(1, 'a request id (boite permissions lists them)');
      ownerOnly('deciding a tool permission');
      if (!(await pendingPermissions(target)).items.some(request => request.id === requestId)) throw new Error(`no pending permission ${requestId} in ${target}`);
      await client.call('permissions.answer', { requestId, decision: command });
      print([`${command === 'allow' ? 'allowed' : 'denied'}: ${requestId}`], { ok: true });
      return;
    }
    case 'projects': {
      const query = requiredText(rest, 1, `projects ${rest[0]} needs a project`);
      ownerOnly(`projects ${rest[0]}`);
      const projects = await client.call('projects.list', {});
      const project = projectOf(projects, query);
      if (rest[0] === 'remove') {
        const result = await client.call('projects.remove', { projectId: project.id });
        print([`removed: ${project.name}; its folder stays on disk`], result);
      } else {
        const result = await client.call('projects.archive', { projectId: project.id, archived: rest[0] === 'archive' });
        print([`${rest[0]}d: ${project.name}`], result);
      }
      return;
    }
  }
  throw new Usage(`unknown command ${command}`);
}

/**
 * `thread new` from a terminal, outside any thread: a top-level thread on the
 * selection of `--thread`, else of the project's most recent thread, else of
 * the most recent thread anywhere; `--model` may name another provider.
 * Without an existing thread, pick an available account. The brief is
 * the user's own first prompt.
 */
export async function ownerThreadNew(client: CoreClient, parsed: Parsed, rest: string[], print: Printer, context?: Record<string, unknown>): Promise<void> {
  const query = rest[1];
  if (query === undefined) throw new Usage('thread new needs a project name, id or folder');
  const prompt = requiredText(rest, 2, 'thread new needs a brief after the project');
  const requestId = parsed.requestId ?? crypto.randomUUID();
  if (!/^[A-Za-z0-9_-]{8,128}$/.test(requestId)) throw new Usage('--request-id needs 8 to 128 URL-safe characters');
  const { thread, turn, project } = await client.call('threads.createFromPrompt', {
    project: query, prompt, clientRequestId: requestId, sourceThreadId: parsed.thread, title: parsed.title,
    model: parsed.model, effort: parsed.effort, speed: parsed.speed, ...(parsed.worktree ? { worktree: true } : {}),
    ...(context === undefined ? {} : { context: context as RpcParams<'threads.createFromPrompt'>['context'] }),
  });
  print([`thread: ${thread.id}`, `title: ${thread.title}`, `project: ${project}`, `cwd: ${thread.cwd}`, `agent: ${thread.providerId} ${thread.model ?? 'default'}`, `turn: ${turn.id}`], { thread, turn });
}
