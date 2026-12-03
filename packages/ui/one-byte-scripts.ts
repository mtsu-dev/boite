import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import type { Plugin } from 'vite';

/**
 * Keep every emitted script at one byte a character in the engine.
 *
 * V8 and JavaScriptCore keep a script's source for as long as the page runs,
 * at one byte a character while it holds Latin-1 only and two bytes for the
 * whole file once one character is above U+00FF (an arrow, a quote mark, an
 * emoji in a string or a pattern). The bundler writes those characters as
 * `\u` escapes, which mean the same in strings, templates, patterns and names
 * (docs/internals/performance.md#script-text-at-launch). What it cannot escape,
 * the text of a tagged template such as `String.raw`, a `?url` asset or a
 * file under `public/`, fails the build here: those reach the page as written.
 * Add this plugin to the app's plugins and to the workers' plugins.
 */
/** The first character above U+00FF in `text`, with its code point and the text around it. */
function wideCharacter(text: string): { char: string; code: string; near: string } | undefined {
  const chars = [...text];
  const at = chars.findIndex(char => char.codePointAt(0)! > 0xff);
  if (at < 0) return undefined;
  const char = chars[at]!;
  return { char, code: char.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0'), near: chars.slice(Math.max(0, at - 40), at + 40).join('') };
}

/** A script the browser runs, classic or module. */
const isScript = (name: string) => /\.m?js$/.test(name);

/** The scripts under `dir`, walked the way Vite's build copies `public/`: through links, to files and into folders. */
function copiedScripts(dir: string): string[] {
  return readdirSync(dir).flatMap(name => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return copiedScripts(path);
    return isScript(name) ? [path] : [];
  });
}

export function oneByteScripts(): Plugin {
  let publicDir = '';
  return {
    name: 'boite-one-byte-scripts',
    apply: 'build',
    configResolved(config) {
      publicDir = config.build.copyPublicDir ? config.publicDir : '';
    },
    outputOptions(options) {
      return { ...options, charset: 'ascii' };
    },
    generateBundle(_options, bundle) {
      const refuse = (fileName: string, found: { char: string; code: string; near: string }, fix: string) => {
        this.error(`${fileName} holds ${JSON.stringify(found.char)} (U+${found.code}), which keeps the whole file at two bytes a character in the engine: ${fix}, near: ${found.near}`);
      };
      // `\uXXXX` means the same in a string, a name and a pattern with or without the u flag; `\u{...}` needs the flag in a pattern.
      const escape = (char: string, code: string) => char.length === 1
        ? `write it as \\u${code} in its source`
        : `write it as \\u{${code}} in a string, or as its pair \\u${char.charCodeAt(0).toString(16).toUpperCase()}\\u${char.charCodeAt(1).toString(16).toUpperCase()} in a pattern without the u flag`;
      for (const file of Object.values(bundle)) {
        if (!isScript(file.fileName)) continue;
        const found = wideCharacter(file.type === 'chunk' ? file.code : typeof file.source === 'string' ? file.source : new TextDecoder().decode(file.source));
        if (!found) continue;
        // An asset, such as a `?url` import, is copied without the bundler's escapes.
        if (file.type === 'asset') refuse(file.fileName, found, `the file is copied as written, so ${escape(found.char, found.code)}`);
        refuse(file.fileName, found, `a tagged template's text reaches its tag as written; in String.raw, move it into an expression such as \${'\\u{${found.code}}'}, ` +
          `which keeps its value; another tag needs whatever escape it reads`);
      }
      // Files under public/ are copied into the build as they are.
      for (const path of publicDir && existsSync(publicDir) ? copiedScripts(publicDir) : []) {
        const found = wideCharacter(readFileSync(path, 'utf8'));
        if (found) refuse(`public/${relative(publicDir, path).replaceAll('\\', '/')}`, found, `the file is copied as written, so ${escape(found.char, found.code)}`);
      }
    },
  };
}
