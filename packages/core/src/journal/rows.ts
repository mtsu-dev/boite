import type { Account, Message, MessagePart, MessageRole, Project, ProcessRecord, ThreadSummary, Turn, Usage } from '@boite/contracts';

// The rows of the projection tables and what each becomes on the wire.

export interface ProjectRow {
  id: string;
  name: string;
  path: string;
  created_at: number;
  /** Absent from a row read before schema 21. */
  archived?: number;
  worktree_default?: number;
  /** When `projects.remove` took it out of the lists; null while it is listed. */
  removed_at?: number | null;
}

/** A row of `project_icons` without its bytes. */
export interface ProjectIconRow {
  kind: 'image' | 'tech' | 'none';
  tech: string | null;
  version: string | null;
}

export interface ThreadRow {
  done_at?: number | null;
  archived_at?: number | null;
  fork_origin?: string | null;
  parent_thread_id: string | null;
  parent_is_bot?: number;
  incognito_parent?: number;
  context_mode?: string | null;
  last_user_message_at?: number | null;
  id: string;
  project_id: string | null;
  agent_session_id?: string | null;
  team_id?: string | null;
  debate_id?: string | null;
  title: string;
  title_source: string;
  title_state?: string | null;
  incognito?: number | null;
  provider_id: string;
  account_id: string;
  model: string | null;
  effort: string | null;
  speed: string | null;
  cwd: string;
  branch: string | null;
  branch_naming_pending?: number;
  worktree_start?: string | null;
  permission_mode: string;
  status: string;
  unread: number;
  first_unread_message_id?: string | null;
  interruption_read_at?: number | null;
  agent_done_at?: number | null;
  archived: number;
  pinned: number;
  session_id: string | null;
  session_generation: number;
  selection_version: number;
  session_resume_at?: string | null;
  context: string | null;
  prompt_cache: string | null;
  created_at: number;
  updated_at: number;
}

export interface TurnRow {
  id: string;
  thread_id: string;
  status: string;
  queued_at: number;
  started_at: number | null;
  finished_at: number | null;
  usage: string | null;
  error: string | null;
  execution: string | null;
  checkpoint?: string | null;
  queue_hold?: string | null;
  agent_totals?: string | null;
  quiet?: number | null;
  switched?: string | null;
  waited?: number | null;
}

export interface MessageRow {
  id: string;
  thread_id: string;
  turn_id: string;
  role: string;
  parts: string;
  state: string;
  created_at: number;
}

export interface ProcessRow {
  pid: number;
  thread_id: string;
  parent_pid: number | null;
  exe: string;
  command_line: string | null;
  started_at: number;
  exited_at: number | null;
  exit_code: number | null;
  cpu_ms: number | null;
  peak_memory_bytes: number | null;
  io_bytes: number | null;
}

export interface AccountRow {
  id: string;
  provider_id: string;
  label: string;
  isolation_dir: string | null;
  status: string;
  identity: string | null;
  created_at: number;
}

export function parseJson<T>(text: string, location: string): T {
  try {
    return JSON.parse(text) as T;
  } catch {
    throw new Error(`invalid JSON in ${location}`);
  }
}

export function toProject(row: ProjectRow): Project {
  return { id: row.id, name: row.name, path: row.path, createdAt: row.created_at, ...(row.archived ? { archived: true } : {}), ...(row.worktree_default ? { worktreeDefault: true } : {}) };
}

export function toThread(row: ThreadRow): ThreadSummary {
  return {
    ...(row.fork_origin ? { forkOrigin: parseJson<ThreadSummary['forkOrigin']>(row.fork_origin, `threads.fork_origin of ${row.id}`) } : {}),
    ...(row.parent_thread_id ? { parentThreadId: row.parent_thread_id } : {}),
    ...(row.parent_is_bot === 1 ? { parentIsBot: true as const } : {}),
    ...(row.incognito_parent === undefined ? {} : { incognitoParent: row.incognito_parent === 1 }),
    ...(row.context_mode ? { contextMode: parseJson<ThreadSummary['contextMode']>(row.context_mode, `threads.context_mode of ${row.id}`) } : {}),
    lastUserMessageAt: row.last_user_message_at ?? null,
    id: row.id,
    projectId: row.project_id,
    ...(row.agent_session_id ? { agentSessionId: row.agent_session_id } : {}),
    ...(row.team_id ? { teamId: row.team_id } : {}),
    ...(row.debate_id ? { councilId: row.debate_id } : {}),
    ...(row.incognito ? { incognito: true as const } : {}),
    title: row.title,
    titleSource: row.title_source as ThreadSummary['titleSource'],
    ...(row.title_state ? { titleState: parseJson<ThreadSummary['titleState']>(row.title_state, `threads.title_state of ${row.id}`) } : {}),
    providerId: row.provider_id,
    accountId: row.account_id,
    model: row.model,
    effort: row.effort,
    speed: row.speed,
    cwd: row.cwd,
    branch: row.branch,
    branchNamingPending: row.branch_naming_pending === 1,
    ...(row.worktree_start ? { worktreeStart: parseJson<ThreadSummary['worktreeStart']>(row.worktree_start, 'threads.worktree_start') } : {}),
    permissionMode: row.permission_mode as ThreadSummary['permissionMode'],
    status: row.status as ThreadSummary['status'],
    unread: row.unread !== 0,
    ...(row.unread && row.first_unread_message_id ? { firstUnreadMessageId: row.first_unread_message_id } : {}),
    ...(row.interruption_read_at != null ? { interruptionReadAt: row.interruption_read_at } : {}),
    archived: row.archived !== 0,
    ...(row.done_at != null ? { doneAt: row.done_at } : {}),
    ...(row.agent_done_at != null ? { agentDoneAt: row.agent_done_at } : {}),
    ...(row.archived !== 0 && row.archived_at != null ? { archivedAt: row.archived_at } : {}),
    pinned: row.pinned !== 0,
    sessionId: row.session_id,
    ...(row.session_resume_at ? { sessionResumeAt: row.session_resume_at } : {}),
    sessionGeneration: row.session_generation,
    selectionVersion: row.selection_version,
    load: null,
    context: row.context === null ? null : parseJson<ThreadSummary['context']>(row.context, `threads.context of ${row.id}`),
    promptCache: row.prompt_cache === null ? null : parseJson<ThreadSummary['promptCache']>(row.prompt_cache, `threads.prompt_cache of ${row.id}`),
    createdAt: row.created_at,
    updatedAt: row.updated_at,
  };
}

export function toTurn(row: TurnRow): Turn {
  return {
    id: row.id,
    threadId: row.thread_id,
    status: row.status as Turn['status'],
    queuedAt: row.queued_at,
    startedAt: row.started_at,
    finishedAt: row.finished_at,
    usage: row.usage === null ? null : parseJson<Usage>(row.usage, `turns.usage row ${row.id}`),
    error: row.error,
    ...(row.execution === null ? {} : { execution: parseJson<NonNullable<Turn['execution']>>(row.execution, `turns.execution of ${row.id}`) }),
    ...(row.checkpoint ? { checkpoint: parseJson<NonNullable<Turn['checkpoint']>>(row.checkpoint, `turns.checkpoint of ${row.id}`) } : {}),
    ...(row.queue_hold ? { queueHold: parseJson<NonNullable<Turn['queueHold']>>(row.queue_hold, `turns.queue_hold of ${row.id}`) } : {}),
    ...(row.agent_totals ? { agentTotals: parseJson<NonNullable<Turn['agentTotals']>>(row.agent_totals, `turns.agent_totals of ${row.id}`) } : {}),
    ...(row.quiet ? { quiet: true as const } : {}),
    ...(row.switched ? { switched: parseJson<NonNullable<Turn['switched']>>(row.switched, `turns.switched of ${row.id}`) } : {}),
    ...(row.waited ? { waited: row.waited } : {}),
  };
}

export function toMessage(row: MessageRow): Message {
  return {
    id: row.id,
    threadId: row.thread_id,
    turnId: row.turn_id,
    role: row.role as MessageRole,
    parts: parseJson<MessagePart[]>(row.parts, `messages.parts row ${row.id}`),
    state: row.state as Message['state'],
    createdAt: row.created_at,
  };
}

export function toProcess(row: ProcessRow): ProcessRecord {
  return {
    pid: row.pid,
    parentPid: row.parent_pid,
    threadId: row.thread_id,
    exe: row.exe,
    commandLine: row.command_line,
    startedAt: row.started_at,
    exitedAt: row.exited_at,
    exitCode: row.exit_code,
    cpuMs: row.cpu_ms,
    peakMemoryBytes: row.peak_memory_bytes,
    ioBytes: row.io_bytes,
  };
}

export function toAccount(row: AccountRow): Account {
  return {
    id: row.id,
    providerId: row.provider_id,
    label: row.label,
    isolationDir: row.isolation_dir,
    status: row.status as Account['status'],
    identity: row.identity,
    createdAt: row.created_at,
  };
}
