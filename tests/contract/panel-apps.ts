import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

export const PANEL_APP_SCENARIOS: Record<string, Scenario> = {
  'panel apps share a pin without losing the maintaining thread, state or source permissions': async env => {
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo');
    check(account, 'missing echo account');
    const project = await env.call('projects.add', { path: await env.newFolder() });
    const thread = () => env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id });
    const { id: threadId } = await thread();
    const viewer = await thread();
    const before = await env.call('settings.get', {});
    try {
      await env.call('settings.set', { panelApps: true });
      const html = '<output>Chapters</output>';
      const app = await env.call('panelApps.create', { threadId, name: 'Book', mission: 'Track chapters', html, state: 4 });
      const target = { threadId, id: app.id };
      const shared = { threadId: viewer.id, id: app.id };
      check(!(await env.call('panelApps.list', { threadId: viewer.id })).length, 'unpinned app visible to another thread');
      await env.call('panelApps.pin', { ...target, pinned: true });
      const opened = await env.call('panelApps.open', shared);
      check(opened.id === app.id && opened.threadId === threadId && opened.pinned, 'opening a pin changed its owner');

      const edit = { ...shared, version: app.version, stateVersion: app.stateVersion, state: 5 };
      await env.call('panelApps.save', edit);
      const stale = await env.call('panelApps.save', { ...edit, state: 6 }).then(() => null, failure);
      check(stale?.code === RpcErrorCode.Refused, 'stale state overwrote the latest save');
      const updated = await env.call('panelApps.update', { ...target, version: app.version, html: '<p>Progress</p>' });
      check(updated.state === 5 && updated.html !== html, 'publishing code lost progress');
      const restored = await env.call('panelApps.restore', { ...target, version: updated.version, restore: app.version });
      check(restored.version > updated.version && restored.html === html && restored.state === 5, 'restore rolled back state');

      const requested = await env.call('panelApps.request', { ...target, spec: { kind: 'thread' } });
      const source = requested.sources[0];
      check(source && !source.approved && source.value === undefined, 'source read before approval');
      const grant = { ...target, sourceId: source.id };
      await env.call('panelApps.allow', grant);
      const data = await env.call('panelApps.read', { ...shared, knownVersion: restored.version });
      check(data.html === '' && data.sources[0]?.approved, 'data refresh lost approval or resent cached HTML');
      check(!(await env.call('panelApps.revoke', grant)).sources.length, 'revoked source still present');
      await env.call('panelApps.remove', { ...target, version: restored.version });
      check(!(await env.call('panelApps.list', { threadId: viewer.id })).length, 'deleted pin still listed');
    } finally {
      await env.call('settings.set', { panelApps: before.panelApps ?? false });
    }
  },
};
