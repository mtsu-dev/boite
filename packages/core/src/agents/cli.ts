import type { AgentSchedule, RpcParams } from '@boite/contracts';
import { memoryHeading, spentAgentRoutine } from '@boite/contracts';
import type { CoreClient } from '../client.ts';
import { targetOf } from '../control-cli.ts';
import { notebookCommand } from './notebook-cli.ts';
import { openCommand } from './open-cli.ts';
import { triggerCommand } from './trigger-cli.ts';

const BOT_ACTIONS = 'memory, remember, recall, open, tidy, routines, checkpoints, triggers, trigger, untrigger, trigger-test, mail, notice, schedule, unschedule, watch, unwatch or new-session';


/** `boite mochi ...` (`boite agent` before) from a bot's own thread. Authentication stays in the existing boite CLI. */
export async function botCommand(client: CoreClient, threadId: string, args: string[]): Promise<unknown> {
  const [action, ...rest] = args;
  const snapshot = await client.call('agents.snapshot', { threadId });
  const agent = snapshot.profiles[0];
  if (!agent) throw new Error('this thread is not a mochi\'s');
  const need = (index: number, name: string): string => {
    const value = rest[index];
    if (!value) throw new Error(`mochi ${action} needs ${name}`);
    return value;
  };
  const json = <T>(): T => {
    try { return JSON.parse(rest.join(' ')) as T; }
    catch { throw new Error(`mochi ${action} needs a JSON object`); }
  };
  // MEMORY.md with its notebooks, one notebook, `remember --domain` and `recall` (notebook-cli.ts).
  const notebooks = await notebookCommand(client, threadId, agent.id, action, rest);
  if (notebooks !== undefined) return notebooks;
  // The open list and the nightly tidy's notes (open-cli.ts).
  const open = await openCommand(client, threadId, action, rest);
  if (open !== undefined) return open;
  // Its own triggers and mailboxes (trigger-cli.ts).
  const triggers = await triggerCommand(client, threadId, snapshot, action, rest);
  if (triggers !== undefined) return triggers;
  switch (action) {
    case 'remember': {
      // --replace "<start of a line>" and --section "<heading>", anywhere among the words of the fact.
      const words: string[] = [];
      const placement: { replace?: string; section?: string } = {};
      for (let index = 0; index < rest.length; index += 1) {
        const word = rest[index]!;
        if (word !== '--replace' && word !== '--section') { words.push(word); continue; }
        const value = rest[index + 1];
        if (value === undefined || value.startsWith('--') || !value.trim()) throw new Error(`mochi remember ${word} needs a value: ${word === '--replace' ? 'the start of the line to replace' : 'the title of a heading'}`);
        placement[word === '--replace' ? 'replace' : 'section'] = value;
        index += 1;
      }
      const text = words.join(' ').trim();
      if (!text) throw new Error('mochi remember needs the fact to note');
      const brain = await client.call('agents.memory.note', { threadId, text, ...placement });
      // A heading the file does not have: the core put the fact at the end, and says so here.
      const section = placement.section === undefined ? {}
        : { section: memoryHeading(brain.memory.split('\n'), placement.section) >= 0 ? placement.section : `no heading ${JSON.stringify(placement.section)}: noted at the end` };
      return { noted: text, ...(placement.replace === undefined ? {} : { replaced: placement.replace }), ...section, memory: `${brain.path}/MEMORY.md`, characters: brain.memory.length };
    }
    case 'notice': {
      // A note for the outside agents of its remote accesses (agents/remote.ts); --access <name> picks one.
      const words: string[] = [];
      let access: string | undefined;
      for (let index = 0; index < rest.length; index += 1) {
        const word = rest[index]!;
        if (word !== '--access') { words.push(word); continue; }
        const value = rest[index + 1];
        if (value === undefined || value.startsWith('--') || !value.trim()) throw new Error('mochi notice --access needs the name of one of its remote accesses');
        access = value;
        index += 1;
      }
      const text = words.join(' ').trim();
      if (!text) throw new Error('mochi notice needs the text to send');
      return client.call('agents.remote.notice', { threadId, text, ...(access === undefined ? {} : { access }) });
    }
    case 'routines': return snapshot.routines;
    case 'triggers': return snapshot.triggers ?? [];
    case 'checkpoints': {
      // `[routine]`: its id or its name; without, the last checkpoint of each routine run apart.
      const named = rest.join(' ').trim();
      const routine = named ? snapshot.routines.find(r => r.id === named) ?? snapshot.routines.find(r => r.name.toLowerCase() === named.toLowerCase()) : undefined;
      return client.call('agents.checkpoints', { threadId, ...(named ? { routineId: routine?.id ?? named } : {}) });
    }
    case 'schedule': {
      const value = json<{ name?: string; prompt?: string; schedule?: AgentSchedule; id?: string; expectedRevision?: number; enabled?: boolean; check?: string | null; apart?: boolean }>();
      const previous = value.id ? snapshot.routines.find(r => r.id === value.id) : undefined;
      if (value.id && !previous) throw new Error(`mochi schedule: no routine ${value.id}; boite mochi routines lists yours`);
      // A spent once routine was disabled by the scheduler; giving it a new schedule re-arms it.
      const rearm = previous && spentAgentRoutine(previous) && value.schedule !== undefined;
      const params: RpcParams<'agents.routine.save'> = {
        threadId,
        ...(previous ? { id: previous.id, expectedRevision: value.expectedRevision ?? previous.revision } : {}),
        // An edit keeps the name, prompt and schedule it leaves out, so {"id":…,"check":…} only adds a check.
        value: { agentId: agent.id, name: value.name ?? previous?.name as string, prompt: value.prompt ?? previous?.prompt as string, schedule: value.schedule ?? previous?.schedule as AgentSchedule,
          enabled: value.enabled ?? (rearm ? true : previous?.enabled ?? true), nextAt: null, lastTurnId: null, lastScheduledAt: null,
          // Left out, an edit keeps the check it had; null or "" removes it.
          check: value.check === undefined ? previous?.check ?? null : value.check,
          // Left out, an edit keeps whether the routine runs apart.
          apart: value.apart ?? previous?.apart === true },
      };
      return client.call('agents.routine.save', params);
    }
    case 'unschedule': return client.call('agents.routine.remove', { threadId, routineId: need(0, 'a routine id (boite mochi routines lists them)') });
    case 'watch':
    case 'unwatch': {
      // `<machine>/<thread-id>`: a thread of a project another machine of the group entrusted to the bot.
      const { target, machine } = targetOf(need(0, 'a thread id'));
      const watched = await client.call('agents.watch', { threadId, watchThreadId: target, watched: action === 'watch', ...(machine === undefined ? {} : { machine }) });
      return watched ?? { unwatched: rest[0] };
    }
    case 'new-session': {
      // `--note <text>`: every word after it is the handoff note the new conversation's first turn reads.
      const at = rest.indexOf('--note');
      const stray = at === -1 ? rest : rest.slice(0, at);
      if (stray.length > 0) throw new Error(`mochi new-session takes only --note <text>, not ${JSON.stringify(stray.join(' '))}`);
      const note = at === -1 ? undefined : rest.slice(at + 1).join(' ').trim();
      if (note !== undefined && !note) throw new Error('mochi new-session --note needs the handoff note');
      const started = await client.call('agents.session.new', { threadId, ...(note === undefined ? {} : { note }) });
      return {
        newConversation: started.when === 'done' ? 'started: the next turn opens a fresh session' : 'once this turn ends: the next turn opens a fresh session',
        ...(note === undefined ? {} : { handoffNote: `${note.length} characters, read once by the first turn` }),
        kept: 'memory, routines, desk, settings and the thread\'s history',
      };
    }
    default: throw new Error(`mochi expects ${BOT_ACTIONS}; boite mochi help lists them`);
  }
}
