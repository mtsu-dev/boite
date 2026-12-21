import { z } from 'zod';
import type { RpcMethodName, RpcParams, RpcResult } from '@boite/contracts';
import type { CoreClient } from '../client.ts';

export const MCP_MAX_RESULT_BYTES = 256 * 1024;
const id = z.string().min(1).max(200);
const requestId = z.string().min(8).max(128).regex(/^[A-Za-z0-9_-]+$/);
const text = z.string().min(1).max(32_000);
const address = z.strictObject({ coreId: id, threadId: id });
const page = { offset: z.number().int().min(0).max(100_000).default(0), limit: z.number().int().min(1).max(100).default(20) };

/** Fixed inventory: caller input never selects an RPC name or the authenticated source thread. */
export const MCP_TOOLS = {
  boite_thread_model: { method: 'agent.model', description: 'Read or request a future provider/model or effort here or on a reachable local target. Same account. Respect user picks. Never wait for approval. now: your own subagent switches without waiting, its running turn stopped and continued.', schema: z.strictObject({ target: id.optional(), model: z.string().min(1).max(512).optional(), effort: id.optional(), now: z.boolean().optional() }), readOnly: false },
  boite_where: { method: 'agent.where', description: 'Read this authenticated thread, project and working directory.', schema: z.strictObject({}), readOnly: true },
  boite_projects: { method: 'agent.projects', description: 'List registered projects.', schema: z.strictObject(page), readOnly: true },
  boite_capabilities: { method: 'threads.capabilities', description: 'Read implemented and currently available controls for this thread.', schema: z.strictObject({}), readOnly: true },
  boite_contacts: { method: 'collaboration.directory', description: 'List the contacts this thread may reach.', schema: z.strictObject(page), readOnly: true },
  boite_contact_search: { method: 'collaboration.search', description: 'Search the contacts this thread may reach.', schema: z.strictObject({ query: z.string().min(1).max(500), ...page }), readOnly: true },
  boite_contact_read: { method: 'collaboration.read', description: 'Read an authorized contact transcript: the newest entries, 10 by default, a 500-character preview of each, the page within 16,384 characters. When more is true, pass its oldest entry at as before. An entry with next was cut: pass its id as entry and next as offset. On this thread, entry plus tool (a call id) reads that call\'s output.', schema: z.strictObject({ target: address, limit: z.number().int().min(1).max(100).optional(), before: z.number().finite().optional(), entry: z.string().min(1).max(100).optional(), offset: z.number().int().min(0).optional(), tool: z.string().min(1).max(200).optional() }), readOnly: true },
  boite_contact_send: { method: 'collaboration.send', description: 'Send as this thread to an authorized contact, in one to three short lines. Supply a stable requestId for retries.', schema: z.strictObject({ to: address, text, replyTo: id.optional(), requestId }), readOnly: false },
  boite_delegation: { method: 'delegation.get', description: 'Read this thread\'s subagents, their results, profiles and usage.', schema: z.strictObject({}), readOnly: true },
  boite_delegate_models: { method: 'delegation.models', description: 'List provider/model ids, effort and speed. machine selects a group member by name or core id prefix. refresh checks for new models.', schema: z.strictObject({ machine: z.string().min(1).max(128).optional(), refresh: z.boolean().optional() }), readOnly: true },
  boite_delegate_spawn: { method: 'delegation.spawn', description: 'Start one bounded job. Result arrives by message. Use provider/model and speed from boite_delegate_models, defaulting to this model. For machine, use its catalog and project (default same name). Retry with the same requestId.', schema: z.strictObject({ task: text, model: z.string().min(1).max(256).optional(), effort: z.string().min(1).max(32).optional(), speed: z.string().min(1).max(64).optional(), profileId: id.optional(), title: z.string().min(1).max(200).optional(), machine: z.string().min(1).max(128).optional(), project: z.string().min(1).max(4096).optional(), requestId }), readOnly: false },
  boite_delegate_send: { method: 'delegation.send', description: 'Message a child. Retry with the same requestId.', schema: z.strictObject({ toThreadId: id, text, requestId }), readOnly: false },
  boite_delegate_wait: { method: 'delegation.wait', description: 'Wait for direct children (10 min, max 1 h). Cancelling ends only this wait.', schema: z.strictObject({ agentId: id.optional(), timeoutMs: z.number().int().min(0).max(3_600_000).optional() }), readOnly: true },
  boite_delegate_result: { method: 'delegation.result', description: 'Read a completed result by resultRef agentId/turnId. Follow nextOffset in Unicode code points.', schema: z.strictObject({ agentId: id, turnId: id, offset: z.number().int().min(0).optional(), limit: z.number().int().min(1).max(16_000).optional() }), readOnly: true },
  boite_merge_back: { method: 'threads.mergeBack', description: 'Send an explicit summary from this fork back to its recorded source under existing coordination policy. It does not merge files or invent a summary.', schema: z.strictObject({ summary: z.string().min(1).max(4000), requestId }), readOnly: false },
  boite_delegate_stop: { method: 'delegation.stop', description: 'Stop a permitted child or this thread. MCP cancellation never calls this.', schema: z.strictObject({ agentId: id.optional() }), readOnly: false },
  boite_delegate_resume: { method: 'delegation.resume', description: "Continue stopped children, or only agentId, and the workflows a pause or a restart held. Lifts the team's pause when this agent or a restart set it, or after the owner's Stop once they wrote again; refused with the reason otherwise.", schema: z.strictObject({ agentId: id.optional() }), readOnly: false },
  boite_plan_get: { method: 'threads.tasks.get', description: 'Read this thread\'s plan tasks.', schema: z.strictObject({}), readOnly: true },
  boite_plan_set: { method: 'threads.tasks.set', description: 'Replace this thread\'s bounded plan task list.', schema: z.strictObject({ tasks: z.array(z.strictObject({ id, text: z.string().min(1).max(2000), status: z.enum(['pending', 'in_progress', 'completed']) })).max(100) }), readOnly: false },
  boite_settings: { method: 'agent.settings', description: 'Read the Boite settings this agent may ask the user about, with their values, the Settings page each sits on and the name the user\'s app shows; app says the language the user reads Boite in. Experiments of that app come last as experiment.<id>.', schema: z.strictObject({}), readOnly: true },
  boite_settings_request: { method: 'settings.request', description: 'Put a settings card in this thread without stopping: key and value propose a change the user makes in the chat (a switch for true or false, experiment.<id> included), page and section open a Settings page; page plugins with plugin { url, ref? } opens a plugin\'s preview for the user to install or not (a repository URL, its page or owner/repo). machine names another machine of the group for groupThreads or groupBots. reason is what the user reads. The outcome arrives later as a message.', schema: z.strictObject({ reason: z.string().min(1).max(500), key: z.string().min(1).max(64).optional(), value: z.unknown().optional(), machine: z.string().min(1).max(128).optional(), page: z.string().min(1).max(32).optional(), section: z.string().min(1).max(64).optional(), plugin: z.strictObject({ url: z.string().min(1).max(2048), ref: z.string().min(1).max(200).optional() }).optional() }), readOnly: false },
  boite_agent_settings: { method: 'agents.settings.read', description: 'Read a mochi\'s settings a card may change (name, domain, instructions, avatar, status, projects, model, effort, autoMemory, nightlyTidy, eventWakes, addProjects, subagents, dailyBudget) with their choices. agent is its name or id; omitted, the agent whose conversation this is.', schema: z.strictObject({ agent: z.string().min(1).max(160).optional() }), readOnly: true },
  boite_agent_settings_request: { method: 'agents.settings.request', description: 'Put a card in this thread without stopping asking the user to change one setting of a mochi: this conversation\'s own, or another named by agent. name, domain, instructions and avatar take text, status active, paused or archived; projects takes a list of project names, or { add, remove }. reason is what the user reads. The outcome arrives later as a message.', schema: z.strictObject({ reason: z.string().min(1).max(500), key: z.string().min(1).max(64), value: z.unknown(), agent: z.string().min(1).max(160).optional() }), readOnly: false },
  boite_bot_create: { method: 'agents.create', description: 'Ask for the mochi (a persistent agent) the user asked for: it runs with full access, introduces itself and schedules what its instructions call for. Where the machine setting agentBotCreation is ask, this only puts a card in this thread (questionId) and the owner approves or declines it, the outcome arriving later as a message; settings.request with key agentBotCreation and value free asks the owner to let mochis be created at once. Where it is free, the mochi is created at once. model as boite delegate reads it (provider/model, or a unique part such as opus); omitted, this thread\'s own route. projects are project names. Returns the mochi and its conversation thread, or the card.', schema: z.strictObject({ name: z.string().min(1).max(100), domain: z.string().max(500).optional(), instructions: z.string().max(32000).optional(), model: z.string().min(1).max(200).optional(), effort: z.string().min(1).max(64).optional(), projects: z.array(z.string().min(1).max(200)).max(50).optional() }), readOnly: false },
  boite_question: { method: 'questions.ask', description: 'Ask an asynchronous question in this thread; the answer arrives later as a message.', schema: z.strictObject({ text, options: z.array(z.string().min(1).max(500)).max(20).optional(), multiple: z.boolean().optional() }), readOnly: false },
} satisfies Record<string, { method: RpcMethodName; description: string; schema: z.ZodType; readOnly: boolean }>;

type McpToolName = keyof typeof MCP_TOOLS;
export interface McpResult {
  [key: string]: unknown;
  content: { type: 'text'; text: string }[];
  structuredContent: Record<string, unknown>;
  isError?: boolean;
}

export function requireMcpIdentity(client: CoreClient, threadId: string): void {
  if (client.principal !== 'agent' || client.threadId !== threadId || !threadId) {
    throw new Error('boite mcp requires an authenticated thread-bound agent identity');
  }
}

/** Extension point for future waits: cancellation releases this request, never a delegated child. */
export function requestWithCancellation<T>(request: Promise<T>, signal?: AbortSignal): Promise<T> {
  if (!signal) return request;
  if (signal.aborted) return Promise.reject(new Error('MCP request cancelled; submitted work may continue'));
  return new Promise<T>((resolve, reject) => {
    const abort = () => { signal.removeEventListener('abort', abort); reject(new Error('MCP request cancelled; submitted work may continue')); };
    signal.addEventListener('abort', abort, { once: true });
    request.then(resolve, reject).finally(() => signal.removeEventListener('abort', abort));
  });
}

export function boundedMcpResult(value: unknown, isError = false): McpResult {
  let structuredContent: Record<string, unknown> = { result: value, truncated: false };
  let result: McpResult = { content: [{ type: 'text', text: JSON.stringify(structuredContent) }], structuredContent, ...(isError ? { isError: true } : {}) };
  const bytes = Buffer.byteLength(JSON.stringify(result));
  if (bytes > MCP_MAX_RESULT_BYTES) {
    structuredContent = { truncated: true, bytes, maxBytes: MCP_MAX_RESULT_BYTES,
      preview: JSON.stringify(value).slice(0, 4000), next: 'Use a smaller limit and offset/before when supported. This preview is not a complete result; do not repeat mutations to recover output.' };
    result = { content: [{ type: 'text', text: JSON.stringify(structuredContent) }], structuredContent, ...(isError ? { isError: true } : {}) };
  }
  return result;
}

export type McpWaitClientFactory = () => Promise<CoreClient>;

async function dedicatedWait(factory: McpWaitClientFactory, threadId: string, params: RpcParams<'delegation.wait'>, signal?: AbortSignal): Promise<RpcResult<'delegation.wait'>> {
  let connection: CoreClient | null = null;
  const close = () => { const current = connection; connection = null; current?.close(); };
  signal?.addEventListener('abort', close, { once: true });
  try {
    return await requestWithCancellation((async () => {
      connection = await factory();
      try {
        if (signal?.aborted) throw new Error('MCP wait cancelled before submission');
        requireMcpIdentity(connection, threadId);
        return await connection.call('delegation.wait', params);
      } finally { close(); }
    })(), signal);
  } finally { signal?.removeEventListener('abort', close); close(); }
}

export async function dispatchMcpTool(client: CoreClient, threadId: string, name: string, input: unknown, signal?: AbortSignal, waitClientFactory?: McpWaitClientFactory): Promise<McpResult> {
  requireMcpIdentity(client, threadId);
  if (!Object.hasOwn(MCP_TOOLS, name)) throw new Error(`unknown Boite MCP tool ${name}`);
  if (signal?.aborted) throw new Error('MCP request cancelled before submission');
  const tool = MCP_TOOLS[name as McpToolName];
  const params = tool.schema.parse(input ?? {}) as Record<string, unknown>;
  const listing = name === 'boite_projects' || name === 'boite_contacts' || name === 'boite_contact_search';
  const offset = listing ? params.offset : undefined;
  const rpcInput = { ...params };
  if (listing) delete rpcInput.offset;
  if (name === 'boite_projects' || name === 'boite_contacts' || name === 'boite_contact_search') delete rpcInput.limit;
  const sourceParams = { ...rpcInput, threadId } as RpcParams<typeof tool.method>;
  const result = name === 'boite_delegate_wait'
    ? await dedicatedWait(waitClientFactory ?? (() => { throw new Error('dedicated MCP wait connection is unavailable'); }), threadId, sourceParams as RpcParams<'delegation.wait'>, signal)
    : await requestWithCancellation(client.call(tool.method, sourceParams), signal);
  let value: unknown = result;
  if (typeof offset === 'number') {
    const limit = Number(params.limit);
    const items = Array.isArray(result) ? result : name === 'boite_contacts'
      ? (result as RpcResult<'collaboration.directory'>).agents : (result as RpcResult<'collaboration.search'>).matches;
    value = { items: items.slice(offset, offset + limit), unavailable: Array.isArray(result) ? [] : (result as RpcResult<'collaboration.directory'>).unavailable,
      page: { offset, limit, total: items.length, nextOffset: offset + limit < items.length ? offset + limit : null } };
  }
  return boundedMcpResult(value);
}
