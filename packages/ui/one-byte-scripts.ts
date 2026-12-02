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
 * the text of a tagged template such as `String.raw`, fails the build here:
 * the tag reads that text as written, so an escape typed there changes it.
 * Add this plugin to the app's plugins and to the workers' plugins.
 */
export function oneByteScripts(): Plugin {
  return {
    name: 'boite-one-byte-scripts',
    apply: 'build',
    outputOptions(options) {
      return { ...options, charset: 'ascii' };
    },
    generateBundle(_options, bundle) {
      for (const file of Object.values(bundle)) {
        if (!file.fileName.endsWith('.js')) continue;
        const text = file.type === 'chunk' ? file.code : typeof file.source === 'string' ? file.source : new TextDecoder().decode(file.source);
        const at = [...text].findIndex(char => char.codePointAt(0)! > 0xff);
        if (at < 0) continue;
        const chars = [...text];
        const char = chars[at]!;
        const code = char.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0');
        const near = chars.slice(Math.max(0, at - 40), at + 40).join('');
        this.error(`${file.fileName} holds ${JSON.stringify(char)} (U+${code}), which keeps the whole file at two bytes a character in the engine: ` +
          `move it out of the tagged template's text into a \${} expression, such as \${'\\u{${code}}'}, which keeps its value, near: ${near}`);
      }
    },
  };
}
