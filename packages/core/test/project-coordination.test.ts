import { expect, test } from 'bun:test';
import type { SharedProjectRef, SharedThreadRef } from '@boite/contracts';
import type { Core } from '../src/core.ts';
import { projectCoordination } from '../src/contacts/project-coordination.ts';
import { memberThreadId } from '../src/contacts/member-address.ts';
import { NOT_SHARED } from '../src/contacts/project-policy.ts';
import { refused } from '../src/errors.ts';
import { thrown } from './settle.ts';

const HOST = 'a'.repeat(64);
const MEMBER = 'b'.repeat(64);
const peer = { coreId: HOST, name: 'Host', url: 'http://host' } as never;

/** Two associations with the same contact; `holds` says which project has the thread the read asks for. */
function core(projects: SharedProjectRef[], holds: string) {
  const asked: SharedThreadRef[] = [];
  const sharedProjects = {
    hasContact: () => true,
    forThread: () => projects.map((_, index) => ({ id: `sp${index}` })),
    scope: ({ sharedProjectId }: { sharedProjectId: string }) => ({ remote: projects[Number(sharedProjectId.slice(2))]! }),
    read: async ({ target }: { target: SharedThreadRef }) => {
      asked.push(target);
      if (target.project.projectId !== holds) throw refused(`target.threadId: ${NOT_SHARED}`);
      return { contact: { threadId: target.address.threadId }, entries: [], more: false };
    },
  };
  return { core: { sharedProjects } as unknown as Core, asked };
}

test('a read by address asks the destination for the thread itself: a member\'s alias names its local id, and a project without it hands over to the next association', async () => {
  const own: SharedProjectRef = { ownerCoreId: HOST, coreId: HOST, projectId: 'p-own' };
  const members: SharedProjectRef = { ownerCoreId: HOST, coreId: MEMBER, projectId: 'p-member' };
  const alias = memberThreadId(MEMBER, 'thr_local');
  const { core: c, asked } = core([own, members], 'p-member');
  const answer = (await projectCoordination(c, 'thr_reader', peer, 'read', { threadId: alias }))() as { contact: { threadId: string } };
  expect(answer.contact.threadId).toBe(alias);
  // The host's own project does not hold it and hands over; the member's is asked by the local id, under the alias.
  expect(asked.map(t => [t.project.projectId, t.threadId])).toEqual([['p-own', alias], ['p-member', 'thr_local']]);
  expect(asked[1]!.address).toEqual({ coreId: HOST, threadId: alias });
  // A thread of the host itself, which the first association's project does not hold: the second is asked next.
  const other: SharedProjectRef = { ownerCoreId: HOST, coreId: HOST, projectId: 'p-other' };
  const second = core([other, own], 'p-own');
  await projectCoordination(second.core, 'thr_reader', peer, 'read', { threadId: 'thr_host' });
  expect(second.asked.map(t => [t.project.projectId, t.threadId])).toEqual([['p-other', 'thr_host'], ['p-own', 'thr_host']]);
  // No association holds it: refused, naming the association.
  const none = core([own], 'elsewhere');
  expect(await thrown(projectCoordination(none.core, 'thr_reader', peer, 'read', { threadId: 'thr_host' }))).toThrow('not an allowed thread of this source project association');
});
