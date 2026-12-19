/** Maximum characters stored for a single editable instruction block. */
export const BOITE_INSTRUCTION_MAX = 4000;
/** Maximum characters stored across every edited instruction block combined. */
export const BOITE_INSTRUCTIONS_TOTAL_MAX = 40000;

/** The owner's overrides: present keys replace the default (empty string omits the block). */
export type BoiteInstructions = Record<string, string>;

/**
 * Editable block ids validated by `checkBoiteInstructions` without importing
 * the full English prompt text into lightweight client bundles.
 */
export const EDITABLE_BOITE_INSTRUCTION_IDS = [
  'every.shortAnswers',
  'agent.intro',
  'agent.where',
  'agent.pr',
  'agent.done',
  'agent.panel',
  'agent.web',
  'agent.windows',
  'agent.desktop',
  'agent.visuals',
  'agent.view',
  'agent.decisions',
  'agent.ask',
  'agent.secrets',
  'agent.state',
  'agent.tasks',
  'agent.projects',
  'agent.skills',
  'mochi.intro',
  'mochi.who',
  'mochi.talk',
  'mochi.alone',
  'mochi.memory',
  'mochi.wakes',
  'mochi.threads',
  'mochi.teams',
  'mochi.tools',
  'mochi.settings',
  'delegation.head',
  'delegation.off',
  'delegation.brief',
  'delegation.results',
  'delegation.workflow',
  'delegation.council',
  'delegation.reminderWorkflow',
  'delegation.reminderDelegate',
  'coordination.guide',
  'coordination.contactsList',
  'coordination.contactsAsk',
  'coordination.contactsSelf',
  'coordination.contactsLimits',
] as const;

const EDITABLE_SET = new Set<string>(EDITABLE_BOITE_INSTRUCTION_IDS);
/** Blocks a removed feature used, which saved settings may still edit: dropped, never refused. */
const RETIRED_IDS = new Set<string>(['agent.goals']);
const EDITABLE_IDS = EDITABLE_BOITE_INSTRUCTION_IDS.join(', ');

/**
 * The edits as stored, or why they are refused, naming the field and what it
 * expects: known editable ids only, each text at most `BOITE_INSTRUCTION_MAX`
 * characters and all of them at most `BOITE_INSTRUCTIONS_TOTAL_MAX`. Line
 * endings are stored as `\n`.
 */
export function checkBoiteInstructions(value: unknown): { ok: true; value: BoiteInstructions } | { ok: false; field: string; message: string } {
  const refuse = (field: string, message: string) => ({ ok: false as const, field, message });
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return refuse('boiteInstructions', 'boiteInstructions must be an object of block id to text');
  const kept: BoiteInstructions = {};
  let total = 0;
  for (const [id, text] of Object.entries(value as Record<string, unknown>)) {
    if (RETIRED_IDS.has(id)) continue;
    if (!EDITABLE_SET.has(id)) return refuse(`boiteInstructions.${id}`, `boiteInstructions.${id} must be the id of an editable block, one of ${EDITABLE_IDS}`);
    if (typeof text !== 'string') return refuse(`boiteInstructions.${id}`, `boiteInstructions.${id} must be a string`);
    const normalized = text.replace(/\r\n?/g, '\n');
    if (normalized.length > BOITE_INSTRUCTION_MAX) return refuse(`boiteInstructions.${id}`, `boiteInstructions.${id} must be at most ${BOITE_INSTRUCTION_MAX} characters`);
    total += normalized.length;
    kept[id] = normalized;
  }
  if (total > BOITE_INSTRUCTIONS_TOTAL_MAX) return refuse('boiteInstructions', `boiteInstructions must total at most ${BOITE_INSTRUCTIONS_TOTAL_MAX} characters`);
  return { ok: true, value: kept };
}

/**
 * `settings.boiteInstruction`: the stored edits with one block changed, `text`
 * null putting the default back. The core applies it to the edits it holds
 * at that moment, so two windows saving different blocks keep both.
 */
export function withBoiteInstruction(edits: BoiteInstructions | null | undefined, params: unknown): { ok: true; value: BoiteInstructions } | { ok: false; field: string; message: string } {
  const { id, text } = (params ?? {}) as Record<string, unknown>;
  if (typeof id !== 'string' || !EDITABLE_SET.has(id)) return { ok: false, field: 'id', message: `boiteInstructions.${String(id)} must be the id of an editable block, one of ${EDITABLE_IDS}` };
  if (text !== null && typeof text !== 'string') return { ok: false, field: 'text', message: 'text must be a string, or null to reset the block' };
  const { [id]: _old, ...rest } = edits ?? {};
  return checkBoiteInstructions(text === null ? rest : { ...rest, [id]: text });
}
