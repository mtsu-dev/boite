/**
 * `bun run build` of the core: the bundle `dist/` holds, compiled for the
 * kind of build its version says (`packages/contracts/src/experiments.ts`).
 * The version is the one `package.json` carries, which the nightly build
 * stamps first. `featureDefines` supplies `Bun.build` with `__BOITE_BUILD_KIND__`
 * and one flag per tagged feature, so a Release bundle drops the code of a
 * nightly or dev feature behind its lazy entry (docs/internals/experiments.md#out-of-the-build).
 *
 * `--version <version>` and `--outdir <directory>` build another kind beside
 * the real one: `scripts/ci/feature-cut.ts` reads those bundles.
 */
import { existsSync, lstatSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';
import { minifySync } from 'rolldown/utils';
import { buildKindOf, featureDefines } from '../../contracts/src/experiments.ts';
import { stampedVersion } from './defines.ts';

const root = resolve(import.meta.dir, '..');
const option = (name: string): string | undefined => {
  const at = process.argv.indexOf(name);
  return at < 0 ? undefined : process.argv[at + 1];
};
const version = option('--version') ?? stampedVersion();
const outdir = resolve(root, option('--outdir') ?? 'dist');

if (existsSync(outdir)) {
  if (lstatSync(outdir).isSymbolicLink()) throw new Error(`refusing linked build output: ${outdir}`);
  rmSync(outdir, { recursive: true });
}

const options: Omit<Bun.BuildConfig, 'entrypoints'> = {
  target: 'bun', outdir, sourcemap: 'none', minify: true,
  naming: { entry: '[name].[ext]' }, define: featureDefines(version),
};
// Bun owns module resolution, splitting and identifier names. Fold the emitted
// expressions with the same minifier as the UI, keeping Bun's loader directive.
// Bun reads a `// @bun` file as Latin-1 without transpiling it, so the minifier
// escapes non-ASCII characters as Bun did; a file left with one (a tagged
// template or a legal comment) loses the directive and is read as UTF-8.
async function bundle(config: Bun.BuildConfig): Promise<void> {
  const { outputs } = await Bun.build(config);
  for (const file of outputs) {
    if (file.kind !== 'entry-point' && file.kind !== 'chunk') continue;
    const source = await file.text();
    const result = minifySync(file.path, source, {
      module: true, mangle: false, compress: { unused: false }, codegen: { legalComments: 'inline', asciiOnly: true },
    });
    if (result.errors.length) throw new Error(`${file.path}: ${result.errors[0]!.message}`);
    const header = source.startsWith('// @bun\n') && !/[^\x00-\x7f]/.test(result.code) ? '// @bun\n' : '';
    await Bun.write(file.path, header + result.code);
  }
}
await bundle({ ...options, entrypoints: [resolve(root, 'src/main.ts')], splitting: true, env: 'BOITE_RELEASE_*' });

// Desktop installers copy these workers beside the sidecar, outside core/.
// Bundle each on its own so it can load without the core's split chunks.
const workers = [
  'src/artifact-retention-worker.ts',
  'src/platform/windows/jobs-worker.ts',
  'src/platform/windows/guard-worker.ts',
  'src/platform/linux-tcp-worker.ts',
];
for (const worker of workers) await bundle({ ...options, entrypoints: [resolve(root, worker)] });
console.log(`core bundle: ${buildKindOf(version)} build (${version})`);
