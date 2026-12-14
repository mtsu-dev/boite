/**
 * The synchronous entry to the Design runtime. Release builds omit the canvas
 * store, importers and CLI; Nightly and Dev builds load them on demand.
 */
import { experimentRefusal, featureRuns, type RpcMethodName } from '@boite/contracts';
import { Usage } from './cli-args.ts';
import type { Core } from './core.ts';
import type { DesignStore } from './design/store.ts';
import { refused } from './errors.ts';
import { CORE_VERSION } from './version.ts';

const DESIGN_METHODS = [
  'design.list', 'design.get', 'design.create', 'design.save',
  'design.frame.write', 'design.frame.remove', 'design.annotate',
  'design.import', 'design.extractSystem', 'design.delete',
] as const satisfies readonly RpcMethodName[];

class HeldDesigns {
  unwatchThread(): void {}
  close(): void {}
}

export function designStore(core: Core): DesignStore {
  if ((typeof __BOITE_HAS_DESIGN__ === 'undefined' || __BOITE_HAS_DESIGN__) && featureRuns('design', core.version)) {
    return new (require('./design/store.ts') as typeof import('./design/store.ts')).DesignStore(core);
  }
  return new HeldDesigns() as unknown as DesignStore;
}

export function registerDesignMethods(core: Core): void {
  if ((typeof __BOITE_HAS_DESIGN__ === 'undefined' || __BOITE_HAS_DESIGN__) && featureRuns('design', core.version)) {
    (require('./design/store.ts') as typeof import('./design/store.ts')).registerDesignMethods(core);
    return;
  }
  const message = experimentRefusal('design', core.version) ?? 'Design is not in this build';
  for (const method of DESIGN_METHODS) {
    core.router.register(method, () => {
      throw refused(message, { feature: 'design' });
    });
  }
}

/** `boite design` (`design/cli.ts`), loaded when the command runs. */
export async function designCli(): Promise<typeof import('./design/cli.ts')> {
  if ((typeof __BOITE_HAS_DESIGN__ === 'undefined' || __BOITE_HAS_DESIGN__) && featureRuns('design', CORE_VERSION)) {
    return import('./design/cli.ts');
  }
  throw new Usage(`boite design: ${experimentRefusal('design', CORE_VERSION) ?? 'Design is not in this build'}`);
}
