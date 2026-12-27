#!/usr/bin/env bun
/**
 * The desktop packages with the native window in the place of the web one:
 *
 *   bun crates/app/package/bundle.ts build --config src-tauri/tauri.bundle.conf.json [--bundles deb]
 *
 * It takes what apps/shell/scripts/tauri.ts takes, and hands it on untouched
 * unless the native window is on: `"boite": { "window": "native" }` in the root
 * package.json, or BOITE_WINDOW=native, which the nightly sets
 * (.github/workflows/nightly.yml). Nothing under apps/shell knows of this file.
 *
 * With it on, the program of crates/app is built and put where Tauri's bundler
 * expects the shell, under its name. The installer, the menu entry, the icons
 * and the identity are therefore those of the shell, and one package replaces
 * the other. What only a web view needs is left out: WebView2 on Windows, and on
 * Linux what is in the way of an AppImage, which is made here. The window itself
 * loads no WebKitGTK: `boite-page` beside it does (crates/page), with the first
 * page that somebody opens. The Debian package asks for it, and the AppImage takes
 * that of the computer.
 */
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import manifest from '../../../package.json';
import { INSIDE, visualCpp } from '../../../apps/shell/scripts/build-core.ts';
import { shellTarget } from '../../../apps/shell/scripts/targets.ts';
import { windowLicenses } from './licenses.ts';

export const NATIVE = (process.env.BOITE_WINDOW ?? (manifest.boite as { core: string; window?: string }).window) === 'native';

const root = resolve(import.meta.dir, '..', '..', '..');
const shell = join(root, 'apps', 'shell');

/**
 * What the program opens or loads, for a Debian and those after it. The second names are those of Ubuntu 24.04.
 * An update is put in by `dpkg`, which brings nothing with it and refuses a package that lacks something: here is only
 * what the package of the web window brought too, and the sound that every desktop has.
 */
const NEEDS = ['libasound2 | libasound2t64', 'libegl1', 'libgl1', 'libxkbcommon0', 'xdg-utils', 'libwebkit2gtk-4.1-0'];
/** What an update asks for the password with: a system without it installs a package by hand. And what KEYS stands in for. */
const WANTS = ['pkexec | policykit-1', 'libxkbcommon-x11-0'];
/** What names the keys under X11, for a light desktop that has none (`src/desk/keyboard.rs`): each file, and its package. */
const KEYS = { 'libxkbcommon.so.0': 'libxkbcommon0', 'libxcb-xkb.so.1': 'libxcb-xkb1', 'libxkbcommon-x11.so.0': 'libxkbcommon-x11-0' };

const PLUGINS = 'usr/lib/Boite/gstreamer-1.0';
/** What draws the pages of the web on Linux, beside the window. */
const PAGE = 'boite-page';

/** What starts an AppImage: static, it needs no libfuse2. https://github.com/AppImage/type2-runtime */
const RUNTIME = 'https://github.com/AppImage/type2-runtime/releases/download/20251108';
const RUNTIMES: Record<string, { name: string; sha256: string }> = {
  x64: { name: 'runtime-x86_64', sha256: '2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d' },
  arm64: { name: 'runtime-aarch64', sha256: '00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444' },
};

export interface Asked { bundles: string[] | null; rest: string[]; bundle: boolean }

/** The kinds of package that were asked for, apart from the other arguments. */
export function asked(args: string[]): Asked {
  const rest: string[] = [];
  let bundles: string[] | null = null;
  let bundle = true;
  for (let at = 1; at < args.length; at++) {
    const arg = args[at]!;
    if (arg === '--no-bundle') bundle = false;
    else if (arg === '--bundles' || arg === '-b') bundles = args[++at]!.split(',');
    else if (arg.startsWith('--bundles=')) bundles = arg.slice('--bundles='.length).split(',');
    else rest.push(arg);
  }
  return { bundles, rest, bundle };
}

/** The dependencies of a Debian package: what Tauri adds of its own is for a window that is a web view. */
export function control(text: string): string {
  const kept = text.trimEnd().split('\n').filter((line) => !/^(Depends|Recommends):/.test(line));
  const at = kept.findIndex((line) => line.startsWith('Description:'));
  kept.splice(at === -1 ? kept.length : at, 0, `Depends: ${NEEDS.join(', ')}`, `Recommends: ${WANTS.join(', ')}`);
  return `${kept.join('\n')}\n`;
}

async function run(command: string[], env: Record<string, string | undefined> = process.env, cwd = root): Promise<void> {
  const child = Bun.spawn(command, { cwd, env, stdout: 'inherit', stderr: 'inherit', stdin: 'inherit', windowsHide: true });
  if (await child.exited !== 0) throw new Error(`${command.join(' ')} failed`);
}

/** Builds the window and puts it where the bundler takes the shell from. */
async function stage(folder: string): Promise<void> {
  const { triple, suffix, cross } = shellTarget();
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target');
  const own = { ...INSIDE, BOITE_VERSION: process.env.BOITE_VERSION ?? manifest.version };
  // What a published shell is built with makes it small, and this window draws each frame itself: its profile is that of
  // the workspace. Whether its symbols stay is still for the caller to say.
  const apart = (name: string) => name.startsWith('CARGO_PROFILE_RELEASE_') && !/_(DEBUG|STRIP)$/.test(name);
  const env = { ...Object.fromEntries(Object.entries(process.env).filter(([name]) => !apart(name))), ...own };
  const built = ['--target-dir', target, ...(cross ? ['--target', triple] : [])];
  await run(['cargo', 'build', '--release', '--locked', '--package', 'boite-app', ...built], env);
  const program = join(target, cross ? triple : '', 'release', `boite-app${suffix}`);
  const missing = process.platform === 'win32' ? visualCpp(readFileSync(program)) : null;
  if (missing) throw new Error(`${program} needs ${missing}, which a clean Windows does not have`);
  mkdirSync(folder, { recursive: true });
  copyFileSync(program, join(folder, `boite-shell${suffix}`));
  if (process.platform !== 'linux') return;
  // Apart from the window, which would be linked to WebKitGTK with it.
  await run(['cargo', 'build', '--release', '--locked', '--package', PAGE, '--features', 'webkit', ...built]);
  copyFileSync(join(target, cross ? triple : '', 'release', PAGE), join(folder, PAGE));
  mkdirSync(join(folder, 'keys'), { recursive: true });
  for (const file of Object.keys(KEYS)) copyFileSync(join('/usr/lib', triple.replace('-unknown', ''), file), join(folder, 'keys', file));
}

/** Signs a file as Tauri signs the packages it makes, when it was asked to. */
async function sign(file: string): Promise<void> {
  if (process.env.BOITE_SIGN_UPDATES !== '1') return;
  rmSync(`${file}.sig`, { force: true });
  // The bundler takes a key or the path to one under this name, and `signer` only a key.
  const { TAURI_SIGNING_PRIVATE_KEY: key, ...env } = process.env;
  const own = key && existsSync(key) ? { ...env, TAURI_SIGNING_PRIVATE_KEY_PATH: key } : process.env;
  await run([process.execPath, 'run', '--cwd', shell, 'tauri', 'signer', 'sign', '--password', '', '--app-version', manifest.version, file], own);
}

/** Takes out of a Debian package what only a web view needs, and puts in what `stage` left beside the window. */
async function lighten(file: string, release: string, room: string): Promise<string> {
  const tree = join(room, 'deb');
  await run(['dpkg-deb', '--raw-extract', file, tree]);
  const about = join(tree, 'DEBIAN', 'control');
  writeFileSync(about, control(readFileSync(about, 'utf8')));
  // Hands the sounds of the interface to WebKitGTK.
  rmSync(join(tree, PLUGINS), { recursive: true, force: true });
  const sums = join(tree, 'DEBIAN', 'md5sums');
  const lines = readFileSync(sums, 'utf8').split('\n').filter((line) => line && !line.includes(PLUGINS));
  const put = (from: string, to: string, mode: number) => {
    mkdirSync(dirname(join(tree, to)), { recursive: true });
    copyFileSync(join(release, from), join(tree, to));
    chmodSync(join(tree, to), mode);
    lines.push(`${new Bun.CryptoHasher('md5').update(readFileSync(join(tree, to))).digest('hex')}  ${to}`);
  };
  put(PAGE, `usr/bin/${PAGE}`, 0o755);
  for (const file of Object.keys(KEYS)) put(`keys/${file}`, `usr/lib/Boite/keys/${file}`, 0o644);
  writeFileSync(sums, `${lines.join('\n')}\n`);
  await run(['dpkg-deb', '--root-owner-group', '-Zxz', '--build', tree, file]);
  return tree;
}

/** In the words of Tauri's bundler, which desktop.yml looks for to try again after an error of the server. */
export const refused = (url: string, status: number) => new Error(`${url}: http status: ${status}`);

/** One file that runs, of what the Debian package installs. */
async function image(tree: string, folder: string, room: string): Promise<string> {
  const { arch } = shellTarget();
  const inside = join(room, 'Boite.AppDir');
  cpSync(join(tree, 'usr'), join(inside, 'usr'), { recursive: true });
  const entries = join(inside, 'usr', 'share', 'applications');
  const entry = readdirSync(entries).find((name) => name.endsWith('.desktop'))!;
  copyFileSync(join(entries, entry), join(inside, entry));
  const drawn = /^Icon=(.+)$/m.exec(readFileSync(join(entries, entry), 'utf8'))![1]!;
  copyFileSync(join(inside, 'usr/share/icons/hicolor/128x128/apps', `${drawn}.png`), join(inside, `${drawn}.png`));
  symlinkSync(`${drawn}.png`, join(inside, '.DirIcon'));
  writeFileSync(join(inside, 'AppRun'), '#!/bin/sh\nexec "$APPDIR/usr/bin/boite-shell" "$@"\n');
  chmodSync(join(inside, 'AppRun'), 0o755);

  const { name, sha256 } = RUNTIMES[arch]!;
  const got = await fetch(`${RUNTIME}/${name}`);
  if (!got.ok) throw refused(got.url, got.status);
  const runtime = new Uint8Array(await got.arrayBuffer());
  const hash = new Bun.CryptoHasher('sha256').update(runtime).digest('hex');
  if (hash !== sha256) throw new Error(`${name}: expected ${sha256}, got ${hash}`);

  const packed = join(room, 'packed');
  await run(['mksquashfs', inside, packed, '-root-owned', '-noappend', '-quiet', '-no-progress', '-comp', 'zstd', '-Xcompression-level', '19']);
  mkdirSync(folder, { recursive: true });
  // The name Tauri gives it, which the feed of the updates and the smoke tests know.
  const file = join(folder, `Boite_${manifest.version}_${arch === 'arm64' ? 'aarch64' : 'amd64'}.AppImage`);
  writeFileSync(`${file}.tmp`, Buffer.concat([runtime, readFileSync(packed)]));
  chmodSync(`${file}.tmp`, 0o755);
  renameSync(`${file}.tmp`, file);
  return file;
}

/**
 * Has `work` make its Debian package in an empty folder, then puts back what was in it. The package that an earlier run
 * made is tested and signed by now: made again under its name, it would no longer be what its signature says.
 */
export async function aside<T>(folder: string, work: () => Promise<T>): Promise<T> {
  const before = `${folder}.before`;
  rmSync(before, { recursive: true, force: true });
  if (existsSync(folder)) renameSync(folder, before);
  try {
    return await work();
  } finally {
    rmSync(folder, { recursive: true, force: true });
    if (existsSync(before)) renameSync(before, folder);
  }
}

async function main(args: string[]): Promise<void> {
  const tauri = [process.execPath, join(shell, 'scripts', 'tauri.ts')];
  if (!NATIVE || !['build', 'bundle'].includes(args[0] ?? '')) return run([...tauri, ...args]);
  const { triple, cross } = shellTarget();
  const release = join(shell, 'src-tauri', 'target', cross ? triple : '', 'release');
  const { bundles, rest, bundle } = asked(args);
  if (args[0] === 'build') {
    await stage(release);
    // `stage:core` wrote those of the core, which the interface shows.
    const licenses = join(root, 'packages', 'ui', 'public', 'crate-licenses.txt');
    const core = existsSync(licenses) ? readFileSync(licenses, 'utf8') : '';
    writeFileSync(licenses, core + windowLicenses(shellTarget().triple, process.platform === 'linux' ? Object.values(KEYS) : []));
    // The core serves the interface to phones and to other machines.
    await run([process.execPath, 'run', '--cwd', join(root, 'packages', 'ui'), 'build']);
    if (!bundle) return;
  }
  const linux = process.platform === 'linux';
  const wanted = bundles ?? (linux ? ['deb', 'appimage'] : null);
  const kinds = linux ? ['deb'] : wanted;
  const own = { bundle: { windows: { webviewInstallMode: { type: 'skip' } } } };
  const room = mkdtempSync(join(tmpdir(), 'boite-package-'));
  try {
    const more = join(room, 'native.conf.json');
    writeFileSync(more, JSON.stringify(own));
    // The bundler stops when the system lacks a tray library to name in the package: this window has none, and `control`
    // drops the name.
    writeFileSync(join(room, 'ayatana-appindicator3-0.1.pc'), `Name: none\nDescription: none\nVersion: 1\nLibs: -L${room}\n`);
    const bundled = () => run([...tauri, 'bundle', ...rest, ...(kinds ? ['--bundles', kinds.join(',')] : []), '--config', more],
      { ...process.env, TAURI_LINUX_AYATANA_APPINDICATOR: '1', PKG_CONFIG_PATH: room });
    if (!linux) return await bundled();
    const debs = join(release, 'bundle', 'deb');
    const debian = async () => {
      await bundled();
      const deb = join(debs, readdirSync(debs).find((name) => name.endsWith('.deb') && name.includes(`_${manifest.version}_`))!);
      const tree = await lighten(deb, release, room);
      await sign(deb);
      return tree;
    };
    // An image is made of what that package holds, whether or not it was asked for.
    const tree = await (wanted!.includes('deb') ? debian() : aside(debs, debian));
    if (wanted!.includes('appimage')) await sign(await image(tree, join(release, 'bundle', 'appimage'), room));
  } finally {
    rmSync(room, { recursive: true, force: true });
  }
}

if (import.meta.main) await main(process.argv.slice(2));
