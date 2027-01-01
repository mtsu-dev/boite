import type { PanelApp, PanelAppSummary, PanelAppsRpcMethods, RpcEvents } from '@boite/contracts';
import { secureId } from '../secure-id';
import type { FakeContext, FakeMethods } from './context';
import { refusal } from './shared';

function summary({ id, name, projectId, threadId, mission, version, stateVersion, pinned }: PanelApp): PanelAppSummary {
  return { id, name, projectId, threadId, mission, version, stateVersion, pinned };
}

export function panelAppMethods(ctx: FakeContext): Pick<FakeMethods, keyof PanelAppsRpcMethods> {
  const apps = new Map<string, PanelApp>();
  const revisions = new Map<string, string[]>();

  function project(threadId: string) {
    if (!ctx.settingsInForce().panelApps) throw refusal('Panel apps are off');
    const thread = ctx.thread(threadId);
    if (thread.archived || (thread.projectId && !ctx.projects.some(p => p.id === thread.projectId && !p.archived))) {
      throw refusal('threadId: expected an active conversation');
    }
    return thread.projectId ?? undefined;
  }
  function visible(threadId: string) {
    const projectId = project(threadId);
    return [...apps.values()].filter(a => {
      const owner = ctx.threads.get(a.threadId);
      return (owner?.projectId ?? undefined) === projectId && !owner?.archived && a.projectId === projectId
        && (a.threadId === threadId || (a.pinned && ctx.bus.principal !== 'agent'));
    });
  }
  function target(p: { threadId: string; id: string }) {
    const app = visible(p.threadId).find(a => a.id === p.id);
    if (!app) throw refusal('id: unknown panel app');
    return app;
  }
  function checked(p: { threadId: string; id: string; version: number }) {
    const app = target(p);
    if (p.version !== app.version) throw refusal('version: stale app');
    return app;
  }
  function changed(app: PanelApp, change: RpcEvents['panelApps.changed']['change'] = 'update', threadId = app.threadId) {
    ctx.emit('panelApps.changed', { id: app.id, threadId, projectId: app.projectId, change });
    return structuredClone(app);
  }
  function publish(app: PanelApp, html: string) {
    revisions.get(app.id)!.push(html);
    app.html = html;
    app.version++;
    return changed(app);
  }
  return {
    'panelApps.list': async p => visible(p.threadId).map(summary),
    'panelApps.read': async p => {
      const app = target(p);
      return structuredClone(p.knownVersion === app.version ? { ...app, html: '' } : app);
    },
    'panelApps.create': async p => {
      const app: PanelApp = {
        projectId: project(p.threadId), threadId: p.threadId, id: 'app_' + secureId(), name: p.name, mission: p.mission,
        version: 1, stateVersion: 1, html: p.html, state: p.state === undefined ? {} : structuredClone(p.state), pinned: false, sources: [],
      };
      apps.set(app.id, app);
      revisions.set(app.id, [app.html]);
      return changed(app, 'open');
    },
    'panelApps.open': async p => summary(changed(target(p), 'open', p.threadId)),
    'panelApps.update': async p => {
      const app = checked(p);
      app.name = p.name ?? app.name;
      app.mission = p.mission ?? app.mission;
      return publish(app, p.html ?? app.html);
    },
    'panelApps.restore': async p => {
      const app = checked(p);
      const html = revisions.get(p.id)![p.restore - 1];
      if (!html || p.restore >= app.version) throw refusal('restore: expected an earlier version');
      return publish(app, html);
    },
    'panelApps.pin': async p => {
      const app = target(p);
      if (!app.projectId) throw refusal('pinned: expected an app of a project, where other conversations can show it');
      app.pinned = p.pinned;
      return summary(changed(app));
    },
    'panelApps.save': async p => {
      const app = checked(p);
      if (app.stateVersion !== p.stateVersion) throw refusal('stateVersion: stale state');
      app.state = structuredClone(p.state);
      app.stateVersion++;
      return changed(app, 'data');
    },
    'panelApps.request': async p => {
      const app = target(p);
      if (app.sources.length >= 12) throw refusal('sources: remove a source before adding a thirteenth');
      const spec = p.spec;
      if (spec.kind === 'file' && (spec.path.includes('\\') || spec.path.split('/').some(part => !part || part.startsWith('.')))) {
        throw refusal('spec.path: expected a relative project file');
      }
      if (spec.kind === 'https') {
        const url = new URL(spec.url);
        if (url.protocol !== 'https:' || url.username || url.password || url.search || url.hash) throw refusal('spec.url: expected public HTTPS');
      }
      app.sources.push({ id: 'src_' + secureId(), approved: false, spec: structuredClone(spec) });
      return changed(app, 'data');
    },
    'panelApps.allow': async p => {
      const app = target(p);
      const source = app.sources.find(s => s.id === p.sourceId);
      if (!source) throw refusal('sourceId: unknown source');
      source.approved = true;
      // The fake never reads the host filesystem or network.
      source.value = source.spec.kind === 'thread' ? { status: ctx.thread(app.threadId).status } : {};
      return changed(app, 'data');
    },
    'panelApps.revoke': async p => {
      const app = target(p);
      if (!app.sources.some(s => s.id === p.sourceId)) throw refusal('sourceId: unknown source');
      app.sources = app.sources.filter(s => s.id !== p.sourceId);
      return changed(app, 'data');
    },
    'panelApps.remove': async p => {
      const app = checked(p);
      apps.delete(app.id);
      revisions.delete(app.id);
      changed(app, 'remove');
      return { removed: true };
    },
  };
}
