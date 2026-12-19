import type { AgentProfile, Project, ThreadSummary } from '@boite/contracts';
import type { Machine } from './workspace.svelte';
import type { Store } from './store.svelte';
import { projectName, threadTitle } from './format';
import { BOTS_SECTION, threadGroup, type PaletteItem } from './palette';
import { rowAsks } from './status-order';
import { fill, strings } from './strings';
import type { FieldName } from './palette-search';
import { projectThread } from './thread-rows';
import { threadState } from './thread-state';
import { feedOperation, feedQuestion } from './activity-feed';
import { agentDirectory } from './agent-directory.svelte';

/** What a row or a heading draws beside its words: the thread, its project, its machine. */
export interface Place {
  machine: Machine;
  project: Project | null;
  thread: ThreadSummary | null;
  /** A bot's thread: its picture leads the row. */
  bot?: Pick<AgentProfile, 'id' | 'name' | 'avatar'> | null;
  /** A subagent's parent thread title: the row says whose helper it is. */
  parent?: string | null;
}

/** Every thread under the heading of its state (lib/palette.ts), a bot's under Bots; the list orders and cuts them. */
export function paletteThreads(machines: readonly Machine[], shelved: ReadonlyMap<Store, ThreadSummary[]>, several: boolean) {
  const items: PaletteItem[] = [];
  const places = new Map<string, Place>();
  for (const machine of machines) {
    const live = new Set(machine.store.threads.map(thread => thread.id));
    const every = [...machine.store.threads, ...(shelved.get(machine.store) ?? []).filter(thread => !live.has(thread.id))];
    const projects = new Map(machine.store.projects.map(project => [project.id, project]));
    const byId = new Map(every.map(thread => [thread.id, thread]));
    for (const thread of every) {
      if (thread.incognito) continue;
      const project = thread.projectId ? projects.get(thread.projectId) ?? null : null;
      const id = `thread:${machine.store.threadKey(thread.id)}`;
      const bot = project ? null : agentDirectory(machine.store).ownerOf(thread);
      const botThread = !project && (bot !== null || !!thread.agentSessionId || !!thread.teamId);
      const section = botThread ? BOTS_SECTION : threadGroup(thread, threadState(thread, rowAsks(machine.store, thread.id)));
      const parentThread = thread.parentThreadId ? byId.get(thread.parentThreadId) : undefined;
      const parent = parentThread?.title ?? null;
      places.set(id, { machine, project, thread, bot, parent });
      if (thread.archived && thread.parentThreadId && !projectThread(thread, parentThread)) continue;
      if (botThread && thread.archived) continue;
      const label = bot && thread.agentSessionId ? bot.name : threadTitle(thread);
      const metadata: [FieldName, string | null | undefined][] = [
        ['title', label], ['project', project ? projectName(project) : undefined],
        ['model', machine.store.modelOf(thread)?.name], ['model', thread.model], ['model', thread.providerId],
        ['branch', thread.branch], ['pr', thread.pullRequest ? `#${thread.pullRequest.number}` : undefined],
        ['machine', several ? machine.label : undefined], ['parent', parent],
        ['status', thread.status], ['status', strings.palette.status[thread.status]], ['keywords', bot?.name], ['keywords', bot ? thread.title : undefined],
      ];
      items.push({
        id,
        kind: 'thread',
        label,
        fields: metadata.flatMap(([field, value]) => value ? [{ field, text: value }] : []),
        section,
        at: thread.lastUserMessageAt ?? thread.createdAt
      });
    }
  }
  return { items, places };
}

/** What a Needs you row waits for, in the list's words, with its question or command when the machine holds it. */
export function askOf(place: Place | null): string | null {
  if (!place?.thread) return null;
  const owner = place.machine.store, id = place.thread.id;
  const firstLine = (text: string | null) => text?.split('\n').find(line => line.trim())?.trim() ?? null;
  if (owner.pendingQuestions.some(question => question.threadId === id)) {
    const what = firstLine(feedQuestion(owner, id));
    return what ? fill(strings.palette.asks.questionWhat, { what }) : strings.palette.asks.question;
  }
  if (owner.pendingPermissions.some(permission => permission.threadId === id)) {
    const what = firstLine(feedOperation(owner, id));
    return what ? fill(strings.palette.asks.permissionWhat, { what }) : strings.palette.asks.permission;
  }
  return null;
}
