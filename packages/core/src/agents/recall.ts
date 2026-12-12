/**
 * `boite mochi recall <words>`: short dated excerpts of what one mochi once
 * knew, read-only, from its own brain and threads only. Its notebooks and
 * `memories-archive.md` are read line by line here; its earlier conversations
 * and the final answers of the threads on its desk come from the journal's
 * search index, through the journal's reader worker (`recall-scan.ts`).
 *
 * The journal keeps a mochi's thread whole (conversation storage never trims
 * a live thread), so its older conversations are read there; the archive of
 * compacted conversations holds threads that left the journal, which
 * `boite transcripts` reads.
 */
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_RECALL_DEFAULT, AGENT_RECALL_MAX, gradeMessage, messageSearchTerms, type MessageSearchTerm } from '@boite/contracts';
import type { AgentProfile, AgentRecallHit, RpcParams, RpcResult } from '@boite/contracts';
import { HISTORY_START_PREFIX, type HistoryStart } from '../continuation.ts';
import type { Core } from '../core.ts';
import { invalidParams } from '../errors.ts';
import { searchJournalRecall } from '../journal-reads.ts';
import { readBrainFile } from './brain-files.ts';
import { integer, text } from './validation.ts';

/** The file older scoped memories were archived to (`MEMORY_ARCHIVE` in `context.ts`). */
const ARCHIVE = 'memories-archive.md';
const DAY = /\b(\d{4}-\d{2}-\d{2})\b/;
const HEADING = /^#{1,6}\s/;

const dayOf = (line: string): number | null => {
  const day = DAY.exec(line)?.[1];
  const at = day === undefined ? NaN : Date.parse(`${day}T00:00:00Z`);
  return Number.isNaN(at) ? null : at;
};

/** The lines of a brain file every word is in, each dated by its own day or that of the heading above it. */
function fileHits(content: string, terms: readonly MessageSearchTerm[], source: 'notebook' | 'archive', where: string): AgentRecallHit[] {
  const hits: AgentRecallHit[] = [];
  let headingDay: number | null = null;
  for (const line of content.split('\n')) {
    if (HEADING.test(line)) headingDay = dayOf(line);
    const grade = line.trim() ? gradeMessage(line, terms) : null;
    if (grade) hits.push({ source, where, at: dayOf(line) ?? headingDay, ...grade });
  }
  return hits;
}

export async function recall(core: Core, agent: AgentProfile, params: RpcParams<'agents.memory.recall'>, signal?: AbortSignal): Promise<RpcResult<'agents.memory.recall'>> {
  const query = text(params.query, 'query', 500);
  const limit = params.limit === undefined ? AGENT_RECALL_DEFAULT : integer(params.limit, 'limit', 1, AGENT_RECALL_MAX);
  const terms = messageSearchTerms(query);
  if (!terms.length) throw invalidParams('query: expected at least one word of letters or digits');
  const store = core.workforce;
  const brainPath = store.resident.brain(agent.id).path;
  const root = store.resident.brainRoot().path;
  const hits: AgentRecallHit[] = [];
  for (const notebook of store.memory.notebooks.list(brainPath)) {
    const content = store.memory.notebooks.read(brainPath, notebook.name);
    if (content !== null) hits.push(...fileHits(content, terms, 'notebook', notebook.name));
  }
  const archive = join(brainPath, ARCHIVE);
  if (existsSync(archive)) hits.push(...fileHits(readBrainFile(root, archive), terms, 'archive', ARCHIVE));
  const own = store.sessionOf(agent.id)?.threadId ?? null;
  const watches = store.projects.watchesOf(agent.id);
  const titles = new Map<string, string>(watches.map(w => [w.threadId, w.thread.title]));
  // A merged mochi recalls the answers of the mochis it was made of, in their archived conversations.
  for (const old of store.merges.formerThreads(agent.id)) if (!titles.has(old.threadId)) titles.set(old.threadId, old.title);
  const startedAt = own === null ? null : (core.journal.getSetting(`${HISTORY_START_PREFIX}${own}`) as HistoryStart | undefined)?.at ?? null;
  const rows = await searchJournalRecall(core.journal.db, { query, own: own === null ? null : { threadId: own, startedAt }, desk: [...titles.keys()] }, signal);
  for (const row of rows) {
    hits.push(row.own
      ? { source: 'conversation', where: row.threadId, role: row.role, at: row.at, snippet: row.snippet, score: row.score }
      : { source: 'desk', where: row.threadId, ...(titles.has(row.threadId) ? { title: titles.get(row.threadId)! } : {}), role: row.role, at: row.at, snippet: row.snippet, score: row.score });
  }
  hits.sort((a, b) => b.score - a.score || (b.at ?? 0) - (a.at ?? 0));
  return { query, hits: hits.slice(0, limit), more: Math.max(0, hits.length - limit) };
}
