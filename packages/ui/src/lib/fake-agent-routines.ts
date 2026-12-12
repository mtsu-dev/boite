/*
 * The checks the core's routine save makes before it writes anything, for the
 * in-memory agents (`fake-agents.ts`): the field caps and the morning brief's mark.
 */

import { agentMorningRoutine, AGENT_ROUTINE_CHECK_MAX, AGENT_ROUTINE_NAME_MAX, AGENT_ROUTINE_PROMPT_MAX, AGENT_ROUTINES_MAX, spentAgentRoutine, type AgentProfile, type AgentRoutine, type RpcParams } from '@boite/contracts';

type Refuse = (message: string) => never;
type RoutineSave = RpcParams<'agents.routine.save'>;

/**
 * The core's caps: a name of 80 characters, a prompt of 4,000, a check command
 * of 2,000 at most. A check that changed forgets what it printed last.
 */
export function routineFields(value: RoutineSave['value'], previous: AgentRoutine | undefined, refuse: Refuse): { check: string | null; checkSeen: string | null } {
  if (value.name.length > AGENT_ROUTINE_NAME_MAX || !value.name.trim()) refuse(`name: expected 1 to ${AGENT_ROUTINE_NAME_MAX} characters`);
  if (value.prompt.length > AGENT_ROUTINE_PROMPT_MAX || !value.prompt.trim()) refuse(`prompt: expected 1 to ${AGENT_ROUTINE_PROMPT_MAX} characters`);
  const check = value.check?.trim() || null;
  if (check && check.length > AGENT_ROUTINE_CHECK_MAX) refuse(`check: expected at most ${AGENT_ROUTINE_CHECK_MAX} characters`);
  return { check, checkSeen: check && check === (previous?.check ?? null) ? previous?.checkSeen ?? null : null };
}

/**
 * The core's cap of 50 routines an agent, spent single-date ones aside (`spent`:
 * this save keeps a once routine that already ran). Then the morning brief's
 * mark: given once, by the owner, and a mochi asks the owner to turn it on or off.
 */
export function routineRoom(p: RoutineSave, previous: AgentRoutine | undefined, agent: AgentProfile, routines: AgentRoutine[], spent: boolean, refuse: Refuse): void {
  if (!previous || (spentAgentRoutine(previous) && !spent)) {
    const held = routines.filter(r => r.agentId === agent.id && !spentAgentRoutine(r)).length;
    if (held >= AGENT_ROUTINES_MAX) refuse(`routine: ${agent.name} already has ${held} routines, the most an agent may hold is ${AGENT_ROUTINES_MAX}; remove one before adding another`);
  }
  const sentMark = p.value.builtin;
  if (previous?.builtin === 'morning' && p.threadId !== undefined && p.value.enabled !== previous.enabled) refuse(`routine: the user turns the morning brief ${previous.enabled ? 'off' : 'on'}; ask with boite settings mochi request morningBrief ${previous.enabled ? 'off' : '<HH:mm>'} --why <reason>`);
  if (!previous?.builtin && sentMark !== undefined) {
    if (sentMark !== 'morning') refuse('builtin: expected morning');
    if (p.threadId !== undefined) refuse('builtin: only the owner adds the morning brief; ask for it with boite settings mochi request morningBrief <HH:mm> --why <reason>');
    if (agentMorningRoutine(routines, agent.id)) refuse(`builtin: ${agent.name} already has a morning brief`);
  }
}
