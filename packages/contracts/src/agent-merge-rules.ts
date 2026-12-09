/**
 * The brain rules (AGENTS.md) of mochis being merged, read apart from Boite's
 * start: a marked block (`<!-- name -->` … `<!-- /name -->`) or a section two
 * or more of them hold the same is shared and kept once; the rest is each
 * one's own. The core's merge (`agents/merge.ts`) and the fake client count
 * and write them with the same code.
 */

/** Boite's start of every brain's AGENTS.md, which a merge writes once. */
export const AGENT_BRAIN_RULES = '# Individual brain\n\nKeep reusable procedures in skills/. Durable facts go to MEMORY.md through boite mochi remember.\n';

/** A marked block, `<!-- name -->` … `<!-- /name -->`: the same rules an owner keeps in several brains. */
const MARKED = /<!--\s*([\w.-]+)\s*-->[\s\S]*?<!--\s*\/\1\s*-->/g;

/** Text as two brains are compared: line ends and spaces at the end of a line do not count. */
const sameText = (text: string): string => text.replace(/\r\n?/g, '\n').split('\n').map(line => line.trimEnd()).join('\n').trim();

const listed = (list: readonly string[]): string => list.length < 2 ? list.join('') : `${list.slice(0, -1).join(', ')} and ${list.at(-1)}`;

/** The sections of `text` at its top heading level, headings in code fences aside; what comes before the first one stays apart. */
function sectionsOf(text: string): { head: string; sections: string[] } {
  const lines = text.split('\n');
  let fence: string | null = null;
  const levels = lines.map((line): number | null => {
    const marker = /^\s*(```|~~~)/.exec(line)?.[1];
    if (marker !== undefined) { fence = fence === null ? marker : fence === marker ? null : fence; return null; }
    return fence === null ? /^(#{1,6})\s/.exec(line)?.[1]!.length ?? null : null;
  });
  const found = levels.filter((level): level is number => level !== null);
  if (!found.length) return { head: text, sections: [] };
  const top = Math.min(...found);
  const head: string[] = [];
  const sections: string[][] = [];
  lines.forEach((line, index) => {
    if (levels[index] === top) sections.push([line]);
    else if (sections.length) sections.at(-1)!.push(line);
    else head.push(line);
  });
  return { head: head.join('\n'), sections: sections.map(section => section.join('\n')) };
}

/** Their brain rules, read apart from Boite's start: what two or more of them share, once, and what is each one's own. */
export interface MergedRules<T> {
  /** Marked blocks and sections two or more of them hold the same, in the order they first come, with who holds them. */
  shared: { text: string; names: string[] }[];
  /** Each one's own rules without the shared parts; '' when none is left. */
  own: Map<T, string>;
}

export function mergedRules<T extends { rules: string; agent: { name: string } }>(sources: readonly T[], base: string): MergedRules<T> {
  const owns = sources.map(source => !source.rules.trim() || source.rules === base ? '' : (source.rules.startsWith(base) ? source.rules.slice(base.length) : source.rules).replace(/\r\n?/g, '\n').trim());
  const holders = new Map<string, Set<number>>();
  const hold = (key: string, index: number) => { if (!holders.has(key)) holders.set(key, new Set()); holders.get(key)!.add(index); };
  // Marked blocks first: a block may hold headings of its own.
  const blocks = owns.map(own => [...own.matchAll(MARKED)].map(match => match[0]));
  blocks.forEach((list, index) => { for (const block of list) hold(sameText(block), index); });
  const common = (key: string) => (holders.get(key)?.size ?? 0) > 1;
  const unmarked = owns.map((own, index) => blocks[index]!.reduce((rest, block) => common(sameText(block)) ? rest.replace(block, '') : rest, own));
  const parts = unmarked.map(text => sectionsOf(text));
  parts.forEach((part, index) => { for (const section of part.sections) if (sameText(section)) hold(sameText(section), index); });
  const shared: MergedRules<T>['shared'] = [];
  const seen = new Set<string>();
  const share = (text: string) => {
    const key = sameText(text);
    if (!key || !common(key) || seen.has(key)) return;
    seen.add(key);
    shared.push({ text: key, names: [...holders.get(key)!].sort((a, b) => a - b).map(index => sources[index]!.agent.name) });
  };
  sources.forEach((_, index) => { for (const block of blocks[index]!) share(block); for (const section of parts[index]!.sections) share(section); });
  const own = new Map<T, string>();
  sources.forEach((source, index) => {
    const part = parts[index]!;
    const kept = [part.head, ...part.sections.filter(section => !common(sameText(section)))].join('\n');
    own.set(source, kept.replace(/\n{3,}/g, '\n\n').trim());
  });
  return { shared, own };
}

/** Their rules as the merged AGENTS.md holds them when they fit: Boite's start, what they share under who holds it, then each one's own under its name and domain. */
export interface RulesTogether<T> extends MergedRules<T> {
  /** The shared parts, one heading for each set of mochis that holds them. */
  sharedRules: string;
  /** Each one's own rules under `## Rules <name> kept (domain <slug>)`. */
  ownRules: string;
  /** `base`, then the shared parts, then each one's own. */
  together: string;
  /** Whether `together` is past `max`: each one's own rules then go to the notebook of its domain. */
  split: boolean;
}

export function rulesTogether<T extends { rules: string; agent: { name: string }; slug: string }>(sources: readonly T[], base: string, max: number): RulesTogether<T> {
  const merged = mergedRules(sources, base);
  const groups = new Map<string, { names: string[]; texts: string[] }>();
  for (const part of merged.shared) {
    const key = part.names.join('\n');
    if (!groups.has(key)) groups.set(key, { names: part.names, texts: [] });
    groups.get(key)!.texts.push(part.text);
  }
  const sharedRules = [...groups.values()].map(group => `\n## Rules ${listed(group.names)} shared\n\n${group.texts.join('\n\n')}\n`).join('');
  const ownRules = sources.filter(source => merged.own.get(source)).map(source => `\n## Rules ${source.agent.name} kept (domain ${source.slug})\n\n${merged.own.get(source)}\n`).join('');
  const together = base + sharedRules + ownRules;
  return { ...merged, sharedRules, ownRules, together, split: together.length > max };
}

/**
 * The merged AGENTS.md: their rules together when they fit; past `max`, Boite's start, the shared parts and the
 * notebook each one's own went to (`notebooks`, its domain's or its parts). Past `max` even so, the merge cannot go.
 */
export function mergedRulesFile<T extends { agent: { name: string }; slug: string }>(ruled: RulesTogether<T>, base: string, max: number, notebooks: (source: T) => readonly string[]): string {
  if (!ruled.split) return ruled.together;
  return base + ruled.sharedRules + [
    '', '## Rules of each domain', '',
    `Their own rules came to ${ruled.together.length} characters together, past the ${max} this file may hold, so each one's are whole in the notebook of its domain, section "Brain rules". Read them with \`boite mochi memory --domain <notebook>\` before you act in that domain.`,
    '', ...[...ruled.own].filter(([, own]) => own).map(([source]) => `- ${source.agent.name}'s rules (domain ${source.slug}): notebook ${notebooks(source).join(', ')}`), '',
  ].join('\n');
}

/** The lines of a domain's notebook that hold its mochi's own rules, once they went out of AGENTS.md; none when they did not, or it had none. */
export function domainRulesLines<T extends { agent: { name: string } }>(ruled: RulesTogether<T>, source: T): string[] {
  const rules = ruled.split ? ruled.own.get(source) ?? '' : '';
  return rules ? ['', '## Brain rules', '', `${source.agent.name}'s own rules from its AGENTS.md, whole: follow them when you act in this domain.`, '', rules] : [];
}
