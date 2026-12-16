import { RpcErrorCode, PREVIEW_REFERENCES_PER_TURN, DESIGN_PIN_REFERENCES_PER_TURN, isDesignPinReference, previewReferencesError, threadActive, type PreviewReference, type RpcParams } from '@boite/contracts';
import type { Attachment, ExperimentId, Message, MessageId, MessagePart, SentFrom, ThreadId, ThreadSummary, Turn, TurnInFlightData } from '@boite/contracts';
import { SENDING_PREFIX, sentPrompt } from '../composer-queue';
import { checkpoint } from '../composer-history';
import { restorePreviewMentions } from '../preview-mentions';
import { composerActivity, isComposerActivity } from '@boite/contracts';
import { RpcFailure, readyAgain, wasUnanswered, type Client } from '../client';
import { titleFrom } from '../format';
import { patchFields } from '../thread-rows';
import { DRAFT_STASH_KEY } from '../prefs';
import { editPreviewMentions, insertPreviewMention } from '../preview-mentions';
import { showPreviewReference } from '../preview-navigation';
import { fill, strings } from '../strings';
import { actionNotice } from '../action-notice.svelte';
import { LocalizedError, usageError } from '../errors';
import { unresolvedAssetId } from '../draft-attachments';
import { secureId } from '../secure-id';
import { readExperiments } from '../experiments';
import type { Choice, Draft } from '../store.svelte';
import type { StoreContext } from './context';
import { draftKey } from './drafts.svelte';

/**
 * A prompt written while its machine could not be reached: the outbox. It goes
 * out under one request id however often it is sent, so the core takes it once,
 * even when a reload lost the answer to an earlier attempt. It keeps the model,
 * effort and speed it was written with, and the reason the core refused it,
 * which holds it and the prompts behind it until the user sends it again,
 * edits it or removes it. `sent` marks one that went out at least once: only
 * such a prompt may already have been taken by the core.
 */
export type OutboxRequest = {
  id: string; choice: Choice | null; queuedAt: number; failed?: string; sent?: true;
  /** A draft's start as first asked of the core, so a retry under the same id asks for the same conversation. */
  start?: { projectId: string; worktree: boolean; incognito: boolean };
};

/**
 * A prompt waiting behind a running turn or for its machine, with what it was
 * written with. `id` is stable for as long as it waits, which is how the core
 * and every device tell it apart; `choice` is the chips' selection when it was queued.
 */
/**
 * `experiments`: what this app had on when the prompt was queued, which the core runs it with.
 * `sentFrom`: the app the core saw queue it, kept so the turn names it; null for one it could not tell.
 */
export type QueuedPrompt = { id?: string; text: string; attachments: Attachment[]; previewReferences?: PreviewReference[]; afterBoundary?: string; afterCompaction?: string; choice?: Choice; experiments?: ExperimentId[]; sentFrom?: SentFrom | null; request?: OutboxRequest };

/** What became of one outbox prompt: taken, still to send, or refused with the core's reason. */
export type Delivery = 'sent' | 'wait' | { failed: string };

type SubmissionInput = { choice: Choice; attachments: Attachment[]; previewReferences: PreviewReference[] };

type PendingSend = { id: string; prompt: string; attachments: Attachment[]; previewReferences: PreviewReference[]; selectionVersion: number };

function emptyPrompt(prompt: string, attachments: Attachment[], previewReferences: PreviewReference[]): boolean {
  return prompt.trim().length === 0 && attachments.length === 0 && previewReferences.length === 0;
}

/** The refusal `turns.start` answers while the thread already runs a turn, or null for any other error. */
function turnInFlight(error: unknown): TurnInFlightData | null {
  if (!(error instanceof RpcFailure) || error.code !== RpcErrorCode.Refused) return null;
  const data = error.data as Partial<TurnInFlightData> | null | undefined;
  return data?.reason === 'turn-in-flight' && data.thread ? data as TurnInFlightData : null;
}

/**
 * A queue drain still shows the batch it is sending. When that send comes back
 * as one entry at the head of the queue, the batch leaves first, so no saved
 * snapshot holds both and a reload cannot send the prompts twice.
 */
function takeOutgoing(state: { queued: QueuedPrompt[]; outgoing?: number }): void {
  if (state.outgoing) state.queued.splice(0, state.outgoing);
  state.outgoing = 0;
}

/** The unsent prompt of each thread, and the send path that turns one into a turn. */
export class Composer {
  /**
   * Unsent prompts survive thread switches and the settings page, images and
   * all: a prompt queued while a turn runs keeps the pictures it was written
   * with, so the pair goes out together when its turn comes.
   */
  composerStates = $state<Record<string, {
    text: string;
    attachments: Attachment[];
    previewReferences?: PreviewReference[];
    selection?: { start: number; end: number };
    mentionInsertion?: number;
    queued: QueuedPrompt[];
    sending: boolean;
    /** Follows this box across navigation and adoption until the first send settles. */
    starting?: Message;
    /** How many entries at the head of `queued` are going out now: they cannot be removed. */
    outgoing?: number;
    paused: boolean;
    /** The sent message this text replaces: sending rewinds the thread to before it first. */
    editing?: MessageId | null;
  }>>({});

  inputBoundaries = $state<Record<string, { turnId: string; boundary: string }>>({});
  /** Only this client's accepted input asks the timeline to reveal a prompt. */
  promptFocus = $state<{ threadId: string; turnId: string; after: string | null } | null>(null);
  private steerRequests = new Map<string, { content: string; id: string; generation: number }>();

  previewUndo = new Map<string, { text: string; references: PreviewReference[] }[]>();
  composerInsertions = new Map<string, (start: number, end: number, text: string) => void>();
  pendingSends = new Map<string, PendingSend>();
  /**
   * The prompt each thread (or the draft, under its own key) has on its way to
   * the core. The timeline draws it at once with both receipts off, so a slow
   * link, a reconnect or a thread still being created never holds the box.
   */
  staged = $state<Record<string, Message>>({});
  /** The local row a landed message took the place of: the timeline keeps its height and does not replay its rise. */
  readonly landings = new Map<string, string>();

  constructor(private readonly ctx: StoreContext) {}

  private blocked(threadId: string): boolean {
    const s = this.ctx.store;
    return s.pendingPermissions.some(request => request.threadId === threadId) ||
      s.pendingQuestions.some(request => request.threadId === threadId && !request.async);
  }

  /** Interrupt the current turn for queued input, retaining pending approvals and questions. */
  async sendQueuedNow(threadId: string): Promise<void> {
    const s = this.ctx.store;
    const state = this.composerStates[threadId];
    const thread = s.openThread?.id === threadId ? s.openThread : s.threads.find(row => row.id === threadId);
    if (!state || state.sending || !state.queued.length) return;
    if (threadId === DRAFT_STASH_KEY && s.draft) {
      // A refused creation can have follow-ups. Resume the draft in order,
      // including after the core has assigned its head a start request.
      if (!state.paused || state.queued[0]?.request?.failed !== undefined || !this.ctx.sync.admitQueue()) return;
      state.paused = false;
      this.#queueChanged(threadId);
      return;
    }
    if (!thread || this.blocked(threadId) || thread.status === 'waiting' || thread.status === 'queued') return;
    const head = state.queued[0]!.request;
    if (head?.failed !== undefined || (head && thread.status === 'running')) return;
    if (!this.ctx.sync.admitQueue()) return;
    state.paused = false;
    await this.ctx.sync.sendNow(threadId);
  }

  /** True is provider acceptance, false is safely held input, null is a failed or uncertain send. */
  async steer(prompt: string, threadId: string, turnId: string, attachments: Attachment[], previewReferences: PreviewReference[]): Promise<boolean | null> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client || s.connection !== 'ready' || this.blocked(threadId)) return false;
    if (attachments.some(unresolvedAssetId)) { s.error = strings.errors.draftAttachment; return null; }
    const selectionVersion = (s.openThread?.id === threadId ? s.openThread : s.threads.find(row => row.id === threadId))?.selectionVersion ?? 0;
    const content = JSON.stringify([turnId, prompt, attachments, previewReferences, selectionVersion]);
    let request = this.steerRequests.get(threadId);
    try {
      if (!request || request.generation !== clientGeneration || request.content !== content) {
        request = { content, id: secureId(), generation: clientGeneration };
        this.steerRequests.set(threadId, request);
      }
      await this.ctx.connection.reloading?.essential;
      if (!this.ctx.currentClient(client, clientGeneration) || s.connection !== 'ready') return null;
      const after = s.openThread?.id === threadId ? s.openThread.messages.findLast(message => message.role === 'user')?.id ?? null : null;
      const result = await client.call('turns.steer', { threadId, turnId, prompt, attachments, previewReferences,
        clientRequestId: request.id, expectedSelectionVersion: selectionVersion });
      if (!result.accepted && !this.ctx.currentClient(client, clientGeneration)) return null;
      if (this.ctx.currentClient(client, clientGeneration) && result.accepted) {
        this.steerRequests.delete(threadId);
        this.promptFocus = { threadId, turnId, after };
      }
      return result.accepted;
    } catch (error) {
      if (!this.ctx.currentClient(client, clientGeneration)) return null;
      // An older core keeps the original end-of-turn queue. An uncertain submission stays paused.
      if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) return false;
      this.ctx.fail(error);
      return null;
    }
  }

  registerComposerInsertion(key: string, insert: (start: number, end: number, text: string) => void): () => void {
    this.composerInsertions.set(key, insert);
    return () => { if (this.composerInsertions.get(key) === insert) this.composerInsertions.delete(key); };
  }

  editComposerText(key: string, value: string, undo = false, edit?: { start: number; end: number }): void {
    this.composerStates[key] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const draft = this.composerStates[key]!;
    const historyKey = this.ctx.store.threadKey(key);
    const previous = this.previewUndo.get(historyKey);
    if (!previous && !draft.previewReferences?.length) { draft.text = value; this.ctx.drafts.persist(key); return; }
    const history = previous ?? [];
    const restored = undo ? history.findLast(entry => entry.text === value) : undefined;
    history.push({ text: draft.text, references: draft.previewReferences ?? [] });
    if (history.length > 50) history.shift();
    this.previewUndo.set(historyKey, history);
    // Text undo restores inline mentions. Pin cards follow the current draft like file attachments.
    const references = draft.previewReferences ?? [];
    draft.previewReferences = restored
      ? [...restored.references.filter(ref => !isDesignPinReference(ref)), ...references.filter(isDesignPinReference)]
      : editPreviewMentions(draft.text, value, references, edit);
    draft.text = value;
    this.ctx.drafts.persist(key);
  }

  /**
   * A sent message back in its thread's box to be edited: its words, pictures,
   * files and page references, marked as the message the next send replaces.
   * Nothing leaves the thread until that send; the box's own draft gives way,
   * one undo step back.
   */
  startEdit(threadId: string, message: Message): void {
    const prompt = sentPrompt(message);
    const restored = restorePreviewMentions(prompt.text, prompt.previewReferences);
    this.composerStates[threadId] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const state = this.composerStates[threadId]!;
    checkpoint(state);
    state.text = restored.text;
    state.previewReferences = restored.references;
    state.attachments = prompt.attachments;
    state.selection = { start: restored.text.length, end: restored.text.length };
    state.editing = message.id;
  }

  /**
   * A prompt that already left the thread back in its box as a plain draft:
   * a retry whose resend failed after the rewind took the message away.
   */
  restoreDraft(threadId: string, prompt: string, attachments: Attachment[], previewReferences: PreviewReference[]): void {
    const restored = restorePreviewMentions(prompt, previewReferences);
    this.composerStates[threadId] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const state = this.composerStates[threadId]!;
    state.text = restored.text;
    state.previewReferences = restored.references;
    state.attachments = attachments;
    state.selection = { start: restored.text.length, end: restored.text.length };
    state.editing = null;
  }

  addPreviewReference(threadId: string, reference: PreviewReference): boolean {
    const s = this.ctx.store;
    if (previewReferencesError([reference])) { s.error = strings.previewComments.failed; return false; }
    this.composerStates[threadId] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const draft = this.composerStates[threadId]!;
    const refs = draft.previewReferences ?? [];
    if (refs.some(item => item.id === reference.id)) return true;
    const inserted = insertPreviewMention(draft.text, refs, reference, draft.selection?.start, draft.selection?.end);
    if (inserted.references.filter(item => !isDesignPinReference(item)).length > PREVIEW_REFERENCES_PER_TURN) { s.error = strings.previewComments.tooMany; return false; }
    const historyKey = s.threadKey(threadId);
    const history = this.previewUndo.get(historyKey) ?? [];
    history.push({ text: draft.text, references: refs });
    if (history.length > 50) history.shift();
    this.previewUndo.set(historyKey, history);
    const start = Math.min(draft.text.length, draft.selection?.start ?? draft.text.length);
    const end = Math.min(draft.text.length, draft.selection?.end ?? draft.text.length);
    this.composerInsertions.get(threadId)?.(start, end, inserted.text.slice(start, inserted.text.length - draft.text.length + end));
    draft.text = inserted.text;
    draft.previewReferences = inserted.references;
    draft.selection = { start: inserted.caret, end: inserted.caret };
    draft.mentionInsertion = (draft.mentionInsertion ?? 0) + 1;
    return true;
  }

  /** Attach Design annotation pins as structured composer cards (deduplicated per design slug). */
  attachDesignPins(threadId: string, slug: string, pins: PreviewReference[], mode: 'replace' | 'add' = 'replace'): number {
    const s = this.ctx.store;
    if (!pins.length) return 0;
    if (previewReferencesError(pins)) { s.error = strings.previewComments.failed; return 0; }
    this.composerStates[threadId] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const draft = this.composerStates[threadId]!;
    const existing = draft.previewReferences ?? [];
    const incomingIds = new Set(pins.map(pin => pin.design?.pinId));
    const kept = existing.filter(ref => {
      if (!isDesignPinReference(ref)) return true;
      if (mode === 'replace' && ref.design?.slug === slug) return false;
      return ref.design?.slug !== slug || !incomingIds.has(ref.design.pinId);
    });
    const existingPinCount = kept.filter(isDesignPinReference).length;
    const room = Math.max(0, DESIGN_PIN_REFERENCES_PER_TURN - existingPinCount);
    const nextPins = pins.slice(0, room);
    if (!nextPins.length) return 0;
    draft.previewReferences = [...kept, ...nextPins];
    this.ctx.drafts.persist(threadId);
    return nextPins.length;
  }

  /** Remove a single attached preview reference (for example, a Design pin card). */
  removePreviewReference(threadId: string, id: string): void {
    const draft = this.composerStates[threadId];
    if (!draft?.previewReferences?.length) return;
    draft.previewReferences = draft.previewReferences.filter(ref => ref.id !== id);
    this.ctx.drafts.persist(threadId);
  }

  async revealPreviewReference(threadId: string, reference: PreviewReference): Promise<void> {
    const client = this.ctx.client, generation = this.ctx.clientGeneration;
    try { await showPreviewReference(this.ctx.store, threadId, reference); }
    catch (error) { if (client && this.ctx.currentClient(client, generation)) this.ctx.fail(error); }
  }

  /**
   * A mention given from outside the box (`lib/composer-mention.svelte.ts`):
   * `token` at the caret, the end of a selection when there is one, which it
   * keeps (the box is not focused, so a selection there is not on screen to
   * replace), or at the end when the box never had a caret. A space before it
   * when a word ends there and one after it, as the `@` menu's pick writes it;
   * a space or tab already there serves, a line break does not. One undo step;
   * the box puts its caret after that space.
   */
  insertComposerMention(key: string, token: string): void {
    this.composerStates[key] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const draft = this.composerStates[key]!;
    const text = draft.text;
    const at = Math.min(text.length, draft.selection?.end ?? text.length);
    const lead = at > 0 && !/\s/.test(text[at - 1]!) ? ' ' : '';
    const tail = at < text.length && /[ \t]/.test(text[at]!) ? '' : ' ';
    const piece = lead + token + tail;
    checkpoint(draft);
    this.editComposerText(key, text.slice(0, at) + piece + text.slice(at), false, { start: at, end: at });
    // Past the space that ends the mention, the text's own when it had one: a caret on the
    // mention's last letter would reopen the `@` menu and glue the next word to the path.
    const caret = at + piece.length + (tail === '' ? 1 : 0);
    draft.selection = { start: caret, end: caret };
    draft.mentionInsertion = (draft.mentionInsertion ?? 0) + 1;
  }

  /**
   * Adds `text` as a paragraph of this machine's unsent draft, caret after it,
   * without queuing a turn: the draft is kept as a typed one is.
   */
  appendComposerText(threadId: string, text: string): void {
    if (!text.trim()) return;
    const before = this.composerStates[threadId]?.text.trimEnd() ?? '';
    const value = before ? `${before}\n\n${text}` : text;
    this.editComposerText(threadId, value);
    const draft = this.composerStates[threadId]!;
    draft.selection = { start: value.length, end: value.length };
    draft.mentionInsertion = (draft.mentionInsertion ?? 0) + 1;
  }

  /**
   * Puts a prompt in the timeline before the core has it. `key` is the thread,
   * or the draft's key. A `/goal` or `/loop` writes no message, so it has no row: null.
   */
  stage(key: string, prompt: string, attachments: Attachment[], previewReferences: PreviewReference[]): Message | null {
    if (isComposerActivity(prompt)) return null;
    const id = `${SENDING_PREFIX}${secureId()}`;
    const message: Message = {
      id, threadId: key, turnId: id, role: 'user', state: 'complete', createdAt: Date.now(),
      parts: [
        { type: 'text', text: prompt, ...(previewReferences.length ? { displayText: prompt, previewReferences: $state.snapshot(previewReferences) } : {}) },
        ...attachments.map((attachment): MessagePart => attachment.kind === 'file'
          ? { type: 'file', mimeType: attachment.mimeType, data: attachment.data, name: attachment.name }
          : { type: 'image', mimeType: attachment.mimeType, data: attachment.data, alt: attachment.name })
      ]
    };
    if (key === DRAFT_STASH_KEY) {
      const input = this.composerStates[key]!;
      input.starting = message;
      return input.starting;
    }
    this.staged[key] = message;
    return this.staged[key]!;
  }

  /**
   * The prompt that left `key`'s box and that the core has not answered yet,
   * as the journal keeps it until it does: the page can die while a long
   * prompt and its pictures go up, and by then the box is empty. A thread's
   * is its outbox entry under the request id `turns.start` carries, so a core
   * that already took it answers with that turn. A draft's has no request:
   * its conversation may not exist, and it waits for the user. Neither has an
   * edit whose rewind is under way, which waits as the edit it was (`editing`).
   */
  inFlight(key: string, draftMessage?: Message): (QueuedPrompt & { editing?: MessageId }) | null {
    const local = key === DRAFT_STASH_KEY ? draftMessage : this.staged[key];
    if (!local || !local.turnId.startsWith(SENDING_PREFIX)) return null;
    const prompt = sentPrompt(local);
    const entry = { id: local.id.slice(SENDING_PREFIX.length), text: prompt.text, attachments: prompt.attachments, ...(prompt.previewReferences.length ? { previewReferences: prompt.previewReferences } : {}) };
    if (key === DRAFT_STASH_KEY) return entry;
    const editing = this.ctx.threads.rewinding[key];
    if (editing) return { ...entry, editing };
    const pending = this.pendingSends.get(key);
    const id = pending && pending.prompt === prompt.text ? pending.id : entry.id;
    return { ...entry, id, request: { id, choice: null, queuedAt: local.createdAt, sent: true } };
  }

  /** The send failed or was held: its local row leaves, wherever the thread's creation moved it. */
  unstage(message: Message): void {
    for (const [key, held] of Object.entries(this.staged)) if (held.id === message.id) delete this.staged[key];
  }

  /**
   * `turns.start` answered. The local row waits for the message only on the
   * open thread that does not hold it yet, under the turn it now belongs to.
   */
  private accepted(threadId: ThreadId, turn: Turn): void {
    const local = this.staged[threadId];
    if (!local) return;
    const open = this.ctx.store.openThread;
    if (open?.id !== threadId || open.messages.some(message => message.turnId === turn.id)) delete this.staged[threadId];
    else local.turnId = turn.id;
  }

  /** `message.started`: the core's own copy of a prompt on its way takes the local row's place. */
  landed(message: Message): void {
    const local = this.staged[message.threadId];
    if (!local || message.role !== 'user') return;
    const mine = sentPrompt(local), theirs = sentPrompt(message);
    if (message.turnId !== local.turnId && (mine.text !== theirs.text || mine.attachments.length !== theirs.attachments.length)) return;
    this.landings.set(message.id, local.id);
    while (this.landings.size > 32) this.landings.delete(this.landings.keys().next().value!);
    delete this.staged[message.threadId];
  }

  /** A thread read again from the core holds every prompt it accepted: only one still unanswered stays local. */
  settle(threadId: ThreadId): void {
    const local = this.staged[threadId];
    if (local && !local.turnId.startsWith(SENDING_PREFIX)) delete this.staged[threadId];
  }

  async submit(prompt: string, choice: Choice, attachments: Attachment[] = [], previewReferences: PreviewReference[] = []): Promise<boolean> {
    return (await this.submitOwned(prompt, choice, attachments, previewReferences)) !== null;
  }

  private async submitOwned(prompt: string, choice: Choice, attachments: Attachment[], previewReferences: PreviewReference[]): Promise<{ navigation: number | null; threadId: string } | null> {
    const draft = this.ctx.store.draft;
    const first = draft && this.composerStates[DRAFT_STASH_KEY]?.starting;
    const unpin = this.ctx.draftStartup.uploads.pin(attachments);
    try { return await this.submitCurrent(prompt, choice, attachments, previewReferences); }
    finally {
      unpin();
      this.ctx.draftStartup.finish(draft);
      // Sync waits while this box is starting. Otherwise a follow-up could
      // launch a second conversation or reach the new thread before its first turn.
      if (first && draft) {
        this.ctx.sync.queued('drafts', draftKey(draft));
        if (first.threadId !== DRAFT_STASH_KEY) this.ctx.sync.queued('inputs', first.threadId);
      }
    }
  }

  private async submitCurrent(prompt: string, choice: Choice, attachments: Attachment[], previewReferences: PreviewReference[]): Promise<{ navigation: number | null; threadId: string } | null> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    const navigation = s.navigationGeneration;
    const owner = () => this.ctx.client === client && this.ctx.clientGeneration === clientGeneration;
    const current = () => owner() && s.navigationGeneration === navigation;
    const input = this.submissionInput(client, prompt, choice, attachments, previewReferences);
    if (!input || !client) return null;
    choice = input.choice;
    attachments = input.attachments;
    previewReferences = input.previewReferences;
    // The draft and its box are taken now: a draft opened while this one is made into a thread (Ctrl+N) is another one.
    const draft = s.openThread ? null : s.draft;
    const composer = this.composerStates[DRAFT_STASH_KEY];
    const reservation = draft ? this.ctx.draftStartup.take(draft, choice) : null;
    if (reservation) choice = reservation.choice;
    if (draft && !reservation) {
      const selection = s.draftChoice;
      const prepared = await s.prepareDraftChoice(choice);
      // A new choice on this draft takes the prompt back; leaving it does not, as the prompt already left its box.
      if (!prepared || !owner() || (s.draft === draft && !this.currentDraftSelection(draft, selection, current))) return null;
      choice = prepared;
    }
    // A first message no account of its agent can run makes no empty conversation: the draft keeps it, as the core
    // would refuse the turn (`usableAccountOf`), and the chip beside it offers the sign-in.
    if (draft && s.accountsOf(choice.providerId).length > 0 && !s.usableAccountOf(choice.providerId, choice.accountId)) {
      const name = s.providerOf(choice.providerId)?.name ?? choice.providerId;
      this.ctx.fail(new LocalizedError(() => fill(strings.errors.signedOut, { name })));
      return null;
    }
    // A draft left while it was made into a conversation keeps the next draft's choice; a reply keeps the mode a draft last picked.
    if (!draft) s.remember({ ...choice, permissionMode: s.prefs.permissionMode });
    else if (s.draft === draft) s.remember(choice);
    if (!draft) {
      if (!s.openThread) return null;
      const threadId = s.openThread.id;
      return await s.send(prompt, threadId, attachments, previewReferences) ? { navigation, threadId } : null;
    }
    const projectId = reservation?.projectId ?? draft.projectId ?? (await this.ctx.projects.ensureDrafts());
    if (projectId === null || !owner()) return null;
    const overlap = s.core?.features?.draftPreparation === true;
    // A message of pictures alone names its thread after the first file, never "[Image 1]" or nothing.
    const created = await this.createDraftThread(projectId, prompt.trim() ? prompt : attachments.find(attachment => attachment.name)?.name ?? '', choice, draft, {
      ...(reservation ? { preparationId: reservation.preparationId } : {}),
      ...(overlap ? { subscribe: true } : {})
    });
    if (!created || !owner()) {
      if (reservation) void client.call('drafts.release', { preparationId: reservation.preparationId }).catch(() => undefined);
      return null;
    }
    const originalDraft = this.adoptCreated(created, draft, composer, current);
    const followupNavigation = originalDraft ? await this.openCreated(created.id, owner, overlap) : null;
    if (!owner()) return null;
    try { return await s.send(prompt, created.id, attachments, previewReferences) ? { navigation: followupNavigation, threadId: created.id } : null; }
    finally {
      if (overlap && !originalDraft && owner() && this.ctx.threads.subscribedThreadId !== created.id && s.delegationSelectedAgentId !== created.id) {
        void client.call('threads.unsubscribe', { threadId: created.id }).catch(() => undefined);
      }
    }
  }

  /** Validate and copy user input before asynchronous preparation can change its source. */
  private submissionInput(client: Client | null, prompt: string, choice: Choice, attachments: Attachment[], previewReferences: PreviewReference[]): SubmissionInput | null {
    const s = this.ctx.store;
    if (attachments.some(unresolvedAssetId)) { s.error = strings.errors.draftAttachment; return null; }
    if (!client || emptyPrompt(prompt, attachments, previewReferences) || s.connection !== 'ready') return null;
    attachments = attachments.map(item => ({ ...item }));
    previewReferences = $state.snapshot(previewReferences);
    choice = { ...choice };
    try {
      if (composerActivity(prompt, issue => usageError(() => strings.activity[issue])) && previewReferences.length) throw new LocalizedError(() => strings.previewComments.activityUnsupported);
    } catch (error) { this.ctx.fail(error); return null; }
    return { choice, attachments, previewReferences };
  }

  /** Prepared selection belongs to the same draft and navigation that requested it. */
  private currentDraftSelection(draft: Draft, selection: Choice | null, current: () => boolean): boolean {
    const s = this.ctx.store;
    return current() && s.draft === draft && s.draftChoice === selection && !s.openThread;
  }

  private createDraftThread(projectId: string, prompt: string, choice: Choice, draft: Draft, preparation: Pick<RpcParams<'threads.create'>, 'preparationId' | 'subscribe'>): Promise<ThreadSummary | null> {
    const s = this.ctx.store;
    return s.createThread({
      ...preparation,
      projectId,
      providerId: choice.providerId,
      accountId: choice.accountId,
      permissionMode: choice.permissionMode,
      title: titleFrom(prompt) || undefined,
      effort: choice.effort,
      speed: choice.speed ?? null,
      ...(choice.model ? { model: choice.model } : {}),
      ...(draft.worktree ? { worktree: {} } : {}),
      ...(draft.incognito && this.ctx.projects.inDrafts(draft) ? { incognito: true } : {})
    }, { navigate: false });
  }

  /** Creation keeps its input even when navigation has moved to another draft. */
  private adoptCreated(created: ThreadSummary, draft: Draft, composer: Composer['composerStates'][string] | undefined, current: () => boolean): boolean {
    const s = this.ctx.store;
    const returned = composer?.starting && s.draft && draftKey(s.draft) === draftKey(draft) && this.composerStates[DRAFT_STASH_KEY] === composer;
    const originalDraft = !s.openThread && (current() && s.draft === draft || !!returned);
    // Only this draft is forgotten: the project's other drafts stay.
    if (!s.draft || draftKey(s.draft) !== draftKey(draft) || originalDraft) this.ctx.drafts.forget(draftKey(draft));
    if (composer) {
      this.composerStates[created.id] = composer;
      if (composer.starting) {
        composer.starting.threadId = created.id;
        this.staged[created.id] = composer.starting;
      }
      if (this.composerStates[DRAFT_STASH_KEY] === composer && (!s.draft || originalDraft)) delete this.composerStates[DRAFT_STASH_KEY];
    }
    return originalDraft;
  }

  private async openCreated(threadId: string, owner: () => boolean, overlap: boolean): Promise<number | null> {
    const s = this.ctx.store;
    const opening = s.open(threadId, true, overlap ? { liveCreation: true } : {});
    const openingGeneration = s.navigationGeneration;
    if (!overlap) await opening;
    else void opening;
    return owner() && s.navigationGeneration === openingGeneration && this.ctx.threads.openThread?.id === threadId ? openingGeneration : null;
  }

  /**
   * Ctrl+Enter: the same send, then a fresh draft in the same project. The
   * choice is what `submit` already remembered, so the draft's composer opens
   * on the provider, account, model, effort and mode the prompt just went out
   * with. The draft waits for the send, because creating a thread from a draft
   * opens it and would otherwise take the new draft's place. A toast then
   * says the message went, with a way to its thread (`actionNotice`).
   */
  async submitAndDraft(
    prompt: string,
    choice: Choice,
    attachments: Attachment[] = [],
    previewReferences: PreviewReference[] = []
  ): Promise<boolean> {
    const s = this.ctx.store;
    const projectId = s.openThread?.projectId ?? s.draft?.projectId;
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    const sent = await this.submitOwned(prompt, choice, attachments, previewReferences);
    if (!sent) return false;
    if (projectId !== undefined && client === this.ctx.client && clientGeneration === this.ctx.clientGeneration && sent.navigation === s.navigationGeneration) {
      // Words typed while the thread was being made were meant for the next draft: the box emptied at the send.
      const sentBox = this.composerStates[sent.threadId];
      const typed = sentBox && !sentBox.editing && sentBox.text !== prompt ? sentBox.text : '';
      // Null names the drafts, which the send has made by now.
      s.startDraft(projectId, { fresh: true });
      const next = this.composerStates[DRAFT_STASH_KEY];
      if (typed && next && next !== sentBox && !next.text) { next.text = typed; sentBox!.text = ''; }
      s.draftChoice = { ...choice };
      // The window left the thread the message went to: the toast says it went, and leads back.
      const threadId = sent.threadId;
      actionNotice.show({ title: strings.composer.sentAway, detail: strings.composer.sentAwayDetail, action: strings.composer.openSent, run: () => void s.open(threadId) });
    }
    return true;
  }

  /**
   * Puts a prompt at the end of its thread's queue. With `outbox` it is one the
   * machine could not take: it gets its request id, or keeps the one an
   * interrupted send already used, and the choice it was written with, and the
   * device's journal writes it at once rather than after the typing pause.
   */
  queuePrompt(threadId: string, entry: QueuedPrompt, outbox?: { choice: Choice | null; id?: string; head?: boolean }): boolean {
    // A saved copy is read-only for every caller, not only the box: a prompt written against it never waits to go out.
    if (this.ctx.store.offlineCopy || this.ctx.store.fromCopy(threadId)) { this.ctx.store.error = strings.composer.copyNotQueued; return false; }
    if (!this.ctx.sync.admitQueue()) return false;
    this.composerStates[threadId] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    const state = this.composerStates[threadId]!;
    const request = outbox ? { id: outbox.id ?? secureId(), choice: outbox.choice ? { ...outbox.choice } : null, queuedAt: Date.now(), ...(outbox.id ? { sent: true as const } : {}) } : undefined;
    const queued: QueuedPrompt = { ...entry, id: entry.id ?? request?.id ?? secureId(), experiments: entry.experiments ?? readExperiments(), ...(request ? { request } : {}) };
    if (outbox?.head) { takeOutgoing(state); state.queued.unshift(queued); } else state.queued.push(queued);
    if (outbox) { this.ctx.drafts.persist(threadId); void this.ctx.drafts.flush(); }
    const draft = threadId === DRAFT_STASH_KEY ? this.ctx.store.draft : null;
    if (threadId !== DRAFT_STASH_KEY) this.ctx.sync.queued('inputs', threadId);
    else if (draft) this.ctx.sync.queued('drafts', draftKey(draft));
    return true;
  }

  #queueChanged(threadId: string): void {
    if (threadId === 'draft' && this.ctx.store.draft) this.ctx.sync.queued('drafts', draftKey(this.ctx.store.draft));
    else this.ctx.sync.queued('inputs', threadId);
  }

  #admitQueueEdit(threadId: string): boolean {
    return threadId !== 'draft' || !this.ctx.store.draft || this.ctx.sync.admitDraftMutation(draftKey(this.ctx.store.draft));
  }

  /** A refused outbox prompt goes again, under the same request id: its content has not changed. */
  retryQueued(threadId: string, at: number): void {
    const state = this.composerStates[threadId];
    const entry = state?.queued[at];
    if (!state || !entry?.request || state.sending) return;
    const { failed: _failed, ...request } = entry.request;
    entry.request = request;
    state.paused = false;
    this.#queueChanged(threadId);
  }

  /**
   * Takes a pending prompt out of the queue to put it back in the box. An outbox
   * prompt lends its request id to the send that follows, if its words are
   * unchanged: the core may already have taken it, and answers that id with the
   * turn it started rather than starting a second one.
   */
  restoreQueued(threadId: string, at: number): QueuedPrompt | undefined {
    const state = this.composerStates[threadId];
    // A draft's start asked once is retried, not taken back (`Drafts.unqueue`).
    if (!state || !this.#admitQueueEdit(threadId) || state.sending || state.queued[at]?.request?.start) return undefined;
    const [entry] = state.queued.splice(at, 1);
    if (entry?.request) {
      const s = this.ctx.store;
      const thread = s.openThread?.id === threadId ? s.openThread : s.threads.find(row => row.id === threadId);
      this.pendingSends.set(threadId, { id: entry.request.id, prompt: entry.text, attachments: [...entry.attachments],
        previewReferences: $state.snapshot(entry.previewReferences ?? []), selectionVersion: thread?.selectionVersion ?? 0 });
    }
    if (entry) this.#queueChanged(threadId);
    return entry;
  }

  /** Puts back, at its place, a prompt `restoreQueued` took out and the box let go of unchanged. */
  returnQueued(threadId: string, at: number, entry: QueuedPrompt): void {
    const state = this.composerStates[threadId];
    if (!state || !this.#admitQueueEdit(threadId)) return;
    if (entry.request && this.pendingSends.get(threadId)?.id === entry.request.id) this.pendingSends.delete(threadId);
    state.queued.splice(Math.max(Math.min(at, state.queued.length), state.outgoing ?? 0), 0, entry);
    this.#queueChanged(threadId);
  }

  /** Takes a pending prompt out of the queue, unless it is the one going out right now. */
  removeQueued(threadId: string, at: number): void {
    const state = this.composerStates[threadId];
    if (!state || !this.#admitQueueEdit(threadId) || at < (state.outgoing ?? 0) || state.queued[at]?.request?.start) return;
    state.queued.splice(at, 1);
    this.#queueChanged(threadId);
  }

  async send(
    prompt: string,
    threadId = this.ctx.store.openThread?.id,
    attachments: Attachment[] = [],
    previewReferences: PreviewReference[] = []
  ): Promise<boolean> {
    return (await this.start(prompt, threadId, attachments, previewReferences)) === 'sent';
  }

  private async start(prompt: string, threadId: string | undefined, attachments: Attachment[], previewReferences: PreviewReference[], request?: OutboxRequest): Promise<Delivery> {
    const unpin = this.ctx.draftStartup.uploads.pin(attachments);
    try { return await this.startCurrent(prompt, threadId, attachments, previewReferences, request); }
    finally { unpin(); }
  }

  private async startCurrent(prompt: string, threadId: string | undefined, attachments: Attachment[], previewReferences: PreviewReference[], request?: OutboxRequest): Promise<Delivery> {
    const s = this.ctx.store;
    const connection = this.ctx.connection;
    if (attachments.some(unresolvedAssetId)) {
      if (!request) s.error = strings.errors.draftAttachment;
      return { failed: strings.errors.draftAttachment };
    }
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    if (!client || !threadId || s.connection !== 'ready') return 'wait';
    // An empty outbox entry has nothing to deliver; an empty prompt typed now is not sent.
    if (emptyPrompt(prompt, attachments, previewReferences)) return request ? 'sent' : 'wait';
    // Held outside the try: a send whose machine does not come back joins the outbox with them.
    let sent: PendingSend | undefined;
    let target: Choice | null = null;
    const unsettled = (): Delivery => this.deliveryCurrent(client, clientGeneration) ? { failed: strings.composer.outboxSettings } : 'wait';
    try {
      // Reconnect snapshots must land before a new stream starts mutating the thread.
      await connection.reloading?.essential;
      if (!this.deliveryCurrent(client, clientGeneration)) return 'wait';
      const activity = composerActivity(prompt, issue => usageError(() => strings.activity[issue]));
      if (activity) return await this.sendActivity(client, clientGeneration, threadId, activity, attachments, previewReferences);
      const selection = this.deliverySelection(threadId, request);
      target = selection?.target ?? null;
      if (selection?.needsUpdate) {
        const outcome = await this.alignSelection(threadId, selection.target, selection.revision, client, clientGeneration, unsettled);
        if (!this.ctx.currentClient(client, clientGeneration)) return 'wait';
        if (outcome) return outcome;
      }
      // The key is left out when there is nothing to carry: a turn with no
      // image sends the params it always sent.
      sent = this.rememberPending(threadId, prompt, attachments, previewReferences, request);
      const selectionVersion = sent.selectionVersion;
      const ask = sent;
      const start = async () => {
        const payload = this.ctx.draftStartup.uploads.payload(attachments);
        const params = { threadId, prompt, clientRequestId: ask.id, expectedSelectionVersion: selectionVersion,
          ...(attachments.length > 0 ? payload : {}), ...(previewReferences.length > 0 ? { previewReferences } : {}) };
        try { return await client.call('turns.start', params); }
        catch (error) {
          if (!(error instanceof RpcFailure) || (error.data as { reason?: string } | undefined)?.reason !== 'attachment-upload-expired' ||
            !payload.attachmentIds || !this.ctx.currentClient(client, clientGeneration)) throw error;
          this.ctx.draftStartup.uploads.forget(attachments);
          // The original bytes and request id survive the refused lease.
          return client.call('turns.start', { ...params, attachments, attachmentIds: undefined });
        }
      };
      // A socket lost under the call, or an answer that never came, loses the answer, maybe not the turn:
      // the same request id asks once more, and the core answers with the turn it took.
      const accepted = await this.retryUnanswered(start, client, clientGeneration, threadId, ask, request);
      if (this.ctx.currentClient(client, clientGeneration)) {
        this.ctx.draftStartup.uploads.forget(attachments);
        if (!request) { this.pendingSends.delete(threadId); this.accepted(threadId, accepted); }
        this.promptFocus = { threadId, turnId: accepted.id, after: null };
      }
      return 'sent';
    } catch (error) {
      return this.failDelivery(error, client, clientGeneration, threadId, prompt, attachments, previewReferences, request, sent, target);
    }
  }

  private deliveryCurrent(client: Client, clientGeneration: number): boolean {
    return this.ctx.currentClient(client, clientGeneration) && this.ctx.store.connection === 'ready';
  }

  private async sendActivity(client: Client, clientGeneration: number, threadId: string, activity: NonNullable<ReturnType<typeof composerActivity>>, attachments: Attachment[], previewReferences: PreviewReference[]): Promise<Delivery> {
    const s = this.ctx.store;
    if (previewReferences.length) throw new LocalizedError(() => strings.previewComments.activityUnsupported);
    const accepted = await client.call('threads.activity.set', { threadId, ...activity, ...(attachments.length ? { attachments } : {}) }).catch((error: unknown) => {
      if (error instanceof RpcFailure && error.code === RpcErrorCode.MethodNotFound) {
        throw new Error(fill(strings.errors.activityUnsupported, { machine: s.core?.hostname ?? strings.app.name }));
      }
      throw error;
    });
    if (this.ctx.currentClient(client, clientGeneration) && s.openThread?.id === threadId) s.openThread.activity = accepted;
    return 'sent';
  }

  /** Outbox input restores only model settings, never its original agent or account. */
  private deliverySelection(threadId: string, request?: OutboxRequest): { target: Choice; revision: number; needsUpdate: boolean } | null {
    const s = this.ctx.store;
    const thread = s.openThread?.id === threadId ? s.openThread : s.threads.find(thread => thread.id === threadId);
    if (!thread) return null;
    const current: Choice = { providerId: thread.providerId, accountId: thread.accountId, model: thread.model,
      effort: thread.effort, permissionMode: thread.permissionMode, speed: thread.speed ?? null };
    // A mochi runs on its settings' route, alias included: its chips save there, a send never moves it.
    if (thread.agentSessionId) return { target: current, revision: thread.selectionVersion ?? 0, needsUpdate: false };
    const written = request?.choice && request.choice.providerId === current.providerId && request.choice.accountId === current.accountId ? request.choice : null;
    const target = written ? { ...current, model: written.model, effort: written.effort, speed: written.speed ?? null } : s.composerChoice(current);
    const resolved = s.resolvedChoice(current);
    const effective = written ? s.resolvedChoice(target) : target;
    const needsUpdate = effective.model !== resolved.model || !!(written && (effective.effort !== resolved.effort || effective.speed !== resolved.speed));
    return { target, revision: thread.selectionVersion ?? 0, needsUpdate };
  }

  private async alignSelection(threadId: string, target: Choice, revision: number, client: Client, clientGeneration: number, unsettled: () => Delivery): Promise<Delivery | undefined> {
    const s = this.ctx.store;
    const prepared = await s.prepareDraftChoice(target);
    if (!prepared || !this.ctx.currentClient(client, clientGeneration)) return unsettled();
    if (!(await s.update(threadId, { model: prepared.model, effort: prepared.effort, speed: prepared.speed ?? null,
      expectedSelectionVersion: revision }))) return unsettled();
    if (!this.ctx.currentClient(client, clientGeneration)) return 'wait';
  }

  /** Unchanged input reuses its request id after an uncertain answer. */
  private rememberPending(threadId: string, prompt: string, attachments: Attachment[], previewReferences: PreviewReference[], request?: OutboxRequest): PendingSend {
    const s = this.ctx.store;
    const selectionVersion = (s.openThread?.id === threadId ? s.openThread : s.threads.find((thread) => thread.id === threadId))?.selectionVersion ?? 0;
    if (request) {
      return { id: request.id, prompt, attachments: [...attachments], previewReferences: $state.snapshot(previewReferences), selectionVersion };
    }
    let pending = this.pendingSends.get(threadId);
    if (!pending || pending.selectionVersion !== selectionVersion || pending.prompt !== prompt || JSON.stringify(pending.previewReferences) !== JSON.stringify(previewReferences) || pending.attachments.length !== attachments.length || pending.attachments.some((a, i) => a.kind !== attachments[i]?.kind || a.data !== attachments[i]?.data || a.mimeType !== attachments[i]?.mimeType || a.name !== attachments[i]?.name)) {
      // The id the journal already keeps for this prompt (`inFlight`), so a restart asks under the one it went out with.
      const local = this.staged[threadId];
      const staged = !pending && local?.turnId.startsWith(SENDING_PREFIX) && sentPrompt(local).text === prompt ? local.id.slice(SENDING_PREFIX.length) : null;
      pending = { id: staged ?? secureId(), prompt, attachments: [...attachments], previewReferences: JSON.parse(JSON.stringify(previewReferences)) as PreviewReference[], selectionVersion };
      this.pendingSends.set(threadId, pending);
      this.ctx.drafts.persist(threadId);
    }
    return pending;
  }

  private retryUnanswered(start: () => Promise<Turn>, client: Client, clientGeneration: number, threadId: string, ask: PendingSend, request?: OutboxRequest): Promise<Turn> {
    const connection = this.ctx.connection;
    return start().catch(async (error: unknown) => {
      if (!wasUnanswered(error) || !this.ctx.currentClient(client, clientGeneration) || !(await readyAgain(client)) || !this.ctx.currentClient(client, clientGeneration)) throw error;
      await connection.reloading?.essential;
      if (!this.ctx.currentClient(client, clientGeneration) || (!request && this.pendingSends.get(threadId) !== ask)) throw error;
      return start();
    });
  }

  /** Failed delivery either waits, holds early input, or records a durable outbox request. */
  private failDelivery(error: unknown, client: Client, clientGeneration: number, threadId: string, prompt: string, attachments: Attachment[], previewReferences: PreviewReference[], request: OutboxRequest | undefined, sent: PendingSend | undefined, target: Choice | null): Delivery {
    const s = this.ctx.store;
    // A detached client's answer must not restore input or thread rows into its replacement.
    if (!this.ctx.currentClient(client, clientGeneration)) return 'wait';
    const early = turnInFlight(error);
    if (early) {
      this.markInFlight(early);
      if (request) return 'wait';
      const held = this.composerStates[early.thread.id]!;
      takeOutgoing(held);
      // An id and experiments from the start, as `queuePrompt` gives: a put already on its way cannot then merge it away.
      if (!this.ctx.sync.admitQueue()) return { failed: s.error! };
      held.queued.unshift({ id: secureId(), text: prompt, attachments, experiments: readExperiments(), ...(previewReferences.length ? { previewReferences } : {}) });
      this.#queueChanged(early.thread.id);
      // The queue shows it from here on.
      delete this.staged[early.thread.id];
      return 'sent';
    }
    // An outbox prompt waits for the machine; only the core's own refusal stops it.
    if (request) return wasUnanswered(error) || s.connection !== 'ready' ? 'wait' : { failed: this.ctx.reason(error) };
    // The machine did not come back in time, or still does not answer: the
    // prompt joins the outbox under the request id it already went out with,
    // so a turn the core took is answered, not started twice. Handing the
    // text back to the box is what made the user send it again.
    if (sent && wasUnanswered(error) && this.pendingSends.get(threadId) === sent) {
      this.pendingSends.delete(threadId);
      if (!this.queuePrompt(threadId, { text: prompt, attachments, ...(previewReferences.length ? { previewReferences } : {}) }, { choice: target, id: sent.id, head: true })) return { failed: s.error! };
      delete this.staged[threadId];
      return 'sent';
    }
    this.ctx.fail(error);
    return { failed: this.ctx.reason(error) };
  }

  /**
   * The core was already running a turn this client had not seen yet: answers
   * held for an asynchronous question going out on their own, or the agent
   * resuming by itself, opened as the previous turn ended. The prompt is not
   * wrong, only early. It goes back at the head of the thread's queue (an
   * outbox prompt never left it), and the row the core sent keeps the composer
   * waiting until that turn is over.
   */
  private markInFlight({ thread }: TurnInFlightData): void {
    const s = this.ctx.store;
    // The core refused because a turn is in flight, even when its row has not
    // moved off idle yet: waiting is what the composer must do.
    const row: ThreadSummary = threadActive(thread.status) ? thread : { ...thread, status: 'running' };
    this.ctx.threads.upsertThread(row);
    if (s.openThread?.id === row.id) patchFields(s.openThread, row);
    this.composerStates[row.id] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
  }

  async stop(): Promise<void> {
    const client = this.ctx.client;
    const clientGeneration = this.ctx.clientGeneration;
    const open = this.ctx.store.openThread;
    if (!client || !open) return;
    const turn = open.turns.findLast(turn => turn.status === 'running') ?? open.turns.find(turn => turn.status === 'queued');
    try {
      await client.call('turns.stop', { threadId: open.id, expectedTurnId: turn?.id });
    } catch (error) {
      if (this.ctx.currentClient(client, clientGeneration)) this.ctx.fail(error);
    }
  }
}
