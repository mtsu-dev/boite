import { markFeature, type PanelApp, type PanelAppSummary, type PanelSource, type RpcEvents } from '@boite/contracts';
import type { Core } from './core.ts';
import { refused, requiredText } from './errors.ts';
import { newId } from './ids.ts';
import { erasePanelApp } from './journal/panel-apps.ts';
import type { Identity } from './sessions.ts';
import { checkPanelSource, readPanelSource } from './panel-sources.ts';
import { requireAgent } from './threads/agentless.ts';

markFeature('boite-feature:panel-apps');

const INDEX = 'panel-apps';
const codeKey = (id: string, version: number) => `panel-code:${id}:${version}`;
const stateKey = (id: string) => `panel-state:${id}`;
const sourceKey = (id: string) => `panel-sources:${id}`;

function publicText(core: Core, field: string, value: string): string {
  if (core.secrets.maskAll(value) !== value) throw refused(`${field}: remove the secret before publishing`, { field });
  return value;
}

function label(core: Core, value: unknown, field: string, limit: number): string {
  return publicText(core, field, requiredText(value, field, limit).trim().replace(/\s+/g, ' '));
}

function stateOf(core: Core, value: unknown): unknown {
  const json = JSON.stringify(value);
  if (json === undefined || Buffer.byteLength(json) > 512 * 1024) {
    throw refused('state: expected JSON up to 512 KiB', { field: 'state' });
  }
  if (!core.secrets.masks.empty) JSON.parse(json, (key, item) => {
    publicText(core, 'state', key);
    if (typeof item === 'string') publicText(core, 'state', item);
    return item;
  });
  return value;
}

function codeOf(core: Core, value: unknown): string {
  return publicText(core, 'html', requiredText(value, 'html', 1024 * 1024));
}

function checkVersion(app: PanelAppSummary, version: number): void {
  if (app.version !== version) throw refused('version: read the current app before editing it', { version: app.version });
}

function index(core: Core): PanelAppSummary[] {
  return (core.journal.getSetting(INDEX) as PanelAppSummary[] | null) ?? [];
}

function sources(core: Core, id: string): PanelSource[] {
  return (core.journal.getSetting(sourceKey(id)) as PanelSource[] | null) ?? [];
}

function read(core: Core, app: PanelAppSummary, knownVersion?: number): PanelApp {
  return {
    ...app, html: knownVersion === app.version ? '' : core.journal.getSetting(codeKey(app.id, app.version)) as string,
    state: core.journal.getSetting(stateKey(app.id)), sources: sources(core, app.id),
  };
}

function changed(core: Core, app: PanelAppSummary, change: RpcEvents['panelApps.changed']['change'], threadId = app.threadId): void {
  core.bus.emit('panelApps.changed', { id: app.id, threadId, projectId: app.projectId, change });
}

function available(core: Core, app: PanelAppSummary): boolean {
  const thread = core.journal.getThread(app.threadId);
  const project = app.projectId && core.journal.getProject(app.projectId);
  return thread?.projectId === app.projectId && !thread?.archived && !!project && !project.archived;
}

/** One cancellable job per approved grant. Only its own snapshot is replaced after I/O. */
class Connections {
  private readonly visibility = new Map<string, boolean>();
  readonly jobs = new Map<string, { stop: () => void; refresh: () => void; threadId?: string }>();
  readonly unsubscribe: () => void;
  constructor(readonly core: Core) {
    this.unsubscribe = core.bus.onCommitted((name, payload) => {
      if (name === 'settings.updated' || name === 'thread.removed' || name === 'thread.created' || name.startsWith('project.')) this.sync();
      if (name === 'thread.updated') {
        const thread = payload as RpcEvents['thread.updated'];
        for (const job of this.jobs.values()) if (job.threadId === thread.id) job.refresh();
      }
    });
    this.sync();
  }

  close(): void {
    this.unsubscribe();
    for (const job of this.jobs.values()) job.stop();
    this.jobs.clear();
  }

  sync(): void {
    const wanted = new Set<string>();
    const present = new Set<string>();
    if (this.core.settings.get().panelApps) {
      for (const app of index(this.core)) {
        present.add(app.id);
        const visible = available(this.core, app);
        const previous = this.visibility.get(app.id);
        this.visibility.set(app.id, visible);
        if (previous !== undefined && previous !== visible) changed(this.core, app, visible ? 'update' : 'remove');
        if (!visible) continue;
        const grants = sources(this.core, app.id).filter(source => source.approved);
        for (const grant of grants) {
          wanted.add(grant.id);
          if (!this.jobs.has(grant.id)) this.start(app, grant);
        }
      }
    }
    for (const id of this.visibility.keys()) if (!present.has(id)) this.visibility.delete(id);
    for (const [id, job] of this.jobs) if (!wanted.has(id)) {
      job.stop();
      this.jobs.delete(id);
    }
  }

  private start(app: PanelAppSummary, grant: PanelSource): void {
    const { core } = this;
    const controller = new AbortController();
    const { signal } = controller;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let running = false;
    const refresh = async () => {
      if (running || signal.aborted) return;
      running = true;
      try {
        if (!core.settings.get().panelApps || !available(core, app)) return;
        const result = await readPanelSource(core, app.threadId, grant.spec, signal)
          .then(value => ({ value }), () => ({ error: 'unavailable' }));
        if (signal.aborted || !core.settings.get().panelApps || !available(core, app)) return;
        const rows = sources(core, app.id);
        const i = rows.findIndex(row => row.id === grant.id && row.approved);
        if (i < 0) return;
        const next = { id: grant.id, spec: grant.spec, approved: true, ...result };
        if (JSON.stringify(rows[i]) === JSON.stringify(next)) return;
        rows[i] = next;
        core.journal.setSetting(sourceKey(app.id), rows);
        changed(core, app, 'data');
      } catch {
        if (!signal.aborted) core.log('warn', 'Could not refresh a panel app source');
      } finally {
        running = false;
        if (!signal.aborted) timer = setTimeout(refresh, grant.spec.kind === 'file' ? 5000 : 60_000);
      }
    };
    this.jobs.set(grant.id, {
      threadId: grant.spec.kind === 'thread' ? app.threadId : undefined,
      refresh: () => { clearTimeout(timer); void refresh(); },
      stop: () => { controller.abort(); clearTimeout(timer); },
    });
    void refresh();
  }
}

export function register(core: Core): () => void {
  const { router, journal } = core;
  const connections = new Connections(core);

  function scope(threadId: string, identity: Identity) {
    if (!core.settings.get().panelApps) throw refused('Panel apps are off in Settings > Experiments', { setting: 'panelApps' });
    const thread = core.threads.require(requiredText(threadId, 'threadId'));
    if (!thread.projectId || thread.archived || core.projects.require(thread.projectId).archived) {
      throw refused('threadId: expected an active project conversation', { threadId });
    }
    const rows = index(core);
    const visible = rows.filter(app => app.projectId === thread.projectId &&
      (app.threadId === threadId || (identity.principal !== 'agent' && app.pinned && available(core, app))));
    return { rows, visible, projectId: thread.projectId };
  }

  function target(params: { threadId: string; id: string }, identity: Identity) {
    const { visible, rows } = scope(params.threadId, identity);
    const app = visible.find(item => item.id === params.id);
    if (!app) throw refused('id: expected an app accessible from this conversation', { field: 'id' });
    return { app, rows };
  }

  function commit(rows: PanelAppSummary[], app: PanelAppSummary, write: () => void, change: RpcEvents['panelApps.changed']['change'] = 'update') {
    journal.db.transaction(() => {
      write();
      journal.setSetting(INDEX, rows);
    })();
    changed(core, app, change);
  }

  router.register('panelApps.list', (p, ctx) => scope(p.threadId, ctx.connection.identity).visible);
  router.register('panelApps.read', (p, ctx) => read(core, target(p, ctx.connection.identity).app, p.knownVersion));
  router.register('panelApps.open', (p, ctx) => {
    const { app } = target(p, ctx.connection.identity);
    changed(core, app, 'open', p.threadId);
    return app;
  });
  router.register('panelApps.create', (p, ctx) => {
    const { rows, projectId } = scope(p.threadId, ctx.connection.identity);
    requireAgent(core.threads, p.threadId);
    const app: PanelAppSummary = {
      id: newId('app_'), threadId: p.threadId, projectId, pinned: false, version: 1, stateVersion: 1,
      name: label(core, p.name, 'name', 80), mission: label(core, p.mission, 'mission', 240),
    };
    rows.push(app);
    commit(rows, app, () => {
      journal.setSetting(codeKey(app.id, 1), codeOf(core, p.html));
      journal.setSetting(stateKey(app.id), stateOf(core, p.state === undefined ? {} : p.state));
    }, 'open');
    connections.sync();
    return read(core, app);
  });
  router.register('panelApps.update', (p, ctx) => {
    const { app, rows } = target(p, ctx.connection.identity);
    checkVersion(app, p.version);
    if (p.name !== undefined) app.name = label(core, p.name, 'name', 80);
    if (p.mission !== undefined) app.mission = label(core, p.mission, 'mission', 240);
    const html = codeOf(core, p.html ?? journal.getSetting(codeKey(app.id, app.version)));
    app.version++;
    commit(rows, app, () => journal.setSetting(codeKey(app.id, app.version), html));
    return read(core, app);
  });
  router.register('panelApps.restore', (p, ctx) => {
    const { app, rows } = target(p, ctx.connection.identity);
    checkVersion(app, p.version);
    if (!Number.isSafeInteger(p.restore) || p.restore < 1 || p.restore >= app.version) throw refused('restore: expected an earlier version', {});
    const html = codeOf(core, journal.getSetting(codeKey(app.id, p.restore)));
    app.version++;
    commit(rows, app, () => journal.setSetting(codeKey(app.id, app.version), html));
    return read(core, app);
  });
  router.register('panelApps.save', (p, ctx) => {
    const { app, rows } = target(p, ctx.connection.identity);
    checkVersion(app, p.version);
    if (app.stateVersion !== p.stateVersion) throw refused('stateVersion: state changed, read it again before saving', { stateVersion: app.stateVersion });
    app.stateVersion++;
    commit(rows, app, () => journal.setSetting(stateKey(app.id), stateOf(core, p.state)), 'data');
    return read(core, app);
  });
  router.register('panelApps.pin', (p, ctx) => {
    const { app, rows } = target(p, ctx.connection.identity);
    if (typeof p.pinned !== 'boolean') throw refused('pinned: expected a boolean', {});
    app.pinned = p.pinned;
    journal.setSetting(INDEX, rows);
    changed(core, app, 'update');
    return app;
  });
  router.register('panelApps.request', (p, ctx) => {
    const { app } = target(p, ctx.connection.identity);
    const rows = sources(core, app.id);
    if (rows.length >= 12) throw refused('sources: remove a source before adding a thirteenth', {});
    const spec = checkPanelSource(p.spec);
    if (spec.kind === 'file') publicText(core, 'spec.path', spec.path);
    if (spec.kind === 'https') publicText(core, 'spec.url', spec.url);
    rows.push({ id: newId('src_'), spec, approved: false });
    journal.setSetting(sourceKey(app.id), rows);
    changed(core, app, 'data');
    return read(core, app);
  });
  for (const method of ['panelApps.allow', 'panelApps.revoke'] as const) {
    router.register(method, (p, ctx) => {
      const { app } = target(p, ctx.connection.identity);
      const rows = sources(core, app.id);
      const i = rows.findIndex(row => row.id === p.sourceId);
      if (i < 0) throw refused('sourceId: expected a source of this app', {});
      if (method === 'panelApps.allow') rows[i]!.approved = true;
      else rows.splice(i, 1);
      journal.setSetting(sourceKey(app.id), rows);
      connections.sync();
      changed(core, app, 'data');
      return read(core, app);
    });
  }
  router.register('panelApps.remove', (p, ctx) => {
    const { app, rows } = target(p, ctx.connection.identity);
    checkVersion(app, p.version);
    commit(rows.filter(row => row !== app), app, () => erasePanelApp(journal, app), 'remove');
    connections.sync();
    return { removed: true as const };
  });
  return () => connections.close();
}
