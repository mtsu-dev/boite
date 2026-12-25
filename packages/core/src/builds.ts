import type { Core } from './core.ts';

/** The builds of a group go through the Rust core only (`crates/core/src/builds/`): this one answers as a machine without a fleet. */
export const HAS_FLEET = false;

export function registerBuildsMethods(core: Core): void {
  core.router.register('builds.list', () => ({
    fleet: HAS_FLEET,
    lends: false,
    machines: core.group.peers().map(({ coreId, name }) => ({ coreId, name, lends: false, why: 'the Boite of this machine uses no fleet' })),
  }));
  core.router.register('builds.runs', ({ threadId }) => {
    core.threads.require(threadId);
    return [];
  });
}
