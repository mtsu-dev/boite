/** Projects, their files and the Claude Code and Codex sessions they can import. */
import { DEVICE_HOME_CREDENTIAL_STORES, DEVICE_SECRET_DIRS, PROJECT_NAME_MAX, RpcErrorCode, experimentStartRefusal, type ImportableSession, type Project, type ProjectBrowseRefusedData, type Thread, type ThreadId, type Turn } from '@boite/contracts';
import { RpcFailure } from '../client';
import { missingFolder, pathKey } from './checks';
import { FAKE_FILES, scoreFakeFile } from './files';
import { IMPORT_LIST_MS } from './providers';
import { DATA_DIR, FAKE_DRAFTS_PATH, toSummary } from './shared';
import { putAway } from './threads';
import { archiveProject, describedProject, requireFakeFolder } from './project-archive';
import type { FakeContext, FakeMethods } from './context';

/** The fake's roots are its account directories, never host paths. */
function importAccounts(ctx: FakeContext, session: ImportableSession): string[] {
  if (session.accountIds) return session.accountIds;
  const owner = ctx.accounts.find(account => account.id === session.accountId);
  if (!owner) return [session.accountId];
  return ctx.accounts.filter(account => account.providerId === owner.providerId && account.isolationDir === owner.isolationDir).map(account => account.id);
}

function allowImport(ctx: FakeContext): void {
  const message = experimentStartRefusal('session-import', ctx.core.version);
  if (message !== null) throw new RpcFailure({ code: RpcErrorCode.Refused, message, data: { reason: 'experiment-off' } });
}

const ABSOLUTE = /^([A-Za-z]:[\\/]|[\\/])/;

/** The core's `folderToAdd`: an absolute path up to 4096 characters, and a name that fits; an empty one is the folder's. */
export function folderToAdd(value: unknown, method: string): { path: string; name?: string } {
  const raw = (value ?? {}) as Record<string, unknown>;
  const path = typeof raw.path === 'string' ? raw.path.trim() : '';
  const where = 'an absolute path to an existing directory on this machine';
  if (!path || path.length > 4096 || !ABSOLUTE.test(path)) {
    const relative = path && path.length <= 4096 ? { path, reason: 'relative' } satisfies Partial<ProjectBrowseRefusedData> : {};
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${method}.path must be ${where}${path ? `, got ${path.slice(0, 200)}` : ''}`, data: { field: 'path', expected: where, ...relative } });
  }
  if (raw.name === undefined) return { path };
  const name = typeof raw.name === 'string' ? raw.name.trim() : null;
  if (name === null || name.length > PROJECT_NAME_MAX || /\p{Cc}/u.test(name)) {
    const expected = `a string of up to ${PROJECT_NAME_MAX} characters after trimming, without control characters`;
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${method}.name must be ${expected}`, data: { field: 'name', expected } });
  }
  return name === '' ? { path } : { path, name };
}

/** The fake machine's home folder, which holds `DATA_DIR`. */
const HOME = 'C:\\Users\\you';

export function inFakeCredentialStore(path: string): boolean {
  const key = pathKey(path), home = pathKey(HOME);
  return DEVICE_HOME_CREDENTIAL_STORES.some(name => {
    const root = pathKey(`${home}/${name}`);
    return key === root || key.startsWith(`${root}/`);
  });
}

export function inFakeDataFolder(path: string): boolean {
  const key = pathKey(path), data = pathKey(DATA_DIR);
  return key === data || key.startsWith(`${data}/`);
}

/** The core's `assertDeviceProjectFolder`, without links to follow: not boite's data folder, not the home folder or above, not a folder that holds keys. */
function deviceProjectFolder(path: string): void {
  const key = pathKey(path), home = pathKey(HOME);
  if (inFakeDataFolder(path)) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `a paired device does not add boite's data folder, or a folder inside it, as a project: ${path}`, data: { field: 'path', path, reason: 'device-kept', expected: 'a folder outside boite\'s data folder' } });
  }
  if (home === key || home.startsWith(`${key}/`) || !key.includes('/')) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `a paired device does not add the home folder, a folder that contains it or a disk root as a project, since it holds every login on this machine; add a folder inside it, or add ${path} on the owner's machine`, data: { field: 'path', path, reason: 'device-kept', expected: `a folder inside ${HOME}, not ${HOME} itself or a parent of it` } });
  }
  if (inFakeCredentialStore(path) || key.split('/').some(part => DEVICE_SECRET_DIRS.has(part))) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: `a paired device does not add a folder that holds keys or tokens as a project: ${path}`, data: { field: 'path', path, reason: 'device-kept', expected: 'a project folder outside credential stores' } });
  }
}

/** A checked folder registered on `ctx`, as the core's `ProjectStore.add`: the project already there answers as it is, out of the archive. */
export function addFakeProject(ctx: FakeContext, folder: { path: string; name?: string }): { project: Project; added: boolean } {
  const { path } = folder;
  const key = pathKey(path);
  const isDrafts = key === pathKey(FAKE_DRAFTS_PATH);
  if (missingFolder(path)) {
    throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'a project path must be an existing directory', data: { field: 'path', path, reason: 'missing', expected: 'a readable folder' } satisfies ProjectBrowseRefusedData });
  }
  // As the core on Windows: the same folder in another case is the project already there.
  const existing = ctx.projects.find((p) => pathKey(p.path) === key);
  if (existing) return { project: existing.archived ? archiveProject(ctx, existing.id, false) : describedProject(ctx, existing), added: false };
  const removed = ctx.removedProjects.get(key);
  if (removed) {
    const project = { ...removed.project, name: folder.name ?? removed.project.name };
    delete project.archived;
    ctx.removedProjects.delete(key);
    ctx.projects.push(project);
    for (const thread of removed.threads) {
      if (removed.open.has(thread.id)) {
        thread.archived = false;
        thread.archivedAt = null;
      }
      ctx.threads.set(thread.id, thread);
    }
    const summary = describedProject(ctx, project);
    ctx.emit('project.added', summary);
    for (const thread of removed.threads) ctx.emit('thread.created', structuredClone(toSummary(thread)));
    ctx.emit('thread.deletionsUpdated', {});
    return { project: summary, added: true };
  }
  const project: Project = {
    id: `p-${++ctx.seq}`,
    name: folder.name ?? path.split(/[\\/]/).filter(Boolean).pop() ?? path,
    path,
    createdAt: ctx.now(),
    // The fake treats user-added folders as repositories. Drafts are a system folder.
    repository: !isDrafts,
    ...(isDrafts ? { kind: 'drafts' as const } : {}),
  };
  ctx.projects.push(project);
  const summary = describedProject(ctx, project);
  ctx.emit('project.added', summary);
  return { project: summary, added: true };
}

export function projectMethods(ctx: FakeContext) {
  return {
    'projects.list': async () => {
      return ctx.projects.map((project) => describedProject(ctx, project));
    },
    'projects.git': async (params) => {
      const id = params?.projectId;
      if (typeof id !== 'string' || !id) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'projects.git.projectId must be a registered project id', data: { field: 'projectId' } });
      const project = ctx.projects.find(row => row.id === id);
      if (!project) throw ctx.notFound('project', id);
      if (ctx.goneFolders.has(pathKey(project.path))) return { repository: false, missing: true };
      return project.repository === undefined ? {} : { repository: project.repository };
    },
    'projects.rename': async (params) => {
      const project = ctx.projects.find(p => p.id === params.projectId);
      if (!project) throw ctx.notFound('project', params.projectId);
      const name = typeof params.name === 'string' ? params.name.trim() : '';
      if (!name || name.length > PROJECT_NAME_MAX || /\p{Cc}/u.test(name)) {
        const expected = `a string of 1 to ${PROJECT_NAME_MAX} characters after trimming, without control characters`;
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `projects.rename.name must be ${expected}`, data: { field: 'name', expected } });
      }
      if (project.kind === 'drafts') {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the drafts project has a localized system name', data: { field: 'projectId', projectId: project.id, expected: 'a project other than the drafts' } });
      }
      if (project.name !== name) {
        project.name = name;
        ctx.emit('project.updated', describedProject(ctx, project));
      }
      return describedProject(ctx, project);
    },
    'projects.setAutoArchiveMergedPr': async (params) => {
      const project = ctx.projects.find(project => project.id === params.projectId);
      if (!project) throw ctx.notFound('project', params.projectId);
      if (typeof params.enabled !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'projects.setAutoArchiveMergedPr.enabled must be a boolean', data: { field: 'enabled', expected: 'true or false' } });
      project.autoArchiveMergedPr = params.enabled;
      if (!params.enabled) {
        for (const thread of ctx.threads.values()) {
          if (thread.projectId !== project.id || !thread.archived || thread.parentThreadId || thread.archiveReason?.type !== 'pr-merged') continue;
          thread.archived = false;
          thread.doneAt = null;
          thread.archivedAt = null;
          delete thread.archiveReason;
          const state = ctx.mergedPrArchive.get(thread.id);
          if (state) ctx.mergedPrArchive.set(thread.id, { ...state, generation: state.generation + 1 });
          ctx.touch(thread);
        }
      }
      const summary = describedProject(ctx, project);
      ctx.emit('project.updated', summary);
      return summary;
    },
    'projects.setAutoRemoveWorktrees': async (params) => {
      const project = ctx.projects.find(project => project.id === params.projectId);
      if (!project) throw ctx.notFound('project', params.projectId);
      if (typeof params.enabled !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'projects.setAutoRemoveWorktrees.enabled must be a boolean', data: { field: 'enabled', expected: 'true or false' } });
      project.autoRemoveWorktrees = params.enabled;
      const summary = describedProject(ctx, project);
      ctx.emit('project.updated', summary);
      return summary;
    },
    'projects.setWorktreeDefault': async (params) => {
      const project = ctx.projects.find(p => p.id === params.projectId);
      if (!project) throw ctx.notFound('project', params.projectId);
      if (typeof params.enabled !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'projects.setWorktreeDefault.enabled must be a boolean', data: { field: 'enabled', expected: 'true or false' } });
      if (params.enabled) requireFakeFolder(ctx, project);
      if (params.enabled && (project.kind === 'drafts' || project.repository === false)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'projects.setWorktreeDefault.projectId must name a Git repository', data: { field: 'projectId', projectId: project.id, expected: 'a Git repository other than the drafts project' } });
      if ((project.worktreeDefault === true) !== params.enabled) {
        if (params.enabled) project.worktreeDefault = true;
        else delete project.worktreeDefault;
        ctx.emit('project.updated', describedProject(ctx, project));
      }
      return describedProject(ctx, project);
    },
    'projects.archive': async (params) => archiveProject(ctx, params.projectId, params.archived ?? true),
    'projects.browse': async (params) => {
      const { path = '/workspace' } = params;
      if (!ABSOLUTE.test(path)) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'projects.browse.path must be an absolute directory path', data: { field: 'path', path, reason: 'relative', expected: 'an absolute path' } satisfies ProjectBrowseRefusedData });
      }
      // A path under a "missing" segment is not there, as the core answers for a folder it cannot list.
      if (missingFolder(path)) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `projects.browse.path: cannot read directory "${path}": ENOENT: no such file or directory, scandir '${path}'`, data: { field: 'path', path, reason: 'missing', expected: 'a readable folder' } satisfies ProjectBrowseRefusedData });
      }
      return {
        path, parent: path === '/' ? null : '/', directories: path === '/workspace' ? [
          { name: 'boite', path: '/workspace/boite' }, { name: 'notes', path: '/workspace/notes' }
        ] : []
      };
    },
    'projects.add': async (params) => {
      const folder = folderToAdd(params, 'projects.add');
      if (ctx.bus.principal === 'session') deviceProjectFolder(folder.path);
      return addFakeProject(ctx, folder).project;
    },
    'projects.drafts': async () => {
      return addFakeProject(ctx, { path: FAKE_DRAFTS_PATH, name: 'Drafts' }).project;
    },
    'projects.remove': async (params) => {
      const project = ctx.projects.find(p => p.id === params.projectId);
      if (!project) throw ctx.notFound('project', params.projectId);
      if (project.kind === 'drafts') {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'the drafts project cannot be removed: a thread with no folder lands in it', data: { field: 'projectId', projectId: project.id, expected: 'a project other than the drafts' } });
      }
      if (ctx.agents.referencesProject(params.projectId)) {
        throw new RpcFailure({
          code: RpcErrorCode.Refused,
          message: 'this project is referenced by persistent agents; keep it registered to preserve their workspaces and shared context',
          data: { projectId: params.projectId }
        });
      }
      const threads = [...ctx.threads.values()].filter((thread) => thread.projectId === params.projectId);
      const incognito = new Set(threads.filter(thread => thread.incognito).map(thread => thread.id));
      const retained = (thread: Thread) => !incognito.has(thread.id) && (!thread.parentThreadId || !incognito.has(thread.parentThreadId));
      const open = threads.filter(thread => !thread.archived);
      for (const thread of open) {
        thread.archived = true;
        thread.archivedAt = ctx.now();
        ctx.touch(thread);
      }
      await Promise.all(threads.map(thread => putAway(ctx, thread)));
      ctx.removedProjects.set(pathKey(project.path), { project, threads: threads.filter(retained), open: new Set(open.filter(retained).map(thread => thread.id)) });
      ctx.projects = ctx.projects.filter(p => p.id !== project.id);
      for (const thread of threads) {
        ctx.threads.delete(thread.id);
        ctx.emit('thread.removed', { threadId: thread.id, undoable: retained(thread) });
      }
      ctx.emit('thread.deletionsUpdated', {});
      ctx.emit('project.removed', { projectId: params.projectId });
      return { ok: true };
    },
    'projects.files': async (params) => {
      if (!ctx.projects.some((p) => p.id === params.projectId)) {
        throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `unknown project ${params.projectId}` });
      }
      const limit = Math.max(1, Math.min(200, params.limit ?? 50));
      const scored = FAKE_FILES.map((path) => ({ path, score: scoreFakeFile(params.query, path) }))
        .filter((entry) => entry.score > 0)
        .sort((a, b) => b.score - a.score || a.path.length - b.path.length || (a.path < b.path ? -1 : 1));
      return { files: scored.slice(0, limit).map((entry) => entry.path), total: scored.length, capped: false };
    },
    'imports.list': async (params) => {
      allowImport(ctx);
      if (!ctx.projects.some((p) => p.id === params.projectId)) throw ctx.notFound('project', params.projectId);
      await new Promise((resolve) => setTimeout(resolve, IMPORT_LIST_MS));
      // Newest first, the core's order.
      return structuredClone(
        ctx.importable
          .filter((session) => session.projectId === params.projectId)
          .sort((a, b) => b.updatedAt - a.updatedAt)
          .map(({ projectId: _p, ...session }) => ({ ...session, accountIds: importAccounts(ctx, session) }))
      );
    },
    'imports.run': async (params) => {
      allowImport(ctx);
      const project = ctx.projects.find((p) => p.id === params.projectId);
      if (!project) throw ctx.notFound('project', params.projectId);
      const session = ctx.importable.find((entry) => entry.projectId === params.projectId && entry.sessionId === params.sessionId && importAccounts(ctx, entry).includes(params.accountId));
      if (!session) {
        throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `no transcript for session ${params.sessionId}`, data: { sessionId: params.sessionId } });
      }
      if (session.threadId !== null) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'this session is already a thread', data: { sessionId: params.sessionId, threadId: session.threadId } });
      }
      await new Promise((resolve) => setTimeout(resolve, IMPORT_LIST_MS));
      const id: ThreadId = `t-${++ctx.seq}`;
      const turnA: Turn = { id: `turn-${id}-1`, threadId: id, status: 'done', queuedAt: session.startedAt, startedAt: session.startedAt, finishedAt: session.startedAt + 4_000, usage: null, error: null };
      const turnB: Turn = { id: `turn-${id}-2`, threadId: id, status: 'done', queuedAt: session.updatedAt - 9_000, startedAt: session.updatedAt - 9_000, finishedAt: session.updatedAt, usage: null, error: null };
      const thread: Thread = {
        id,
        projectId: params.projectId,
        title: session.title,
        titleSource: 'agent',
        providerId: session.providerId,
        accountId: params.accountId,
        model: session.providerId === 'codex' ? 'gpt-6-astra' : 'claude-sonnet-5-5',
        effort: null,
        cwd: project.path,
        branch: null,
        permissionMode: 'default',
        status: 'idle',
        unread: false,
        archived: false,
        pinned: false,
        sessionId: session.sessionId,
        load: null,
        context: null,
        createdAt: session.startedAt,
        updatedAt: session.updatedAt,
        commands: [],
        messagesBefore: null,
        turns: [turnA, turnB],
        messages: [
          { id: `${id}-m1`, threadId: id, turnId: turnA.id, role: 'user', parts: [{ type: 'text', text: 'Where does the shell look for a core, in what order?' }], state: 'complete', createdAt: turnA.queuedAt },
          {
            id: `${id}-m2`, threadId: id, turnId: turnA.id, role: 'assistant', state: 'complete', createdAt: turnA.queuedAt + 1_000,
            parts: [
              { type: 'thinking', text: 'The order lives in the Rust side, next to the sidecar lookup.' },
              { type: 'tool', toolId: `${id}-tool-1`, name: 'Grep', input: { pattern: 'boite-core', path: 'apps/shell/src-tauri/src' }, output: 'apps/shell/src-tauri/src/core.rs:41\napps/shell/src-tauri/src/core.rs:58', status: 'done' },
              { type: 'text', text: 'Three places, in order: the sidecar beside the exe, `BOITE_CORE` in the environment, then `bun run core` from the repository.' }
            ]
          },
          { id: `${id}-m3`, threadId: id, turnId: turnB.id, role: 'user', parts: [{ type: 'text', text: 'Write that down in docs/releasing.md' }], state: 'complete', createdAt: turnB.queuedAt },
          { id: `${id}-m4`, threadId: id, turnId: turnB.id, role: 'assistant', state: 'complete', createdAt: turnB.queuedAt + 2_000, parts: [{ type: 'text', text: 'Done: a short list under "Where the shell looks for a core".' }] }
        ]
      };
      ctx.threads.set(id, thread);
      session.threadId = id;
      ctx.emit('thread.created', structuredClone(toSummary(thread)));
      return structuredClone(toSummary(thread));
    },
  } satisfies Partial<FakeMethods>;
}
