import { untrack } from 'svelte';
import { DRAFT_PREPARATION_LIFETIME_MS, type RpcParams } from '@boite/contracts';
import type { Choice, Draft } from '../store.svelte';
import type { Client } from '../client';
import { DRAFT_STASH_KEY } from '../prefs';
import { secureId } from '../secure-id';
import type { StoreContext } from './context';
import { AttachmentUploads } from './attachment-uploads';
import { readyAttachments } from '../draft-attachments';
import { readyMessageTime } from '../format';

type Prepared = { client: Client; generation: number; draft: Draft; key: string; id: string;
  source: Choice; choice: Choice | null; input: RpcParams<'drafts.prepare'> | null; claimed: boolean };
const choiceKey = (choice: Choice) => JSON.stringify([choice.providerId, choice.accountId, choice.model, choice.effort, choice.speed ?? null, choice.permissionMode]);

/** Speculation belongs to the visible draft and never carries a prompt. */
export class DraftStartup {
  readonly uploads: AttachmentUploads;
  #prepared: Prepared | null = null;
  // The core has one reservation per connection. Preparing another draft
  // while creation claims it would cancel the workspace underneath Send.
  #claiming = $state.raw<Draft | null>(null);
  #hidden = $state(false);
  /** The draft in a worktree that is on screen, whose project's remote was asked. */
  #expected: string | null = null;
  /** The preparation whose folder exists now: a draft that starts in a new folder has its images read there. */
  #folder = $state<{ id: string; draft: Draft } | null>(null);
  /** Only for the draft it was made for: a switch makes another draft, whose folder is not made yet. */
  preparedFolder(draft: Draft | null): string | null { return draft && this.#folder?.draft === draft ? this.#folder.id : null; }
  /** The core drops a reservation once its lifetime ends: so does this client, and a draft in a new folder reads none. */
  #expiry: ReturnType<typeof setTimeout> | null = null;
  constructor(private readonly ctx: StoreContext) { this.uploads = new AttachmentUploads(ctx); }

  watch(): () => void {
    const visibility = () => { this.#hidden = document.hidden; };
    visibility();
    document.addEventListener('visibilitychange', visibility);
    const stop = $effect.root(() => {
      // The remote is asked before a word is written, for whoever pastes and sends at once. A lost connection is no new look.
      $effect(() => {
        const s = this.ctx.store;
        const shown = s.visible && !this.#hidden && s.page === 'chat' && !s.openThread && s.draft?.worktree ? s.draft : null;
        const projectId = shown?.projectId;
        const key = projectId ? `${shown.id} ${projectId}` : null;
        const client = s.connection === 'ready' && s.core?.features?.draftPreparation === true ? this.ctx.client : null;
        if (!key) this.#expected = null;
        if (!projectId || !client || this.#expected === key) return;
        this.#expected = key;
        // An older core does not know it, and asks the remote as it prepares the draft.
        untrack(() => client.call('drafts.expect', { projectId }).catch(() => undefined));
      });
      $effect(() => {
        const s = this.ctx.store;
        const draft = s.draft;
        const input = s.composerStates[s.openThread?.id ?? DRAFT_STASH_KEY];
        const active = s.visible && !this.#hidden && s.page === 'chat' && s.connection === 'ready';
        const files = active ? readyAttachments(input?.attachments ?? []) : [];
        const choice = active && draft && !s.openThread && !this.#claiming && !input?.sending && (input?.text.trim() || files.length) ? s.defaultChoice() : null;
        const key = draft && choice ? this.#key(draft, choice) : null;
        const client = this.ctx.client;
        const generation = this.ctx.clientGeneration;
        const supports = s.core?.features?.draftPreparation === true;
        untrack(() => {
          this.uploads.select(files, active && s.core?.features?.attachmentUploads === true);
          if (!supports || !key || !client || !draft || !choice) { this.release(); return; }
          const held = this.#prepared;
          if (held?.key === key && held.client === client && held.generation === generation && held.draft === draft) return;
          this.release();
          const made: Prepared = { client, generation, draft, key, id: secureId(), source: { ...choice }, choice: null, input: null, claimed: false };
          this.#prepared = made;
          void this.#prepare(made, choice);
        });
      });
    });
    return () => { document.removeEventListener('visibilitychange', visibility); stop(); this.reset(); };
  }

  async #prepare(made: Prepared, choice: Choice): Promise<void> {
    const s = this.ctx.store;
    readyMessageTime();
    try {
      const final = await this.ctx.models.prepareDraftChoice(choice, { background: true });
      if (!final || this.#prepared !== made) return;
      const projectId = made.draft.projectId ?? await this.ctx.projects.ensureDrafts();
      if (!projectId || this.#prepared !== made) return;
      made.choice = final;
      made.input = { preparationId: made.id, projectId, providerId: final.providerId, accountId: final.accountId,
        permissionMode: final.permissionMode, effort: final.effort, speed: final.speed ?? null,
        ...(final.model ? { model: final.model } : {}), ...(made.draft.worktree ? { worktree: {} } : {}),
        ...(made.draft.incognito && s.draftInDrafts ? { incognito: true } : {}) };
      // The core's lifetime starts when it accepts the request, after this.
      const asked = Date.now();
      await made.client.call('drafts.prepare', made.input);
      if (made.claimed) return;
      if (this.#prepared !== made || !this.ctx.currentClient(made.client, made.generation)) {
        await made.client.call('drafts.release', { preparationId: made.id }).catch(() => undefined);
        return;
      }
      this.#folder = { id: made.id, draft: made.draft };
      this.#expiry = setTimeout(() => { if (this.#prepared === made) this.release(); }, Math.max(0, asked + DRAFT_PREPARATION_LIFETIME_MS - Date.now()));
    } catch {
      if (this.#prepared === made) this.release();
    }
  }

  /** Pass the id as soon as prepare is on the wire. The core can join its plan without another round trip. */
  take(draft: Draft, choice: Choice): { preparationId: string; choice: Choice; projectId: string } | null {
    const held = this.#prepared;
    const s = this.ctx.store;
    if (!held?.choice || !held.input || held.draft !== draft || held.claimed ||
      !s.visible || this.#hidden || s.connection !== 'ready' || !this.ctx.currentClient(held.client, held.generation)) return null;
    // A built-in default can have moved to the catalog's final choice in the background.
    const current = s.defaultChoice();
    if (!current || (choiceKey(current) !== choiceKey(held.source) && choiceKey(current) !== choiceKey(held.choice)) ||
      (choiceKey(choice) !== choiceKey(held.source) && choiceKey(choice) !== choiceKey(held.choice))) return null;
    if (held.key !== this.#key(draft, held.source)) return null;
    held.claimed = true;
    this.#claiming = draft;
    this.#prepared = null;
    this.#clearExpiry();
    return { preparationId: held.id, choice: held.choice, projectId: held.input.projectId };
  }

  /**
   * What a preparation is valid for. A draft with no project goes to the
   * drafts project: its id is part of the key, so removing the drafts drops a
   * preparation made in them instead of sending into a project that is gone.
   */
  #key(draft: Draft, choice: Choice): string {
    const s = this.ctx.store;
    const projectId = draft.projectId ?? s.draftsProject?.id ?? null;
    const project = projectId ? s.projects.find(p => p.id === projectId) : null;
    return JSON.stringify([draft.id, projectId, draft.worktree, draft.incognito, project?.path, choiceKey(choice)]);
  }

  finish(draft: Draft | null): void {
    if (!draft || this.#claiming !== draft) return;
    this.#claiming = null;
    this.#folder = null;
  }

  release(): void {
    const held = this.#prepared;
    this.#prepared = null;
    // The box empties on Send, but image checks still need the claimed folder.
    if (!this.#claiming) this.#folder = null;
    this.#clearExpiry();
    if (held && !held.claimed) void held.client.call('drafts.release', { preparationId: held.id }).catch(() => undefined);
  }
  #clearExpiry(): void { if (this.#expiry !== null) clearTimeout(this.#expiry); this.#expiry = null; }
  reset(): void { this.#claiming = null; this.release(); this.uploads.reset(); }
}
