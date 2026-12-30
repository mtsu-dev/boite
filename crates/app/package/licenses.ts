/**
 * The licences of what the window is made of and its core is not, after those of the core that
 * `apps/shell/scripts/crate-licenses.ts` writes for every package. A crate whose licence Boite cannot ship stops the build.
 *
 * An application that comes without a core has both in one file: `bun crates/app/package/licenses.ts <file> <target>`.
 */
import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { crateLicenses, cratesOf, isAllowed } from '../../../apps/shell/scripts/crate-licenses.ts';

type Metadata = Parameters<typeof cratesOf>[0];
type Crate = Metadata['packages'][number];

/** Boost's: as free as MIT, and asked for nothing in a program. The clipboard of Windows comes under it. */
const BOOST = 'BSL-1.0';

/** What only the window has. `cratesOf` begins at the crate of that name, which is the window's here. */
export function own(metadata: Metadata): Crate[] {
  const names: Record<string, string> = { 'boite-app': 'boite-cli', 'boite-cli': 'boite-app' };
  const packages = metadata.packages.map((crate) => crate.source === null ? { ...crate, name: names[crate.name] ?? crate.name } : crate);
  const core = new Set(cratesOf(metadata).map(({ id }) => id));
  return cratesOf({ ...metadata, packages }).filter(({ id }) => !core.has(id));
}

/** `beside`: the packages of the system whose files come with the window. */
export function windowLicenses(target: string, beside: string[] = []): string {
  // On Linux the window comes with the program that draws its pages.
  const page = target.includes('-linux-gnu') ? ['--features', 'boite-page/webkit'] : [];
  const command = ['cargo', 'metadata', '--format-version', '1', '--locked', '--filter-platform', target, ...page];
  const said = Bun.spawnSync(command, { cwd: join(import.meta.dir, '..', '..', '..'), stdout: 'pipe', stderr: 'inherit', windowsHide: true });
  if (said.exitCode !== 0) throw new Error('cargo metadata failed');
  const crates = own(JSON.parse(said.stdout.toString()) as Metadata);
  const refused = crates.filter(({ license }) => license !== BOOST && !isAllowed(license ?? ''));
  if (refused.length > 0) throw new Error(`no licence Boite can ship: ${refused.map(({ name, license }) => `${name} (${license})`).join(', ')}`);
  const texts = new Map<string, string[]>();
  for (const { name, version, license, authors, repository, manifest_path: manifest } of crates) {
    const folder = dirname(manifest);
    const files = readdirSync(folder).filter((file) => /^(licen[cs]e|copying|notice)/i.test(file) && statSync(join(folder, file)).isFile()).sort();
    // Some crates name their licence and come without its text.
    const who = files.length > 0 ? '' : `, ${[authors.join(', '), repository].filter(Boolean).join(', ')}`;
    for (const text of files.length > 0 ? files.map((file) => readFileSync(join(folder, file), 'utf8').trim()) : ['']) {
      texts.set(text, [...(texts.get(text) ?? []), `${name} ${version} (${license})${who}`]);
    }
  }
  const fonts = join(import.meta.dir, '..', 'fonts');
  for (const file of readdirSync(fonts).filter((file) => file.endsWith('-OFL.txt')).sort()) {
    texts.set(readFileSync(join(fonts, file), 'utf8').trim(), [`${file.replace('-OFL.txt', '')} (OFL-1.1)`]);
  }
  for (const name of beside) {
    const text = readFileSync(join('/usr/share/doc', name, 'copyright'), 'utf8').trim();
    texts.set(text, [...(texts.get(text) ?? []), `${name} (MIT)`]);
  }
  const line = `\n\n${'-'.repeat(80)}\n\n`;
  return `${line.trimStart()}${[...texts].map(([text, names]) => `${names.join('\n')}\n\n${text}`.trim()).join(line)}\n`;
}

if (import.meta.main) {
  const [file, target] = process.argv.slice(2);
  if (file === undefined || target === undefined) throw new Error('licenses.ts <file> <target>');
  writeFileSync(file, crateLicenses([target]) + windowLicenses(target));
}
