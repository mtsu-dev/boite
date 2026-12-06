import type { AgentMergePlan, AgentMergeProblem } from '@boite/contracts';
import { formatTokens } from './format';
import { fill, strings } from './strings';
import { formatMetric } from './usage';

/* What only the merge screen (`AgentMergeDialog`) words: it loads with the screen, not with the app. */

/** "3 projects entrusted to Atelier": the plan's counts in words, "none" for zero. */
export function planLines(plan: AgentMergePlan, name: string): { projects: string; routines: string; triggers: string; threads: string; connectors: string; budget: string } {
  const words = strings.agents.merge;
  const counted = (n: number, one: string, many: string) => n === 0 ? words.none : fill(n === 1 ? one : many, { count: String(n), name });
  return {
    projects: counted(plan.projects, words.projectsOne, words.projectsMany),
    routines: counted(plan.routines, words.routinesOne, words.routinesMany),
    triggers: counted(plan.triggers, words.triggersOne, words.triggersMany),
    threads: counted(plan.threads, words.threadsOne, words.threadsMany),
    connectors: plan.connectors.length ? plan.connectors.join(', ') : words.none,
    budget: plan.budgetUsd === null ? words.budgetNone : fill(words.budget, { amount: formatMetric('cost', plan.budgetUsd) }),
  };
}

/** What keeps the checked mochis from merging, in words. */
export function problemText(problem: AgentMergeProblem): string {
  const words = strings.agents.merge.problems;
  if (problem.kind === 'rights') return fill(words.rights, { list: strings.agentRights[problem.list], count: String(problem.lines), max: String(problem.max) });
  if (problem.kind === 'rules') return fill(words.rules, { count: String(problem.characters), max: String(problem.max) });
  return fill(words[problem.kind], { count: String(problem.count), max: String(problem.max) });
}

/** Characters of memory, as the list shows them under a name: "6.2K". */
export function memorySize(characters: number): string {
  return formatTokens(characters);
}
