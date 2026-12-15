import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterAll, expect, test } from 'vitest';
import { build, loadConfigFromFile, type Plugin } from 'vite';
import { oneByteScripts } from '../../one-byte-scripts';

const root = mkdtempSync(join(tmpdir(), 'boite-one-byte-'));
afterAll(() => rmSync(root, { recursive: true, force: true }));

/** The first character a JS file holds above U+00FF, which makes the engine keep the whole file at two bytes a character. */
const wide = (text: string) => [...text].find(char => char.codePointAt(0)! > 0xff);

async function bundle(name: string, files: Record<string, string>, links: Record<string, string> = {}): Promise<string> {
  const dir = join(root, name);
  mkdirSync(dir);
  for (const [file, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, file)), { recursive: true });
    writeFileSync(join(dir, file), text);
  }
  for (const [link, target] of Object.entries(links)) symlinkSync(target, join(dir, link));
  await build({
    base: './',
    configFile: false, root: dir, logLevel: 'silent',
    plugins: [oneByteScripts()], worker: { plugins: () => [oneByteScripts()] },
    build: {
      outDir: 'dist', target: 'es2022', minify: true, assetsInlineLimit: 0,
      rolldownOptions: { input: Object.keys(files).filter(file => file.endsWith('.ts') && file !== 'worker.ts'), output: { entryFileNames: '[name].js' } },
    },
  });
  return join(dir, 'dist');
}

test('every emitted script holds Latin-1 only, and its strings and patterns mean the same', async () => {
  const out = await bundle('escaped', {
    'main.ts': `
      globalThis.oneByte = {
        words: ['café', 'naïve → ✓', 'emoji 😀', \`template ⏎ \${[1].length + 1}\`],
        arrows: /^[←→]+$/,
        astral: /^[😀✓]$/u,
        glyph: { '→': 'key' },
      };
    `,
    'spawn.ts': `export const spawn = () => new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' });`,
    'worker.ts': `self.postMessage('worker … ✓');`,
  });
  const scripts = readdirSync(out, { recursive: true, encoding: 'utf8' }).filter(file => file.endsWith('.js'));
  expect(scripts).toHaveLength(3);
  for (const file of scripts) expect({ file, wide: wide(readFileSync(join(out, file), 'utf8')) }).toEqual({ file, wide: undefined });
  const worker = scripts.find(file => file.includes('worker'))!;
  expect(readFileSync(join(out, worker), 'utf8')).toContain('\\u2026');

  new Function(readFileSync(join(out, 'main.js'), 'utf8'))();
  const built = (globalThis as unknown as { oneByte: { words: string[]; arrows: RegExp; astral: RegExp; glyph: Record<string, string> } }).oneByte;
  expect(built.words).toEqual(['café', 'naïve → ✓', 'emoji 😀', 'template ⏎ 2']);
  expect(built.arrows.test('←→←')).toBe(true);
  expect(built.astral.test('😀')).toBe(true);
  expect(built.astral.test('\ud83d')).toBe(false);
  expect(built.glyph['→']).toBe('key');
});

test('a catalogue keeps Latin-1 letters compact without changing raw or escaped text', async () => {
  const out = await bundle('catalogue', {
    'strings.fr.ts': "globalThis.catalogue = ['café →', `déjà`, '\\\\u00E9', String.raw`\\u00E9`];",
  });
  const code = readFileSync(join(out, 'strings.fr.js'), 'utf8');
  expect(code).toContain('café');
  expect(code).toContain('déjà');
  new Function(code)();
  expect((globalThis as unknown as { catalogue: string[] }).catalogue).toEqual(['café →', 'déjà', '\\u00E9', '\\u00E9']);
});

test('a character the bundler cannot escape fails the build with its file', async () => {
  // A tagged template's text reaches its tag raw, so the bundler leaves it as written.
  await expect(bundle('raw', { 'main.ts': 'export const label = String.raw`a → b`;' }))
    .rejects.toThrow(/main\.js holds "→" \(U\+2192\).*such as \$\{'\\u\{2192\}'\}/);
  // The rewrite the message names keeps the value and builds.
  const out = await bundle('raw-fixed', { 'main.ts': "globalThis.oneByteRaw = String.raw`a ${'\\u{2192}'} b`;" });
  new Function(readFileSync(join(out, 'main.js'), 'utf8'))();
  expect((globalThis as unknown as { oneByteRaw: string }).oneByteRaw).toBe('a → b');
});

test('a script copied as written, from public/ or a ?url import, fails the build with its file', async () => {
  // A folder named like a script is skipped; the hint's \u2192 matches in a pattern without the u flag, where \u{2192} would not.
  await expect(bundle('public', { 'main.ts': 'globalThis.a = 1;', 'public/scripts.js/notes.txt': 'x', 'public/sw.js': "self.arrow = /→/;" }))
    .rejects.toThrow(/public\/sw\.js holds "→" \(U\+2192\).*copied as written, so write it as \\u2192 in its source/);
  await expect(bundle('url', { 'main.ts': "import url from './worklet.js?url'; globalThis.url = url;", 'worklet.js': "globalThis.label = 'a → b';" }))
    .rejects.toThrow(/worklet-[\w-]+\.js holds "→" \(U\+2192\).*copied as written/);
  // A module script ends in .mjs as well.
  await expect(bundle('public-mjs', { 'main.ts': 'globalThis.a = 1;', 'public/external.mjs': "self.label = 'a → b';" }))
    .rejects.toThrow(/public\/external\.mjs holds "→" \(U\+2192\)/);
  await expect(bundle('url-mjs', { 'main.ts': "import url from './worklet.mjs?url'; globalThis.url = url;", 'worklet.mjs': "globalThis.label = 'a → b';" }))
    .rejects.toThrow(/worklet-[\w-]+\.mjs holds "→" \(U\+2192\).*copied as written/);
  // Vite follows links under public/, to a file and into a folder.
  const shared = { 'main.ts': 'globalThis.a = 1;', 'public/keep.txt': 'x', 'shared/copied.js': "self.label = 'a → b';" };
  await expect(bundle('public-file-link', shared, { 'public/copied.js': '../shared/copied.js' }))
    .rejects.toThrow(/public\/copied\.js holds "→" \(U\+2192\)/);
  await expect(bundle('public-folder-link', shared, { 'public/vendor': '../shared' }))
    .rejects.toThrow(/public\/vendor\/copied\.js holds "→" \(U\+2192\)/);
});

test('the app build and its workers keep every script one byte a character', async () => {
  // Loaded the way `vite build` loads it, outside the test's browser-like environment.
  const config = (await loadConfigFromFile({ command: 'build', mode: 'production' }, join(import.meta.dirname, '../../vite.config.ts')))!.config;
  const names = (plugins: unknown) => (plugins as Plugin[]).flat().map(plugin => plugin?.name);
  const workerPlugins = config.worker?.plugins;
  expect(names(config.plugins)).toContain('boite-one-byte-scripts');
  expect(names(typeof workerPlugins === 'function' ? workerPlugins() : workerPlugins ?? [])).toContain('boite-one-byte-scripts');
});
