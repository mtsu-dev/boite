import { RpcErrorCode, type AgentCategoryAction, type ProjectCategory, type ThreadSummary } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

/** The code and data of a refused call. */
async function refusal(call: Promise<unknown>): Promise<{ code: number; data: Record<string, unknown> }> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, 'the call succeeded');
  return failure(error);
}

async function echoThread(env: ContractEnv, projectId: string): Promise<ThreadSummary> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account, 'no echo account');
  return env.call('threads.create', { projectId, providerId: provider.id, accountId: account.id, title: 'categories' });
}

export const PROJECT_CATEGORY_SCENARIOS: Record<string, Scenario> = {
  'project categories: made once per name, renamed, ordered, holding projects, deleted with their projects left in none, every change heard': async (env: ContractEnv) => {
    const tag = Math.random().toString(36).slice(2, 7);
    const heard: ProjectCategory[][] = [];
    const updates: { id: string; category?: string }[] = [];
    const offCategories = env.on('project.categories', ({ categories }) => heard.push(categories));
    const offProjects = env.on('project.updated', project => updates.push({ id: project.id, ...(project.category === undefined ? {} : { category: project.category }) }));
    try {
      const before = await env.call('projects.categories', {});
      const focus = await env.call('projects.addCategory', { name: `  Focus ${tag} ` });
      check(focus.name === `Focus ${tag}` && typeof focus.id === 'string', `the new category: ${JSON.stringify(focus)}`);
      const again = await env.call('projects.addCategory', { name: `focus ${tag}` });
      check(again.id === focus.id && again.name === focus.name, `the same name again: ${JSON.stringify(again)}`);
      const later = await env.call('projects.addCategory', { name: `Later ${tag}` });
      await until('the categories heard', () => heard.some(list => list.some(each => each.id === later.id)));
      const listed = await env.call('projects.categories', {});
      check(JSON.stringify(listed.slice(before.length)) === JSON.stringify([focus, later]), `the listed categories: ${JSON.stringify(listed)}`);

      for (const name of ['  ', 'x'.repeat(65)]) {
        const bad = await refusal(env.call('projects.addCategory', { name }));
        check(bad.code === RpcErrorCode.Refused && bad.data['field'] === 'name', `a bad name: ${JSON.stringify(bad)}`);
      }
      const taken = await refusal(env.call('projects.renameCategory', { categoryId: later.id, name: `FOCUS ${tag}` }));
      check(taken.code === RpcErrorCode.Refused && taken.data['field'] === 'name', `a name another category has: ${JSON.stringify(taken)}`);
      const unknown = await refusal(env.call('projects.renameCategory', { categoryId: 'cat_missing', name: 'Other' }));
      check(unknown.code === RpcErrorCode.NotFound && unknown.data['field'] === 'categoryId', `an unknown category: ${JSON.stringify(unknown)}`);
      const renamed = await env.call('projects.renameCategory', { categoryId: later.id, name: `Someday ${tag}` });
      check(renamed.id === later.id && renamed.name === `Someday ${tag}`, `the renamed category: ${JSON.stringify(renamed)}`);

      const ids = (await env.call('projects.categories', {})).map(each => each.id);
      const short = await refusal(env.call('projects.orderCategories', { categoryIds: ids.slice(1) }));
      check(short.code === RpcErrorCode.Refused && short.data['field'] === 'categoryIds', `an order missing one: ${JSON.stringify(short)}`);
      const swapped = [...ids.filter(id => id !== focus.id && id !== later.id), later.id, focus.id];
      const ordered = await env.call('projects.orderCategories', { categoryIds: swapped });
      check(JSON.stringify(ordered.map(each => each.id)) === JSON.stringify(swapped), `the new order: ${JSON.stringify(ordered)}`);

      const project = await env.call('projects.add', { path: await env.newFolder(), name: `Garden ${tag}` });
      const placed = await env.call('projects.setCategory', { projectId: project.id, categoryId: focus.id });
      check(placed.id === project.id && placed.category === focus.id, `the placed project: ${JSON.stringify(placed)}`);
      check((await env.call('projects.list', {})).find(each => each.id === project.id)?.category === focus.id, 'the listed project has no category');
      const nowhere = await refusal(env.call('projects.setCategory', { projectId: project.id, categoryId: 'cat_missing' }));
      check(nowhere.code === RpcErrorCode.NotFound && nowhere.data['field'] === 'categoryId', `an unknown category to put it in: ${JSON.stringify(nowhere)}`);

      // An agent reads and changes them by name, and its project list says where each project sits.
      const thread = await echoThread(env, project.id);
      const agent = await env.peer({ agentThreadId: thread.id });
      try {
        const read = await agent.call('agent.projectCategories', { threadId: thread.id, action: { kind: 'list' } });
        check(read.find(each => each.id === focus.id)?.projects.join() === `Garden ${tag}`, `what the agent reads: ${JSON.stringify(read)}`);
        const own = (await agent.call('agent.projects', { threadId: thread.id })).find(each => each.id === project.id);
        check(own?.category === `Focus ${tag}`, `the agent's project list: ${JSON.stringify(own)}`);
        const moved = await agent.call('agent.projectCategories', { threadId: thread.id, action: { kind: 'set', project: `Garden ${tag}`, category: `someday ${tag}` } });
        check(moved.find(each => each.id === later.id)?.projects.join() === `Garden ${tag}`, `after the agent placed it: ${JSON.stringify(moved)}`);
        const missing = await refusal(agent.call('agent.projectCategories', { threadId: thread.id, action: { kind: 'set', project: `Garden ${tag}`, category: 'no such category' } }));
        check(missing.code === RpcErrorCode.NotFound && missing.data['field'] === 'category', `an unknown category for the agent: ${JSON.stringify(missing)}`);
        // The owner's methods stay the owner's and a paired device's: an agent goes through agent.projectCategories.
        await refusal(agent.call('projects.addCategory', { name: 'Not for agents' }));
      } finally { agent.disconnect(); }

      // Deleting a category leaves its projects in none, and each says so.
      await env.call('projects.removeCategory', { categoryId: later.id });
      await until('the freed project heard', () => updates.some(each => each.id === project.id && each.category === undefined));
      check((await env.call('projects.list', {})).find(each => each.id === project.id)?.category === undefined, 'the project kept a deleted category');
      check(!(await env.call('projects.categories', {})).some(each => each.id === later.id), 'the deleted category is still listed');
      const cleared = await env.call('projects.setCategory', { projectId: project.id, categoryId: null });
      check(cleared.category === undefined, `a project put in none: ${JSON.stringify(cleared)}`);
      await env.call('projects.removeCategory', { categoryId: focus.id });
    } finally { offCategories(); offProjects(); }
  },

  'project categories: a mochi places and frees only the projects entrusted to it': async (env: ContractEnv) => {
    const tag = Math.random().toString(36).slice(2, 7);
    const mine = await env.call('projects.add', { path: await env.newFolder(), name: `Kiln ${tag}` });
    const other = await env.call('projects.add', { path: await env.newFolder(), name: `Loom ${tag}` });
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const model = provider.models.find(entry => entry.default === true) ?? provider.models[0];
    check(model, 'the echo provider lists no model');
    const selection = { providerId: provider.id, accountId: account.id, model: model.id, effort: null, permissionMode: 'default' as const };
    const made = await env.call('agents.profile.save', { value: { name: `Potter${tag}`, domain: '', instructions: '', avatar: '', selection, status: 'paused', projectIds: [mine.id] } });
    const shared = await env.call('projects.addCategory', { name: `Shared ${tag}` });
    const solo = await env.call('projects.addCategory', { name: `Solo ${tag}` });
    await env.call('projects.setCategory', { projectId: other.id, categoryId: shared.id });
    const { threadId } = await env.call('agents.open', { agentId: made.id });
    try {
      // The mochi's own thread asks, as its `boite projects category` does.
      const act = (action: AgentCategoryAction) => env.call('agent.projectCategories', { threadId, action });
      // Its own project goes where it says.
      const placed = await act({ kind: 'set', project: mine.id, category: `Solo ${tag}` });
      check(placed.find(each => each.id === solo.id)?.projects.join() === `Kiln ${tag}`, `the mochi's own project: ${JSON.stringify(placed)}`);
      // Another project stays where the owner put it, moved directly or freed by deleting its category.
      const moved = await refusal(act({ kind: 'set', project: other.id, category: `Solo ${tag}` }));
      check(moved.code === RpcErrorCode.Refused && moved.data['field'] === 'project', `a project not entrusted, moved: ${JSON.stringify(moved)}`);
      const freed = await refusal(act({ kind: 'remove', category: `Shared ${tag}` }));
      check(freed.code === RpcErrorCode.Refused && freed.data['field'] === 'project', `a category holding a project not entrusted, deleted: ${JSON.stringify(freed)}`);
      const after = await env.call('projects.categories', {});
      check(after.some(each => each.id === shared.id), 'the refused deletion went through');
      check((await env.call('projects.list', {})).find(each => each.id === other.id)?.category === shared.id, 'the project not entrusted moved');
      // A category holding only its own projects goes.
      const left = await act({ kind: 'remove', category: `Solo ${tag}` });
      check(!left.some(each => each.id === solo.id), `after the mochi deleted its own category: ${JSON.stringify(left)}`);
    } finally {
      await env.call('projects.removeCategory', { categoryId: shared.id }).catch(() => undefined);
      await env.call('projects.removeCategory', { categoryId: solo.id }).catch(() => undefined);
      const now = (await env.call('agents.snapshot', {})).profiles.find(profile => profile.id === made.id);
      if (now) await env.call('agents.profile.save', { id: now.id, expectedRevision: now.revision, value: { ...now, status: 'archived' } }).catch(() => undefined);
    }
  },
};
