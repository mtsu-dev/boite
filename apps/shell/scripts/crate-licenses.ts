/**
 * The licences of the crates in the Rust core, each text once, as a file of the
 * interface: `crate-licenses.txt`, which every package and server serves beside
 * `theme-licenses.txt`. A crate whose licence Boite cannot ship stops the build.
 *
 *     bun apps/shell/scripts/crate-licenses.ts <file> [target]...
 */
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

const ALLOWED = new Set(['MIT', 'MIT-0', 'Apache-2.0', 'BSD-1-Clause', 'BSD-2-Clause', 'BSD-3-Clause', 'ISC', 'Zlib', 'MPL-2.0', 'Unicode-3.0', 'CC0-1.0', 'Unlicense', '0BSD', 'CDLA-Permissive-2.0']);

interface Crate { id: string; name: string; version: string; source: string | null; license: string | null; authors: string[]; repository: string | null; manifest_path: string }
interface Metadata {
  packages: Crate[];
  resolve: { nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] };
}

/** Whether an SPDX expression leaves a choice Boite can take. */
export function isAllowed(license: string): boolean {
  const leaves = (words: string) => words.split(' OR ').some((all) => all.split(' AND ').every((one) => ALLOWED.has(one.trim())));
  let words = license.replaceAll('/', ' OR ').replace(/ WITH [^\s()]+/g, '');
  // From the inside out: what is between parentheses becomes one licence.
  for (let inner; (inner = /\(([^()]*)\)/.exec(words));) words = words.replace(inner[0], leaves(inner[1]!) ? 'MIT' : 'none');
  return leaves(words);
}

/** What the program `boite-cli` is made of on these targets, itself and its own crates left out. */
export function cratesOf({ packages, resolve }: Metadata): Crate[] {
  const nodes = new Map(resolve.nodes.map((node) => [node.id, node.deps]));
  const start = packages.find((crate) => crate.name === 'boite-cli' && crate.source === null);
  if (!start) throw new Error('crates/cli is not in the workspace');
  const taken = new Set([start.id]);
  for (const id of taken) {
    for (const { pkg, dep_kinds: kinds } of nodes.get(id) ?? []) if (kinds.some(({ kind }) => kind !== 'dev')) taken.add(pkg);
  }
  // Those of vendor/ have no source either.
  return packages.filter((crate) => taken.has(crate.id) && (crate.source !== null || !crate.name.startsWith('boite-')));
}

export function crateLicenses(targets: string[]): string {
  const root = join(import.meta.dir, '..', '..', '..');
  const command = ['cargo', 'metadata', '--format-version', '1', '--locked', ...targets.flatMap((target) => ['--filter-platform', target])];
  const said = Bun.spawnSync(command, { cwd: root, stdout: 'pipe', stderr: 'inherit', windowsHide: true });
  if (said.exitCode !== 0) throw new Error('cargo metadata failed');
  const crates = cratesOf(JSON.parse(said.stdout.toString()) as Metadata);
  const refused = crates.filter(({ license }) => !isAllowed(license ?? ''));
  if (refused.length > 0) throw new Error(`no licence Boite can ship: ${refused.map(({ name, license }) => `${name} (${license})`).join(', ')}`);

  // By its words: the same text comes with other line ends and margins.
  const texts = new Map<string, { text: string; names: string[] }>();
  for (const { name, version, license, authors, repository, manifest_path: manifest } of crates) {
    const folder = dirname(manifest);
    // A library in C that a crate brings along has its own licence, a folder down.
    const files = readdirSync(folder).flatMap((entry) => statSync(join(folder, entry)).isDirectory() ? readdirSync(join(folder, entry)).map((file) => join(entry, file)) : entry)
      .filter((file) => /^(licen[cs]e|copying|notice)/i.test(basename(file)) && statSync(join(folder, file)).isFile());
    // Some crates name their licence and come without its text.
    const who = files.length === 0 ? `, ${[authors.join(', '), repository].filter(Boolean).join(', ')}` : '';
    for (const text of files.length === 0 ? [''] : files.sort().map((file) => readFileSync(join(folder, file), 'utf8').trim())) {
      const words = text.replace(/\s+/g, ' ');
      const known = texts.get(words) ?? { text, names: [] };
      texts.set(words, known);
      known.names.push(`${name} ${version} (${license})${who}`);
    }
  }
  return [...texts.values()].map(({ text, names }) => `${names.join('\n')}\n\n${text}`.trim()).join(`\n\n${'-'.repeat(80)}\n\n`) + '\n';
}

if (import.meta.main) {
  const [file, ...targets] = process.argv.slice(2);
  if (file === undefined) throw new Error('crate-licenses.ts <file> [target]...');
  writeFileSync(file, crateLicenses(targets));
}
