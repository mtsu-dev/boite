/**
 * A mochi's notebooks and `boite mochi recall`, as the core answers them
 * (`agents/notebooks.ts`, `agents/recall.ts`): the same names, caps and
 * placement. The fake keeps its notebooks in memory and recalls from them
 * alone: it has no earlier conversation or desk answer to search.
 */
import {
  AGENT_NOTE_MAX, AGENT_NOTEBOOK_MAX, AGENT_NOTEBOOKS_MAX, AGENT_RECALL_DEFAULT, AGENT_RECALL_MAX, gradeMessage, memoryHeading, messageSearchTerms, notebookName, placeMemoryNote,
  type AgentNotebook, type AgentNotebookText, type AgentRecallHit, type RpcParams, type RpcResult,
} from '@boite/contracts';

interface Page { text: string; updatedAt: number }

export class FakeNotebooks {
  readonly #books = new Map<string, Map<string, Page>>();
  readonly #folder: (agentId: string) => string;
  readonly #refuse: (message: string) => never;
  /** The lines of the mochi's archive: its closed open items (fake-client/open-items.ts). */
  readonly #archive: (agentId: string) => readonly string[];
  constructor(folder: (agentId: string) => string, refuse: (message: string) => never, archive: (agentId: string) => readonly string[] = () => []) {
    this.#folder = folder;
    this.#refuse = refuse;
    this.#archive = archive;
  }

  #book(agentId: string): Map<string, Page> {
    let book = this.#books.get(agentId);
    if (!book) this.#books.set(agentId, book = new Map());
    return book;
  }
  #name(raw: string): string {
    const checked = notebookName(raw);
    if ('refused' in checked) this.#refuse(checked.refused);
    return checked.name;
  }
  #entry(agentId: string, name: string, page: Page): AgentNotebook {
    const first = page.text.split('\n').find(line => line.trim())?.trim() ?? '';
    const about = /^#{1,6}\s+(.*)$/.exec(first)?.[1]?.replace(new RegExp(`^${name}[:\\s-]*`, 'i'), '').trim() ?? '';
    return { name, about, characters: page.text.length, path: `${this.#folder(agentId)}/${name}.md`, updatedAt: page.updatedAt };
  }

  list(agentId: string): RpcResult<'agents.notebooks.list'> {
    const book = this.#book(agentId);
    return { folder: this.#folder(agentId), notebooks: [...book.keys()].sort().map(name => this.#entry(agentId, name, book.get(name)!)) };
  }

  get(agentId: string, params: Pick<RpcParams<'agents.notebook.get'>, 'name'>): AgentNotebookText {
    const name = this.#name(params.name);
    const page = this.#book(agentId).get(name);
    if (!page) this.#refuse(`no notebook ${name}; boite mochi memory lists yours`);
    return { ...this.#entry(agentId, name, page), text: page.text };
  }

  note(agentId: string, params: RpcParams<'agents.notebook.note'>): RpcResult<'agents.notebook.note'> {
    const name = this.#name(params.name);
    const line = params.text.trim().replace(/\s*\n\s*/g, ' ');
    if (!line || line.length > AGENT_NOTE_MAX) this.#refuse(`text: expected 1 to ${AGENT_NOTE_MAX} characters`);
    const book = this.#book(agentId);
    const existing = book.get(name);
    if (!existing && book.size >= AGENT_NOTEBOOKS_MAX) this.#refuse(`${AGENT_NOTEBOOKS_MAX} notebooks, the most a mochi keeps; note this in one of them or merge two`);
    const entry = `- ${new Date().toISOString().slice(0, 10)} ${line}`;
    const base = existing?.text ?? `# ${name}${params.about?.trim() ? `: ${params.about.trim()}` : ''}\n`;
    const title = params.section?.trim().replace(/^#+\s*/, '');
    let text: string;
    if (title && params.replace === undefined && memoryHeading(base.split('\n'), title) < 0) text = `${base.trimEnd()}\n\n## ${title}\n${entry}\n`;
    else if (params.replace === undefined && params.section === undefined) text = `${base}${existing ? '' : '\n'}${entry}\n`;
    else {
      const placed = placeMemoryNote(base, entry, { ...(params.replace === undefined ? {} : { replace: params.replace }), ...(params.section === undefined ? {} : { section: params.section }) }, `notebooks/${name}.md`, `boite mochi memory --domain ${name}`);
      if ('refused' in placed) this.#refuse(`${placed.field}: ${placed.refused}`);
      text = placed.memory;
    }
    if (text.length > AGENT_NOTEBOOK_MAX) this.#refuse(`notebooks/${name}.md would hold ${text.length} of ${AGENT_NOTEBOOK_MAX} characters; rewrite it shorter or move part of it to another notebook`);
    const page = { text, updatedAt: Date.now() };
    book.set(name, page);
    return { ...this.#entry(agentId, name, page), text, created: !existing };
  }

  recall(agentId: string, params: Pick<RpcParams<'agents.memory.recall'>, 'query' | 'limit'>): RpcResult<'agents.memory.recall'> {
    const terms = messageSearchTerms(params.query);
    if (!terms.length) this.#refuse('query: expected at least one word of letters or digits');
    const limit = Math.min(Math.max(1, params.limit ?? AGENT_RECALL_DEFAULT), AGENT_RECALL_MAX);
    const hitsOf = (lines: readonly string[], source: 'notebook' | 'archive', where: string): AgentRecallHit[] => lines.flatMap(line => {
      const grade = line.trim() ? gradeMessage(line, terms) : null;
      const day = /\b(\d{4}-\d{2}-\d{2})\b/.exec(line)?.[1];
      return grade ? [{ source, where, at: day ? Date.parse(`${day}T00:00:00Z`) : null, ...grade }] : [];
    });
    const hits: AgentRecallHit[] = [
      ...[...this.#book(agentId)].flatMap(([name, page]) => hitsOf(page.text.split('\n'), 'notebook', name)),
      ...hitsOf(this.#archive(agentId), 'archive', 'memories-archive.md'),
    ].sort((a, b) => b.score - a.score || (b.at ?? 0) - (a.at ?? 0));
    return { query: params.query.trim(), hits: hits.slice(0, limit), more: Math.max(0, hits.length - limit) };
  }
}
