import type { SharedProjectRef } from '@boite/contracts';

export function sameSharedProject(a: SharedProjectRef, b: SharedProjectRef): boolean {
  return a.ownerCoreId === b.ownerCoreId && a.coreId === b.coreId && a.projectId === b.projectId;
}
