/**
 * The `bot.move` payload both ends of a move read (`move.ts`, `move-in.ts`):
 * its shape and bounds, how the machine it arrives on checks it, and the
 * note the moved bot reads there.
 */
import { createHash } from 'node:crypto';
import {
  AGENT_BUILTINS, AGENT_DAILY_BUDGET, AGENT_NOTIFY, AGENT_PICTURE_MAX_BYTES, AGENT_ROUTINE_CHECK_MAX, AGENT_ROUTINE_NAME_MAX, AGENT_ROUTINE_PROMPT_MAX, AGENT_ROUTINES_MAX, AGENT_WATCH_MINUTES,
  checkAgentRights, MOVE_BRAIN_MAX, WORK_FOLDER_COUNT_MAX, type AgentBuiltin, type AgentMovePreview, type AgentMoveResult, type AgentNotify, type AgentRights, type AgentSchedule, type AgentSelection,
  type Os, type WorkFolderCount,
} from '@boite/contracts';
import { invalidParams } from '../errors.ts';
import { checkMoveHistory, type MoveHistory } from '../threads/move-history.ts';
import { MEMORY_ARCHIVE } from './context.ts';
import { BRAIN_FILES_MAX, BRAIN_TOTAL_MAX, isSha, sizeText, type brainCounts } from './move-brain.ts';
import { checkSchedule } from './routines.ts';
import { boolean, ids, integer, object, oneOf, text } from './validation.ts';

/** The brain files a target older than `features.botMoveBrain` takes, in this order, at most `MOVE_BRAIN_MAX` bytes together (contracts). */
export const MOVED_BRAIN_FILES = ['AGENTS.md', 'MEMORY.md', MEMORY_ARCHIVE] as const;
/** Facts still waiting for the bot. */
export const MOVE_FACTS_MAX = 100;
/**
 * The whole payload as JSON, in bytes: the sealed body is base64 and must stay
 * under `MAX_BODY` (262 144), which leaves room for the envelope.
 */
export const MOVE_PAYLOAD_MAX = 180_000;
/** The longest `data:` URL a moved picture may be: whatever the payload bound leaves, never more than a stored picture. */
const PICTURE_URL_MAX = Math.min(MOVE_PAYLOAD_MAX, Math.ceil(AGENT_PICTURE_MAX_BYTES / 3) * 4 + 64);
const PERMISSION_MODES = ['default', 'acceptEdits', 'plan', 'bypassPermissions', 'yolo', 'dontAsk'] as const;

export interface MovedRoutine { name: string; prompt: string; schedule: AgentSchedule; enabled: boolean; spent: boolean; check?: string; builtin?: 'morning' }
export interface MovedSettings { autoMemory: boolean; nightlyTidy?: boolean; eventWakes: boolean; addProjects: boolean; dailyBudgetUsd: number | null; subagents: { enabled: boolean; paused: boolean; anyModel: boolean } }
/** One waiting fact: `written` orders the versions of a key on the source. */
export interface MovedFact { key: string; text: string; written: number }
/**
 * What the target applied for one request: a print of each part, and the
 * version of each fact it filed, by key. `brain` prints the files a `v: 1`
 * request carried; `files` the print of each file of a whole brain, by path,
 * `sizes` the size each of those prints was checked at, and `manifest` the
 * print of the manifest it holds all of.
 */
export interface Applied { profile: string; route: string; settings: string; routines: string; brain: Record<string, string>; facts: Record<string, number>; files?: Record<string, string>; sizes?: Record<string, number>; manifest?: string }
/** The whole brain a `v: 2` request names: its manifest's print, staged on the target before (`bot.move.files`), and what it counts. */
export interface MovedTree { manifest: string; files: number; bytes: number }
/** What stays on the machine it leaves, for its arrival note. */
export type MoveLeft = AgentMovePreview['left'];

/** The `bot.move` payload. `v: 2` names a whole brain in `tree` and leaves `brain` empty; `v: 1` carries the three files in `brain`. */
export interface BotMovePayload {
  v: 1 | 2;
  requestId: string;
  from: { coreId: string; name: string };
  profile: {
    id: string; name: string; domain: string; instructions: string; avatar: string; status: 'active' | 'paused';
    builtin?: AgentBuiltin; projectIds: string[]; selection: Omit<AgentSelection, 'accountId'>;
    /** The imported picture its avatar names, as a `data:` URL: the bytes stay on the machine that stored them otherwise. */
    picture?: string;
    /** Kept at the top of the bots list; a target that predates it reads the bot unpinned. */
    pinned?: true;
    /** When it writes to the user; a target that predates them reads the defaults. */
    notify?: AgentNotify; watchMinutes?: number; rights?: AgentRights;
  };
  settings: MovedSettings | null;
  brain: Partial<Record<(typeof MOVED_BRAIN_FILES)[number], string>>;
  tree?: MovedTree;
  left?: MoveLeft;
  routines: MovedRoutine[];
  history: MoveHistory;
  facts: MovedFact[];
}

/**
 * The target's answer: the bot it holds. `brain`: the print of the manifest
 * whose files it holds all of. `refused`: it holds the bot for this request
 * but did not take what changed since (the source keeps it and tries again).
 * `gone`: the bot left the target since; what changed after was not taken.
 */
export type Receipt = Omit<AgentMoveResult, 'machine'> & { brain?: string; refused?: string; gone?: true };
/** The target's answer while it lacks blobs of the brain: nothing was written for them. */
export interface Missing { missing: string[] }

/** A part of the payload as the target compares it with what it applied. */
export function print(value: unknown): string {
  return createHash('sha256').update(JSON.stringify(value ?? null)).digest('hex').slice(0, 32);
}

/** The moved profile without its route, which the target compares apart. */
export function withoutRoute(profile: BotMovePayload['profile']): Omit<BotMovePayload['profile'], 'selection'> {
  const { selection: _selection, ...rest } = profile;
  return rest;
}

/** The payload as a sender must write it; any other shape is refused with its field. */
export function readPayload(raw: unknown): BotMovePayload {
  object(raw, 'bot.move');
  if (raw.v !== 1 && raw.v !== 2) throw invalidParams('bot.move.v: expected 1 or 2');
  const requestId = text(raw.requestId, 'bot.move.requestId', 160);
  object(raw.from, 'bot.move.from');
  const from = { coreId: text(raw.from.coreId, 'bot.move.from.coreId', 200), name: text(raw.from.name, 'bot.move.from.name', 200) };
  const p = raw.profile;
  object(p, 'bot.move.profile');
  object(p.selection, 'bot.move.profile.selection');
  const s = p.selection;
  const profile: BotMovePayload['profile'] = {
    id: text(p.id, 'bot.move.profile.id', 160), name: text(p.name, 'bot.move.profile.name', 100), domain: text(p.domain, 'bot.move.profile.domain', 500, true),
    instructions: text(p.instructions, 'bot.move.profile.instructions', 32000, true), avatar: text(p.avatar, 'bot.move.profile.avatar', 40, true),
    status: oneOf(p.status, 'bot.move.profile.status', ['active', 'paused']),
    ...(p.builtin === undefined ? {} : { builtin: oneOf(p.builtin, 'bot.move.profile.builtin', AGENT_BUILTINS) }),
    ...(p.pinned === undefined || !boolean(p.pinned, 'bot.move.profile.pinned') ? {} : { pinned: true as const }),
    ...(p.notify === undefined ? {} : { notify: oneOf(p.notify, 'bot.move.profile.notify', AGENT_NOTIFY) }),
    ...(p.watchMinutes === undefined ? {} : { watchMinutes: integer(p.watchMinutes, 'bot.move.profile.watchMinutes', AGENT_WATCH_MINUTES.min, AGENT_WATCH_MINUTES.max) }),
    ...movedRights(p.rights),
    projectIds: ids(p.projectIds, 'bot.move.profile.projectIds', 50),
    ...(p.picture === undefined ? {} : { picture: text(p.picture, 'bot.move.profile.picture', PICTURE_URL_MAX) }),
    selection: {
      providerId: text(s.providerId, 'bot.move.profile.selection.providerId', 100),
      model: s.model === null ? null : text(s.model, 'bot.move.profile.selection.model', 200),
      effort: s.effort === null ? null : text(s.effort, 'bot.move.profile.selection.effort', 100),
      permissionMode: oneOf(s.permissionMode, 'bot.move.profile.selection.permissionMode', PERMISSION_MODES),
    },
  };
  let settings: MovedSettings | null = null;
  if (raw.settings !== null) {
    object(raw.settings, 'bot.move.settings');
    const v = raw.settings;
    object(v.subagents, 'bot.move.settings.subagents');
    const budget = v.dailyBudgetUsd;
    if (budget !== null && (typeof budget !== 'number' || !Number.isFinite(budget) || budget < AGENT_DAILY_BUDGET.min || budget > AGENT_DAILY_BUDGET.max)) {
      throw invalidParams(`bot.move.settings.dailyBudgetUsd: expected dollars a day from ${AGENT_DAILY_BUDGET.min} to ${AGENT_DAILY_BUDGET.max}, or null`);
    }
    settings = {
      autoMemory: boolean(v.autoMemory, 'bot.move.settings.autoMemory'), eventWakes: boolean(v.eventWakes, 'bot.move.settings.eventWakes'),
      // A core that predates the nightly tidy sends none: on, as every bot starts.
      ...(v.nightlyTidy === undefined ? {} : { nightlyTidy: boolean(v.nightlyTidy, 'bot.move.settings.nightlyTidy') }),
      // A core that predates the setting sends none: off, as every bot starts.
      addProjects: v.addProjects === undefined ? false : boolean(v.addProjects, 'bot.move.settings.addProjects'), dailyBudgetUsd: budget as number | null,
      subagents: { enabled: boolean(v.subagents.enabled, 'bot.move.settings.subagents.enabled'), paused: boolean(v.subagents.paused, 'bot.move.settings.subagents.paused'), anyModel: boolean(v.subagents.anyModel, 'bot.move.settings.subagents.anyModel') },
    };
  }
  object(raw.brain, 'bot.move.brain');
  const brain: BotMovePayload['brain'] = {};
  let weight = 0;
  for (const [file, content] of Object.entries(raw.brain)) {
    if (!(MOVED_BRAIN_FILES as readonly string[]).includes(file)) throw invalidParams(`bot.move.brain.${file}: expected ${MOVED_BRAIN_FILES.join(', ')}`);
    if (typeof content !== 'string') throw invalidParams(`bot.move.brain.${file}: expected text`);
    weight += Buffer.byteLength(content);
    if (weight > MOVE_BRAIN_MAX) throw invalidParams(`bot.move.brain.${file}: the brain files come to more than ${MOVE_BRAIN_MAX} bytes`);
    brain[file as (typeof MOVED_BRAIN_FILES)[number]] = content;
  }
  if (!Array.isArray(raw.routines) || raw.routines.length > AGENT_ROUTINES_MAX) throw invalidParams(`bot.move.routines: expected at most ${AGENT_ROUTINES_MAX} routines`);
  const routines = raw.routines.map((entry: unknown, index: number): MovedRoutine => {
    const field = `bot.move.routines[${index}]`;
    object(entry, field);
    object(entry.schedule, `${field}.schedule`);
    return {
      name: text(entry.name, `${field}.name`, AGENT_ROUTINE_NAME_MAX), prompt: text(entry.prompt, `${field}.prompt`, AGENT_ROUTINE_PROMPT_MAX),
      schedule: checkSchedule(entry.schedule as unknown as AgentSchedule), enabled: boolean(entry.enabled, `${field}.enabled`), spent: boolean(entry.spent, `${field}.spent`),
      ...(entry.check === undefined ? {} : { check: text(entry.check, `${field}.check`, AGENT_ROUTINE_CHECK_MAX) }),
      ...(entry.builtin === undefined ? {} : { builtin: oneOf(entry.builtin, `${field}.builtin`, ['morning'] as const) }),
    };
  });
  const history = checkMoveHistory(raw.history, 'bot.move.history');
  if (!Array.isArray(raw.facts) || raw.facts.length > MOVE_FACTS_MAX) throw invalidParams(`bot.move.facts: expected at most ${MOVE_FACTS_MAX} facts`);
  const facts = raw.facts.map((entry: unknown, index: number) => {
    object(entry, `bot.move.facts[${index}]`);
    return {
      key: text(entry.key, `bot.move.facts[${index}].key`, 400), text: text(entry.text, `bot.move.facts[${index}].text`, 16000),
      written: integer(entry.written, `bot.move.facts[${index}].written`, 0, Number.MAX_SAFE_INTEGER),
    };
  });
  return { v: raw.v, requestId, from, profile, settings, brain, ...movedTree(raw.v, raw.tree, raw.left), routines, history, facts };
}

/** The whole brain a `v: 2` request names, and what it leaves behind; none for `v: 1`. */
function movedTree(v: 1 | 2, rawTree: unknown, rawLeft: unknown): { tree?: MovedTree; left?: MoveLeft } {
  if (v === 1) return {};
  const out: { tree?: MovedTree; left?: MoveLeft } = {};
  if (rawTree !== undefined) {
    object(rawTree, 'bot.move.tree');
    if (!isSha(rawTree.manifest)) throw invalidParams('bot.move.tree.manifest: expected a SHA-256 print');
    out.tree = { manifest: rawTree.manifest, files: integer(rawTree.files, 'bot.move.tree.files', 0, BRAIN_FILES_MAX), bytes: integer(rawTree.bytes, 'bot.move.tree.bytes', 0, BRAIN_TOTAL_MAX) };
  }
  if (rawLeft !== undefined) {
    object(rawLeft, 'bot.move.left');
    const count = (field: string) => integer(rawLeft[field], `bot.move.left.${field}`, 0, 1_000_000);
    if (!Array.isArray(rawLeft.merged) || rawLeft.merged.length > 50) throw invalidParams('bot.move.left.merged: expected at most 50 names');
    // Read field by field: a field a newer core adds is left out, never refused.
    out.left = {
      triggers: count('triggers'), mailboxes: count('mailboxes'), connectors: count('connectors'), decisions: count('decisions'), threads: count('threads'), grants: count('grants'),
      picture: boolean(rawLeft.picture, 'bot.move.left.picture'), merged: rawLeft.merged.map((name: unknown, index: number) => text(name, `bot.move.left.merged[${index}]`, 100)), messages: count('messages'),
      ...movedWorkFolder(rawLeft.workFolder),
      ...(rawLeft.checks === undefined ? {} : { checks: movedChecks(rawLeft.checks) }),
      ...(rawLeft.remote === undefined ? {} : { remote: count('remote') }),
    };
  }
  return out;
}

/** The work folder that stayed on the source, as its `left` names it; a source older than the count sends none. */
function movedWorkFolder(raw: unknown): { workFolder?: NonNullable<MoveLeft['workFolder']> } {
  if (raw === undefined) return {};
  object(raw, 'bot.move.left.workFolder');
  return {
    workFolder: {
      path: text(raw.path, 'bot.move.left.workFolder.path', 4096), files: integer(raw.files, 'bot.move.left.workFolder.files', 0, WORK_FOLDER_COUNT_MAX),
      bytes: integer(raw.bytes, 'bot.move.left.workFolder.bytes', 0, Number.MAX_SAFE_INTEGER), more: boolean(raw.more, 'bot.move.left.workFolder.more'),
    },
  };
}

/** The names of its routines that run a command. */
function movedChecks(raw: unknown): string[] {
  if (!Array.isArray(raw) || raw.length > AGENT_ROUTINES_MAX) throw invalidParams(`bot.move.left.checks: expected at most ${AGENT_ROUTINES_MAX} routine names`);
  return raw.map((name: unknown, index: number) => text(name, `bot.move.left.checks[${index}]`, AGENT_ROUTINE_NAME_MAX));
}

/** Counts a thing in English: `1 trigger`, `2 triggers`. */
function plural(count: number, one: string, many = `${one}s`): string {
  return `${count} ${count === 1 ? one : many}`;
}

/** Joins words as English does: `a`, `a and b`, `a, b and c`. */
function listed(words: readonly string[]): string {
  return words.length <= 1 ? words.join('') : `${words.slice(0, -1).join(', ')} and ${words.at(-1)}`;
}

/**
 * The note a moved bot's next prompt carries: what came with it, what stayed
 * on the machine it left, and that its older conversations stay there.
 * `brain` null: a source older than the whole brain sent only its three files.
 * `os`: the system each end runs, the source's unknown from an older core.
 */
export function moveNote(move: { from: string; to: string; at: number; machine: string; brain: ReturnType<typeof brainCounts> | null; left: MoveLeft | undefined; os?: { from: Os | undefined; to: Os } }): string {
  const lines = [`You moved from ${move.from} to ${move.to} on ${new Date(move.at).toISOString()}.`];
  if (move.brain === null) {
    lines.push(`Your memory and rules (AGENTS.md, MEMORY.md, memories-archive.md), your routines and the end of your conversation came with you. ${move.from} runs an older Boite, so any other file of your brain (notebooks, skills, open list) stayed there, in your old brain folder.`);
  } else {
    const brain = move.brain;
    const parts = [
      'your memory and rules',
      ...(brain.notebooks ? [plural(brain.notebooks, 'notebook')] : []),
      ...(brain.skills ? [plural(brain.skills, 'skill')] : []),
      ...(brain.openItems ? [`your open list (${plural(brain.openItems, 'item')})`] : []),
      ...(brain.runs ? [plural(brain.runs, 'checkpoint of a routine run apart', 'checkpoints of routines run apart')] : []),
      ...(brain.others ? [plural(brain.others, 'other file')] : []),
    ];
    lines.push(`Your whole brain folder came with you, byte for byte: ${listed(parts)} (${plural(brain.files, 'file')}, ${sizeText(brain.bytes)}). Your routines and the end of your conversation came with you too.`);
  }
  lines.push(`The projects of ${move.from} are reached as ${move.machine}/<project> through the group.`);
  const left = move.left;
  if (left === undefined) {
    lines.push('Your triggers and mailboxes did not come: they were removed there and the mailboxes\' access revoked. Set up again here those you still need, a mailbox on the user\'s card.');
  } else {
    const stayed = [
      ...(left.triggers ? [plural(left.triggers, 'trigger')] : []),
      ...(left.mailboxes ? [plural(left.mailboxes, 'mailbox', 'mailboxes')] : []),
      ...(left.remote ? [`${plural(left.remote, 'remote access', 'remote accesses')} (removed there with their tokens: the owner creates new ones here)`] : []),
      ...(left.connectors ? [`your own choice of ${plural(left.connectors, 'connector')} (the connectors set up here apply)`] : []),
      ...(left.decisions ? [plural(left.decisions, 'decision card')] : []),
      ...(left.threads ? [`${plural(left.threads, 'thread')} on your desk (watch again those of your projects there you still need: \`boite mochi watch ${move.machine}/<thread-id>\`)`] : []),
      ...(left.grants ? [plural(left.grants, 'account grant')] : []),
      ...(left.picture ? ['your picture, too large to travel'] : []),
      ...(left.messages ? [`${plural(left.messages, 'older message')} of your conversation`] : []),
    ];
    if (stayed.length) lines.push(`Stayed on ${move.from}: ${listed(stayed)}.`);
    if (left.triggers || left.mailboxes) lines.push('Your triggers and mailboxes were removed there and the mailboxes\' access revoked: set up again here those you still need, a mailbox on the user\'s card.');
    if (left.workFolder !== undefined) lines.push(`Your work folder stayed on ${move.from}, at ${left.workFolder.path} (${workFolderText(left.workFolder)}): here you start from an empty one.`);
    if (left.checks?.length) lines.push(checksLine(left.checks, move.from, move.os));
  }
  lines.push(`Your conversations from before this move stay archived on ${move.from}: \`boite mochi recall\` does not find them from here.`);
  if (left !== undefined && left.merged.length) {
    lines.push(`Your MEMORY.md says the conversations of ${listed(left.merged)} are archived and that \`boite mochi recall\` finds what they said: that holds on ${move.from} only, not here. Your merge can no longer be undone; they stay archived there.`);
  }
  return `${lines.join(' ')}\n\n`;
}

const OS_NAMES: Record<Os, string> = { windows: 'Windows', linux: 'Linux', macos: 'macOS' };

/** A work folder in a note: `1851 files, 470 MB`; past the look's bound, floors. */
export function workFolderText(count: WorkFolderCount): string {
  return count.more
    ? `more than ${WORK_FOLDER_COUNT_MAX} files and folders, at least ${sizeText(count.bytes)}`
    : `${plural(count.files, 'file')}, ${sizeText(count.bytes)}`;
}

/** Its routines that run a command, to check where it arrived; the two systems named only when both are known and differ. */
function checksLine(names: readonly string[], from: string, os: { from: Os | undefined; to: Os } | undefined): string {
  const quoted = listed(names.map(name => `"${name}"`));
  const differ = os?.from !== undefined && os.from !== os.to ? ` ${from} runs ${OS_NAMES[os.from]}, this machine ${OS_NAMES[os.to]}.` : '';
  return names.length === 1
    ? `Your routine ${quoted} runs a command written for ${from}: check that it works here before its next run.${differ}`
    : `Your routines ${quoted} run commands written for ${from}: check that each works here before its next run.${differ}`;
}

/** The three lists a moving mochi carries, checked as a profile save checks them. */
function movedRights(raw: unknown): { rights?: AgentRights } {
  if (raw === undefined) return {};
  const checked = checkAgentRights(raw);
  if (!checked.ok) throw invalidParams(`bot.move.profile.${checked.message}`);
  return checked.value === null ? {} : { rights: checked.value };
}
