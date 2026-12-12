import type { Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

export const DESIGN_SCENARIOS: Record<string, Scenario> = {
  'design artboards share edits within a project and removing a frame clears its pins': async env => {
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder() });
    const thread = (projectId: string) => env.call('threads.create', { projectId, providerId: 'echo', accountId: account.id });
    const { id: threadId } = await thread(project.id);
    const peer = await thread(project.id);
    const other = await thread((await env.call('projects.add', { path: await env.newFolder() })).id);
    const { slug } = await env.call('design.create', { threadId, title: 'Review flow' });
    const target = { threadId, slug };
    const frame = { id: 'phone', title: 'Phone', file: 'frames/phone.html', x: 0, y: 0, width: 390, height: 844 };
    const html = '<main>Join</main>';
    const doc = await env.call('design.frame.write', { ...target, frame, html });
    const tokensCss = ':root { --gap: 8px; }';
    const saved = await env.call('design.save', { ...target, document: { ...doc, title: 'Sign up' }, tokensCss });
    await env.call('design.annotate', { ...target, annotation: { frameId: frame.id, x: 20, y: 10, text: 'Align' } });
    const stale = await env.call('design.save', { ...target, document: saved, tokensCss: '' }).then(() => false, () => true);
    check(stale, 'a stale save overwrote a newer pin');
    const shared = await env.call('design.get', { threadId: peer.id, slug });
    check(shared.document.title === 'Sign up' && shared.frames.phone === html && shared.tokensCss === tokensCss, 'missing project edits');
    check(shared.document.annotations[0]?.text === 'Align', 'missing pin');
    check(!(await env.call('design.list', { threadId: other.id })).some(item => item.slug === slug), 'another project saw the design');
    const removed = await env.call('design.frame.remove', { ...target, frameId: frame.id });
    check(!removed.annotations.length && !removed.frames.some(item => item.id === frame.id), 'the frame or its pin survived removal');
    const extraction = await env.call('design.extractSystem', target);
    check((await env.call('design.get', target)).tokensCss === (extraction.tokenCount ? extraction.tokensCss : tokensCss), 'extracted tokens were not saved');
    check((await env.call('design.delete', target)).deleted, 'design was not deleted');
    check(!(await env.call('design.delete', target)).deleted, 'a second delete reported success');
    const imported = await env.call('design.import', { ...target, source: { kind: 'claude-design', fileName: 'join.html', html } });
    const bundle = await env.call('design.get', target);
    check(imported.framesImported === 1 && bundle.frames[bundle.document.frames[0]!.id]?.includes('Join'), 'import lost the frame');
  },
};
