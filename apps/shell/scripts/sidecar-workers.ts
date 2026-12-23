import { RUST_CORE } from '../../../scripts/ci/core-kind.ts';

const common = ['artifact-retention-worker.js'];
const linux = ['linux-tcp-worker.js'];
const windows = ['jobs-worker.js', 'guard-worker.js'];

export const allSidecarWorkers = [...common, ...linux, ...windows];

/** The Rust core is one file, and has none. */
export function sidecarWorkers(platform: NodeJS.Platform, rust = RUST_CORE): readonly string[] {
  if (rust) return [];
  if (platform === 'linux') return [...common, ...linux];
  if (platform === 'win32') return [...common, ...windows];
  return common;
}
