/**
 * Which core every build of Boite packs. One word of the root package.json,
 * `boite.core`, says it: `rust` is the program of `crates/`, `ts` the one of
 * `packages/core`. Going back is writing that word again: every script that
 * builds, stages, bundles or checks a package asks here, and the shell and the
 * installers read what lies beside them.
 */
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import manifest from '../../package.json';

const kinds = ['rust', 'ts'];
if (!kinds.includes(manifest.boite.core)) throw new Error(`package.json: boite.core is ${kinds.join(' or ')}, not ${manifest.boite.core}`);

export const RUST_CORE = manifest.boite.core === 'rust';

const root = join(import.meta.dir, '..', '..');

/**
 * The journal the Rust core writes, as releases say it: from 1000 on, so that
 * no release of one core is ever offered to the data of a later other one. Its
 * steps are the files that `STEPS` names; apps/shell/src-tauri/build.rs and
 * `crates/core/src/update/release.rs` count them the same way.
 */
export function rustJournal(store = readFileSync(join(root, 'crates/core/src/store/steps.rs'), 'utf8')): number {
  const steps = /const STEPS: &\[&str\] = &\[([\s\S]*?)\];/.exec(store)?.[1];
  if (!steps) throw new Error('crates/core/src/store/steps.rs: expected `const STEPS: &[&str] = &[...];`');
  return 1000 + steps.split('include_str!(').length - 1;
}

/** How the Rust core talks to the process its agents run in, which a server bundle says of itself. */
export function hostProtocol(frame = readFileSync(join(root, 'crates/host/src/frame.rs'), 'utf8')): number {
  const version = /^pub const VERSION: u32 = (\d+);$/m.exec(frame)?.[1];
  if (!version) throw new Error('crates/host/src/frame.rs: expected `pub const VERSION: u32 = <number>;`');
  return Number(version);
}
