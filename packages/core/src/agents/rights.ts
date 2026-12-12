/**
 * A mochi's rights in three lists (`AgentProfile.rights`): what it does alone,
 * what it shows on a decision card and waits for, and what it never does. The
 * owner writes them in its settings, a new mochi starts from the lists Boite
 * proposes, and its context block carries them as instructions. The core
 * guarantees who writes them (`agents.profile.save` is the owner's) and that a
 * card only ever adds a line to Alone (setting-cards.ts, `alone`); what the
 * mochi does with them is its own conduct, not a sandbox.
 */
import { savedRights, type AgentBuiltin, type AgentProfile } from '@boite/contracts';
import { invalidParams } from '../errors.ts';

/**
 * `rights` as a profile save stores it: a save that omits it keeps what
 * `previous` held, and a new mochi of the owner's whose creation names none
 * starts from the proposed lists. A built-in mochi starts with none. Three
 * empty lists, or null, leave the field out of the record.
 */
export function rightsFields(v: Record<string, unknown>, previous: AgentProfile | null, builtin: AgentBuiltin | undefined): Pick<AgentProfile, 'rights'> {
  const rights = savedRights(v.rights, previous, builtin !== undefined);
  if (!rights.ok) throw invalidParams(rights.message);
  return rights.value === null ? {} : { rights: rights.value };
}

/**
 * The Rights section of its context block. Empty while it has none, so a
 * mochi made before the lists reads nothing new and works as it did.
 */
export function rightsText(agent: Pick<AgentProfile, 'rights'>): string {
  const rights = agent.rights;
  if (!rights) return '';
  const list = (title: string, lines: readonly string[]) => (lines.length === 0 ? [] : [title, ...lines.map(line => `- ${line}`)]);
  return [
    'The user\'s rules for what you do; only they change them. What none covers and leaves your machine or cannot be undone waits for a Go.',
    ...list('Alone:', rights.alone),
    ...list('Show on a decision card and wait for Go:', rights.ask),
    ...list('Never, even with the user\'s Go:', rights.never),
  ].join('\n');
}
