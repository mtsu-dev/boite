import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, realpathSync, statSync } from 'node:fs';
import { isAbsolute, join, relative, resolve, sep } from 'node:path';
import { attachmentError } from '@boite/contracts';
import type { Attachment, Message, ModelInfo, PreviewReference, Project, ProviderDescriptor, MessageId, SentFrom, ThreadId, ThreadRewind, Turn, TurnId } from '@boite/contracts';
import { messageOf, refused } from '../errors.ts';
import type { Journal } from '../journal.ts';
import type { Core } from '../core.ts';
import { activityPrompt } from '../activity-prompt.ts';
import { mediaOnlyRequest } from '../attachments.ts';
import type { NativeMedia } from '../drivers/types.ts';
import { systemOperation } from './operations.ts';

export function turnInputFingerprint(prompt: string, attachments: Attachment[], previewReferences: PreviewReference[]): string {
  return createHash('sha256').update(JSON.stringify([prompt, attachments.map(a => [a.kind, a.mimeType, a.data, a.name]), ...(previewReferences.length ? [previewReferences] : [])])).digest('hex');
}

/** What the user typed and attached, as the composer takes it back after a rewind. */
export function promptContent(message: Message): Pick<ThreadRewind, 'prompt' | 'attachments' | 'previewReferences'> {
  let prompt = '';
  const attachments: Attachment[] = [];
  const previewReferences: PreviewReference[] = [];
  for (const part of message.parts) {
    if (part.type === 'text') {
      prompt += part.displayText ?? part.text;
      if (part.previewReferences) previewReferences.push(...structuredClone(part.previewReferences));
    } else if (part.type === 'image') {
      attachments.push({ kind: 'image', mimeType: part.mimeType, data: part.data, name: part.alt });
    } else if (part.type === 'file') {
      attachments.push({ kind: 'file', mimeType: part.mimeType, data: part.data, name: part.name });
    }
  }
  return { prompt, attachments, previewReferences };
}

/** Validate a prompt's retry key and resolve its durable receipt before accepting new work. */
export function checkTurnRequest(journal: Journal, threadId: ThreadId, prompt: string, attachments: Attachment[], previewReferences: PreviewReference[], clientRequestId?: string): { fingerprint: string; turn: Turn | null } {
  if (clientRequestId === undefined) return { fingerprint: '', turn: null };
  if (typeof clientRequestId !== 'string' || !/^[A-Za-z0-9_-]{8,128}$/.test(clientRequestId)) throw refused('clientRequestId must contain 8 to 128 URL-safe characters');
  const fingerprint = turnInputFingerprint(prompt, attachments, previewReferences);
  const existing = journal.turnRequest(threadId, clientRequestId);
  if (existing) {
    if (existing.fingerprint === `start:pending:${fingerprint}`) throw refused('delivery of this message is unconfirmed; it will not be submitted again automatically', { reason: 'delivery-uncertain', threadId });
    if (existing.fingerprint !== fingerprint) throw refused('clientRequestId was already used for different content');
    return { fingerprint, turn: journal.getTurn(existing.turn_id) };
  }
  return { fingerprint, turn: null };
}

export function titleOf(title: string | undefined): string {
  return title !== undefined && title.length > 0 ? title : 'New thread';
}

/** What a folder name cannot hold on Windows, the strictest of the three. */
const UNSAFE_NAME = /[<>:"/\\|?*\u0000-\u001f]/g;

/**
 * A draft's folder name: the local date, then the first words of its title,
 * `2026-09-23 Plan the trip to Lisbon`. The date comes first so the folder
 * sorts by day and a title can never make a reserved name like `CON`.
 */
export function draftFolderName(title: string, at: Date): string {
  const day = `${at.getFullYear()}-${String(at.getMonth() + 1).padStart(2, '0')}-${String(at.getDate()).padStart(2, '0')}`;
  const words = title.replace(UNSAFE_NAME, ' ').split(/\s+/).filter(Boolean).slice(0, 6).join(' ');
  const cut = words.slice(0, 60).replace(/[. ]+$/, '');
  return cut.length > 0 ? `${day} ${cut}` : day;
}

/**
 * A new folder for a draft in the drafts directory, never an existing one:
 * two drafts with the same title on the same day get `name 2`, `name 3`.
 */
export function makeDraftFolder(root: string, name: string, beforeMutation?: (path: string) => (() => void) | void): string {
  if (!beforeMutation) mkdirSync(root, { recursive: true });
  for (let index = 1; index < 1000; index += 1) {
    const path = join(root, index === 1 ? name : `${name} ${index}`);
    if (beforeMutation && existsSync(path)) continue;
    const abandon = beforeMutation?.(path);
    try {
      mkdirSync(path);
      return path;
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'EEXIST') {
        throw refused(`the draft's folder cannot be made: ${messageOf(error)}`, { path });
      }
      // Another creator won the target after the check; it is not ours to erase.
      abandon?.();
    }
  }
  throw refused('every folder name for this draft is taken', { root, name });
}

/**
 * The working directory a client asked for, resolved and kept inside the
 * project. The agent runs there, so an unchecked string is a way to point any
 * process at any directory on the machine: the worktree path the core builds
 * itself is the one exception, and it never comes through `params.cwd`.
 */
export function checkCwd(project: Project, cwd: string): string {
  const resolved = resolve(cwd);
  const inside = relative(resolve(project.path), resolved);
  if (inside.startsWith('..') || resolve(inside) === inside) {
    throw refused('the working directory must be inside the project', {
      field: 'cwd', expected: 'a directory inside the project',
      cwd: resolved,
      projectPath: project.path,
    });
  }
  let stat;
  try {
    stat = statSync(resolved);
  } catch (error) {
    throw refused(`the working directory cannot be read: ${messageOf(error)}`, { field: 'cwd', cwd: resolved, expected: 'an existing directory inside the project' });
  }
  if (!stat.isDirectory()) throw refused('the working directory is not a directory', { field: 'cwd', cwd: resolved, expected: 'a directory inside the project' });
  let projectRoot: string, directory: string;
  try {
    projectRoot = realpathSync(project.path);
    directory = realpathSync(resolved);
  } catch (error) {
    throw refused(`cwd: the working directory filesystem path cannot be read: ${messageOf(error)}`, {
      field: 'cwd', cwd: resolved, projectPath: project.path, expected: 'an existing directory inside the project filesystem root',
    });
  }
  const actual = relative(projectRoot, directory);
  if (actual === '..' || actual.startsWith(`..${sep}`) || isAbsolute(actual)) {
    throw refused('the working directory must resolve inside the project', {
      field: 'cwd', cwd: resolved, projectPath: project.path, expected: 'a directory inside the project filesystem root',
    });
  }
  return resolved;
}

/**
 * The attachments of a turn, or the refusal: the provider takes none, too
 * many, a format no agent reads, a body that is not base64, one over the cap.
 * Each refusal names the attachment by its index and what was expected.
 */
export function checkAttachmentArray(attachments: Attachment[]): void {
  if (!Array.isArray(attachments)) throw refused('attachments must be an array');
  attachments.forEach((attachment, index) => {
    if (!attachment || typeof attachment !== 'object') throw refused(`attachment ${index + 1}: expected an object`);
  });
}

export function checkAttachments(attachments: Attachment[], provider: ProviderDescriptor, readModel?: () => ModelInfo | undefined): void {
  const model = readModel && attachments.some(attachment => attachment?.kind === 'image') ? readModel() : undefined;
  const error = attachmentError(attachments, provider, model);
  if (error) throw refused(error.message, error.data);
}

/**
 * The user message of the turn, read back from the journal: the text and the images it carried.
 * `media`, what the turn's model reads natively, makes a voice note sent alone the request (`mediaOnlyRequest`).
 */
export function lastUserInput(core: Core, threadId: ThreadId, turnId: TurnId, media: NativeMedia = {}): { prompt: string; attachments: Attachment[]; moved?: true; sentFrom?: { from: SentFrom; messageId: MessageId } } {
  const execution = core.journal.getTurn(turnId)?.execution;
  const message = systemOperation(execution?.operation) || execution?.automatic || execution?.operation === 'compact'
    ? Array.from(core.journal.walkTurnMessages(threadId, turnId)).find(m => m.role === 'system') ?? null
    : core.journal.lastUserMessage(threadId, turnId);
  if (message !== null) {
    const attachments: Attachment[] = [];
    for (const part of message.parts) {
      if (part.type === 'file') attachments.push({ kind: 'file', mimeType: part.mimeType, data: part.data, name: part.name });
      if (part.type === 'image') {
        attachments.push({ kind: 'image', mimeType: part.mimeType, data: part.data, name: part.alt });
      }
    }
    // A thread moved since the last message: the note goes first, so the
    // agent reads where it works before what it is asked.
    const moved = message.parts.find((part) => part.type === 'text' && part.moved !== undefined);
    const note = moved?.type === 'text' ? moved.moved?.note ?? '' : '';
    const sent = message.role === 'user' ? message.parts.find((part) => part.type === 'text' && part.sentFrom !== undefined) : undefined;
    // The user's turn an automatic goal adopted carries the goal's rules, its message left as typed.
    const said = message.parts.map((part) => part.type === 'text' ? part.activity ? activityPrompt(part.activity.kind, part.text, part.activity.iteration, part.activity.review, part.activity.checklist) : message.role === 'user' && core.activity.autoGoalTurn(turnId) ? activityPrompt('goal', `/goal2 ${part.text}`, 1) : part.text : '').join('');
    return {
      // Said after the move note: a voice note sent alone stays the request when the thread moved.
      prompt: note + (message.role === 'user' ? mediaOnlyRequest({ prompt: said, attachments }, media).prompt : said),
      attachments,
      ...(note ? { moved: true as const } : {}),
      ...(sent?.type === 'text' && sent.sentFrom ? { sentFrom: { from: sent.sentFrom, messageId: message.id } } : {}),
    };
  }
  return { prompt: '', attachments: [] };
}
