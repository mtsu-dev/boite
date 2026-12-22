import { existsSync } from 'node:fs';
import { join } from 'node:path';
import type { Account, Project, ProviderDescriptor, RpcParams, ThreadId, ThreadSummary } from '@boite/contracts';
import type { Core } from '../core.ts';
import { messageOf, refused } from '../errors.ts';
import { worktreeStart } from '../worktree.ts';
import { newId } from '../ids.ts';
import { checkContext } from '../context-mode.ts';
import { checkCwd, draftFolderName, makeDraftFolder, titleOf } from './inputs.ts';
import { checkIncognito, incognitoRoot, makeIncognitoFolder } from './incognito.ts';
import { DRAFT_CLEANUP_TIMEOUT_MS, DraftReservationLedger, type BeforeDraftMutation, type DraftOwnership } from './draft-reservation-ledger.ts';
import { checkSelection, defaultModel, type HeldSelection } from './selection.ts';

type CreateParams = RpcParams<'threads.create'>;

/** Plans final workspaces separately from publishing conversations. */
export class ThreadCreation {
  constructor(private readonly core: Core) {}
  /**
   * The thread in its own git worktree: the branch and directory are made
   * first, under the id the thread will carry, and the record is written only
   * once git succeeded. Everything a refusal can come from is checked before
   * git makes anything, and a refusal after that removes the worktree and its
   * branch again, so nothing is left behind but the trace of the git processes.
   */
  async createInWorktree(params: CreateParams, publish = true, beforeMutation?: BeforeDraftMutation, held?: HeldSelection): Promise<ThreadSummary> {
    if (params.cwd !== undefined) {
      throw refused('cwd and worktree exclude each other: a worktree is the working directory', { cwd: params.cwd });
    }
    if (params.incognito === true) {
      throw refused('incognito and worktree exclude each other: an incognito conversation works in a folder the core makes', { field: 'incognito', expected: 'absent or false with worktree' });
    }
    const { project, provider, account } = this.check(params);
    if (project.kind === 'drafts') {
      throw refused('a draft has no worktree: the drafts folder is not a git repository', { projectId: project.id });
    }
    checkSelection(provider, account.id, params.model ?? defaultModel(provider), params.effort ?? null, params.speed ?? null, held);
    checkContext(provider, params.context);
    const id = newId('thr_');
    const ledger = new DraftReservationLedger(this.core);
    let ownership: DraftOwnership | undefined;
    try {
      const placed = await this.core.worktrees.add(id, project, params.worktree?.branch, undefined, {
        beforeMutation: placed => {
          ownership = { threadId: id, project, path: placed.path, branch: placed.branch, base: placed.base, kind: 'worktree' };
          return beforeMutation ? beforeMutation(ownership) : ledger.record(ownership);
        },
        assertActive: () => beforeMutation?.assertActive?.(id),
        timeoutMs: beforeMutation ? DRAFT_CLEANUP_TIMEOUT_MS : undefined,
        runCheckoutHook: beforeMutation === undefined,
      });
      const thread = this.create({ ...params, cwd: placed.path }, {
        id, branch: placed.branch, branchNamingPending: placed.namingPending,
        worktreeStart: worktreeStart(placed),
      }, publish, undefined, held);
      if (!beforeMutation) {
        try { ledger.forget(id); }
        catch (error) { this.core.log('warn', `worktree ownership retained after publication: ${messageOf(error)}`, { threadId: id }); }
      }
      return thread;
    } catch (error) {
      if (ownership) await ledger.cleanup(ownership);
      throw error;
    }
  }

  create(params: CreateParams, placed?: { id: ThreadId; branch: string | null; branchNamingPending?: boolean; worktreeStart?: ThreadSummary['worktreeStart']; parentThreadId?: ThreadId }, publish = true, beforeMutation?: BeforeDraftMutation, held?: HeldSelection): ThreadSummary {
    const { project, provider, account } = this.check(params);
    const incognito = checkIncognito(params, project, placed !== undefined);

    const now = Date.now();
    const { model, effort, speed } = checkSelection(provider, account.id, params.model ?? defaultModel(provider), params.effort ?? null, params.speed ?? null, held);
    const contextMode = checkContext(provider, params.context);
    const id = placed?.id ?? newId('thr_');
    // A worktree's directory is the core's own and uses the configured storage;
    // anything a client names has to be inside it. A draft with no directory
    // named gets a new folder of its own, made once everything else passed;
    // an incognito one gets it in the data directory, away from the drafts.
    const cwd =
      params.cwd !== undefined && params.cwd.length > 0
        ? placed !== undefined
          ? params.cwd
          : checkCwd(project, params.cwd)
        : incognito
          ? this.makeIncognito(id, project, beforeMutation)
          : project.kind === 'drafts'
            ? makeDraftFolder(project.path, publish ? draftFolderName(titleOf(params.title), new Date(now)) : `${draftFolderName('Draft', new Date(now))}-${id.slice(4)}`,
              beforeMutation ? path => beforeMutation({ threadId: id, project, path, branch: null, kind: 'draft' }) : undefined)
            : project.path;
    const thread: ThreadSummary = {
      id,
      ...(placed?.parentThreadId ? { parentThreadId: placed.parentThreadId } : {}), ...(contextMode ? { contextMode } : {}),
      ...(incognito ? { incognito: true as const } : {}),
      projectId: project.id,
      title: titleOf(params.title),
      titleSource: 'prompt',
      providerId: provider.id,
      accountId: account.id,
      model,
      effort,
      speed,
      cwd,
      branch: placed?.branch ?? null,
      branchNamingPending: placed?.branchNamingPending ?? false,
      ...(placed?.worktreeStart ? { worktreeStart: placed.worktreeStart } : {}),
      permissionMode: params.permissionMode ?? 'default',
      status: 'idle',
      unread: false,
      archived: false,
      pinned: false,
      sessionId: null,
      sessionGeneration: 0,
      selectionVersion: 0,
      load: null,
      context: null,
      createdAt: now,
      updatedAt: now,
    };
    return publish ? this.publish(thread) : thread;
  }

  publish(thread: ThreadSummary): ThreadSummary {
    const project = thread.projectId ? this.core.projects.require(thread.projectId) : null;
    this.core.journal.append({ type: 'thread.created', threadId: thread.id, version: 1, payload: thread }, () => this.core.journal.putThread(thread));
    // Capture inherited shared authority before an idle child can outlive its parent's board goal.
    if (thread.parentThreadId) this.core.sharedAccess.bound(thread.id);
    this.core.bus.emit('thread.created', thread);
    if (project?.archived) this.core.projects.archive(project.id, false);
    return thread;
  }

  private makeIncognito(id: ThreadId, project: Project, beforeMutation?: BeforeDraftMutation): string {
    if (beforeMutation) {
      const path = join(incognitoRoot(this.core.dataDir), id);
      if (existsSync(path)) throw refused(`the incognito folder already exists: ${path}`, { path });
      beforeMutation({ threadId: id, project, path, branch: null, kind: 'incognito' });
    }
    return makeIncognitoFolder(this.core.dataDir, id);
  }

  validate(params: CreateParams): void {
    const { project, provider, account } = this.check(params);
    checkIncognito(params, project, params.worktree !== undefined);
    checkSelection(provider, account.id, params.model ?? defaultModel(provider), params.effort ?? null, params.speed ?? null);
    checkContext(provider, params.context);
    if (params.cwd) checkCwd(project, params.cwd);
  }

  check(params: CreateParams): { project: Project; provider: ProviderDescriptor; account: Account } {
    const project = this.core.projects.require(params.projectId);
    const provider = this.core.providers.require(params.providerId);
    const account = this.core.accounts.require(params.accountId);
    if (account.providerId !== provider.id) throw refused('the account belongs to another provider', { accountId: account.id, providerId: provider.id });
    return { project, provider, account };
  }
}
