/**
 * What every pass of a mochi's memory shares, the after-turn memory pass
 * (`memory.ts`) and the nightly tidy (`tidy.ts`): the route it runs on, the
 * tool-free child it runs in, the answer it gives and how that child ends.
 */
import { AGENT_MEMORY_MAX, CONTEXT_TRIMMABLE_PROTOCOLS, defaultTitleModel, TOOL_FREE_CONTEXT } from '@boite/contracts';
import type { AgentProfile, MessagePart, ThreadSummary, Turn } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { ChildRoute } from '../delegation/routes.ts';
import { assertDriverRunnable } from '../drivers/index.ts';
import { modelsFor } from '../threads/selection.ts';
import type { AgentStore } from './store.ts';

/** What a pass aims under: room for the next exchanges before the file meets `AGENT_MEMORY_MAX`. */
export const MEMORY_TARGET = Math.floor(AGENT_MEMORY_MAX * 0.75);

/** The text a message's parts say. */
export const textOf = (parts: readonly MessagePart[]): string => parts.flatMap(p => p.type === 'text' ? [p.text] : []).join('\n');

/** The summary line and the new file a pass answered; `memory` is null when it changed nothing. */
export function parseMemoryAnswer(answer: string): { summary: string | null; memory: string | null } {
  // The last summary line is the answer's own: an answer that repeats the instructions quotes theirs first.
  const summary = [...answer.matchAll(/^\s*SUMMARY:\s*(.+)$/gim)].at(-1)?.[1]?.trim().slice(0, 300) ?? null;
  const open = answer.lastIndexOf('<memory>'), close = answer.lastIndexOf('</memory>');
  if (summary !== null && /^no change\.?$/i.test(summary)) return { summary: null, memory: null };
  if (open < 0 || close < open) return { summary, memory: null };
  const memory = answer.slice(open + '<memory>'.length, close).trim();
  // The instructions' own placeholder is no memory.
  if (!memory || memory === '<the whole new MEMORY.md>') return { summary: null, memory: null };
  return { summary, memory: `${memory}\n` };
}

/** The route a pass runs on: the provider's small model when the agent's policy allows it, else its own. */
export function passRoute(core: Core, store: AgentStore, agent: AgentProfile, id = 'memory', name = 'Memory'): ChildRoute | null {
  const provider = core.providers.get(agent.selection.providerId);
  // Not installed: the agent could not run either, and its status says so.
  if (provider === undefined) return null;
  const small = defaultTitleModel(provider, modelsFor(provider, agent.selection.accountId));
  const base = { id, name, providerId: provider.id, accountId: agent.selection.accountId, effort: null };
  for (const model of [small, agent.selection.model]) {
    if (model && store.resident.allowed(agent.id, { ...agent.selection, model, effort: null }, true)) return { ...base, model };
  }
  return null;
}

/** Throws when the route's driver cannot run: a pass checks before it takes anything. */
export function assertPassRunnable(core: Core, route: ChildRoute): void {
  const provider = core.providers.require(route.providerId);
  assertDriverRunnable(provider.protocol, core.providers.summary(provider.id), core.accounts.require(route.accountId), () => core.providers.launcherScriptOnly(provider.id));
}

/**
 * A child of the agent's thread that runs no tool at all (`TOOL_FREE_CONTEXT`,
 * `dontAsk` or the driver's `plan`) with a token that opens no method; its
 * answer is read by the core alone. `register` runs as it is created.
 */
export function passChild(core: Core, parent: ThreadSummary, route: ChildRoute, title: string, register: (id: string) => void): string {
  const provider = core.providers.require(route.providerId);
  return core.delegation.createChild(parent, route, title, id => {
    register(id);
    core.agents.seal(id);
  }, undefined, false, { contextMode: TOOL_FREE_CONTEXT, permissionMode: CONTEXT_TRIMMABLE_PROTOCOLS.includes(provider.protocol) ? 'dontAsk' : 'plan' });
}

/** A finished pass is history: its thread leaves the agent's team view, archived. */
export function archivePass(core: Core, threadId: string): void {
  const thread = core.journal.getThread(threadId);
  if (!thread || thread.archived) return;
  core.threads.releaseAgent(threadId);
  const now = Date.now();
  const archived = { ...thread, archived: true, archivedAt: now, updatedAt: now };
  core.journal.putThread(archived);
  core.bus.emit('thread.updated', archived);
}

/** The whole answer of a pass's turn: `delegation.result` cuts at 4,000 characters, a memory file runs longer. */
export function passAnswer(core: Core, turn: Turn): string {
  return Array.from(core.journal.walkTurnMessages(turn.threadId, turn.id, { blobs: false })).filter(m => m.role === 'assistant').map(m => textOf(m.parts)).join('\n');
}
