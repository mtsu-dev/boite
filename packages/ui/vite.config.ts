import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { brotliCompressSync, constants, gzipSync } from 'node:zlib';
import { defineConfig, type Plugin } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { stampWorkerCache } from './src/lib/worker-stamp.ts';
import { tooNewForFloor } from './src/lib/browser-floor.ts';
import { localePreloadScript } from './src/lib/locale-preload.ts';
import { themePrepaint } from './theme-prepaint.ts';
import { lucideGlyphs } from './icon-plugin.ts';
import { completeCatalogues } from './catalogue-plugin.ts';
import { prepaintMinify } from './prepaint.ts';
import { oneByteScripts } from './one-byte-scripts.ts';
import { releaseVersion } from './release-version.ts';
import { featureDefines } from '../contracts/src/experiments.ts';

const COMPRESSIBLE = /\.(?:html|js|css|svg|json|webmanifest|wasm)$/;
const CONVERSATION_VIEWS = ['Sidebar', 'ChatView', 'AgentsLayout'];
/** Names what the worker keeps for an offline phone (`public/sw.js`), and what a phone's launch preloads. */
const OFFLINE_VIEWS = 'boite-offline-conversations';
/** What signs a phone's hello (`src/lib/device-key.ts`), 9 KB. */
const SIGNER = ['/@noble/ed25519/', '/@noble/hashes/sha2.'];

function isView(id: string, view: string): boolean {
  return id.replaceAll('\\', '/').endsWith(`/${view}.svelte`);
}

/**
 * Names the service worker's cache after the hashed files this build emitted
 * (`src/lib/worker-stamp.ts` says why). Runs before the compression below, so
 * `sw.js.br` and `sw.js.gz` carry the stamped bytes.
 */
function stampWorker(outDir: string): void {
  const worker = join(outDir, 'sw.js');
  const assets = join(outDir, 'assets');
  if (!existsSync(worker) || !existsSync(assets)) return;
  const names = readdirSync(assets).sort();
  const buildId = createHash('sha256').update(names.join('\n')).digest('hex').slice(0, 16);
  writeFileSync(worker, stampWorkerCache(readFileSync(worker, 'utf8'), buildId));
}

/**
 * The Android app's build (`--mode mobile`) loads its files from the APK, which
 * Tauri already compresses: no service worker, no web manifest and no `.br` or
 * `.gz` copies that would only grow the package.
 */
function dropWorker(): Plugin {
  let outDir = 'dist';
  return {
    name: 'boite-drop-worker',
    apply: 'build',
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    closeBundle() {
      for (const name of ['sw.js', 'manifest.webmanifest']) rmSync(join(outDir, name), { force: true });
    },
  };
}

/**
 * Every text file of the build gets a `.br` and a `.gz` beside it, at the
 * highest level, once, here. The core serves the one the browser accepts and
 * never compresses anything itself (`packages/core/src/server.ts`). Fonts and
 * images are already compressed and are left alone.
 */
function precompress(): Plugin {
  let outDir = 'dist';
  const walk = (directory: string): string[] =>
    readdirSync(directory).flatMap((name) => {
      const full = join(directory, name);
      return statSync(full).isDirectory() ? walk(full) : [full];
    });
  return {
    name: 'boite-precompress',
    apply: 'build',
    configResolved(config) {
      // resolve, not join: a caller may pass an absolute --outDir.
      outDir = resolve(config.root, config.build.outDir);
    },
    closeBundle() {
      stampWorker(outDir);
      for (const file of walk(outDir)) {
        if (!COMPRESSIBLE.test(file)) continue;
        const bytes = readFileSync(file);
        if (bytes.byteLength < 1024) continue;
        writeFileSync(`${file}.br`, brotliCompressSync(bytes, {
          params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: bytes.byteLength },
        }));
        writeFileSync(`${file}.gz`, gzipSync(bytes, { level: 9 }));
      }
    },
  };
}

/**
 * Refuses a build whose chunks use what the browser floor lacks
 * (`src/lib/browser-floor.ts`): a lookbehind in a startup chunk blanks the app
 * on Safari before 16.4, and no build target lowers a regex.
 */
function browserFloor(): Plugin {
  return {
    name: 'boite-browser-floor',
    apply: 'build',
    generateBundle(_options, bundle) {
      const hits = Object.values(bundle).flatMap((file) => file.type === 'chunk' ? tooNewForFloor(file.code).map((hit) => `${file.fileName}: ${hit}`) : []);
      if (hits.length) this.error(`the build uses what Safari 15.4 cannot run (docs/internals/phone.md):\n${hits.join('\n')}`);
    },
  };
}

/**
 * The fake client and its seeded fixtures are for the dev server and the tests.
 * Its three imports sit behind `import.meta.env.DEV`, but Rolldown splits the
 * graph before it folds those branches away: the fake client's helpers (the
 * `boite view` kit among them) landed in shared startup chunks. A release
 * build therefore resolves those imports to an empty module before the graph
 * is built, drops the empty chunk it may leave, and fails if a shipped chunk
 * still holds a fake-client module. The e2e's fake bundle
 * (`tests/e2e/lib/warm.ts`) defines DEV as true and keeps it.
 */
const NO_FAKE_CLIENT = '\0boite-no-fake-client';

function dropFakeClient(): Plugin {
  let dev = false;
  return {
    name: 'boite-drop-fake-client',
    apply: 'build',
    enforce: 'pre',
    configResolved(config) {
      // A build under NODE_ENV=test (bun test runs one in tests/e2e/ui.test.ts) is a dev build too.
      dev = config.define?.['import.meta.env.DEV'] === 'true' || config.env.DEV === true;
    },
    resolveId(source) {
      return !dev && /(?:^|\/)fake-client$/.test(source) ? NO_FAKE_CLIENT : null;
    },
    load(id) {
      return id === NO_FAKE_CLIENT ? 'export {};' : null;
    },
    generateBundle(_options, bundle) {
      if (dev) return;
      for (const file of Object.values(bundle)) {
        if (file.type !== 'chunk') continue;
        if (file.facadeModuleId === NO_FAKE_CLIENT) {
          delete bundle[file.fileName];
          continue;
        }
        const fake = Object.keys(file.modules).find((id) => /[\\/]src[\\/]lib[\\/]fake-client(?:\.ts$|[\\/])/.test(id));
        if (fake) this.error(`${file.fileName} carries the dev-only fake client (${fake}); import it as a dynamic import('./fake-client') behind import.meta.env.DEV`);
      }
    },
  };
}

/**
 * Each language, English included, is a chunk of its own
 * (`src/lib/i18n.svelte.ts`). index.html gets a small inline script that
 * preloads the one the device speaks (`src/lib/locale-preload.ts`), so the
 * boot finds it already on its way. A build where a catalogue is no chunk of
 * its own fails here.
 */
function localePreload(): Plugin {
  return {
    name: 'boite-locale-preload',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler(_html, context) {
        const chunks: Record<string, string> = {};
        for (const file of Object.values(context.bundle ?? {})) {
          const code = file.type === 'chunk' ? /[\\/]src[\\/]lib[\\/]strings\.([a-z]{2})\.ts$/.exec(file.facadeModuleId ?? '')?.[1] : undefined;
          if (code) chunks[code] = `./${file.fileName}`;
        }
        for (const code of ['en', 'fr']) {
          if (!chunks[code]) throw new Error(`src/lib/strings.${code}.ts is not a chunk of its own: i18n.svelte.ts must import it dynamically`);
        }
        return [{ tag: 'script', children: localePreloadScript(chunks), injectTo: 'head' }];
      },
    },
  };
}

/**
 * Keep the conversation views available offline and fetch the views of the
 * first picture beside the entry. A phone on its way to pairing skips them.
 */
function conversationAssets(mobile: boolean): Plugin {
  return {
    name: 'boite-conversation-assets',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler(_html, context) {
        const bundle = context.bundle ?? {};
        const visit = (files: Set<string>, name: string) => {
          const file = bundle[name];
          if (file?.type !== 'chunk' || files.has(name)) return;
          files.add(name);
          for (const css of file.viteMetadata?.importedCss ?? []) files.add(css);
          for (const imported of file.imports) visit(files, imported);
        };
        const pathsFor = (names: readonly string[], holds = isView) => {
          const files = new Set<string>();
          for (const name of names) {
            const chunks = Object.values(bundle).filter(file => file.type === 'chunk' && Object.keys(file.modules).some(id => holds(id, name)));
            if (chunks.length === 0) throw new Error(`${name} has no chunk to preload`);
            for (const chunk of chunks) visit(files, chunk.fileName);
          }
          return [...files].map(name => `./${name}`);
        };
        if (mobile) return [];
        const navigation = pathsFor(['MobileNavigation']);
        const conversations = pathsFor(CONVERSATION_VIEWS);
        const desktop = [...new Set([...conversations, ...pathsFor(['ActivityList'])])];
        const offline = { tag: 'meta', attrs: { name: OFFLINE_VIEWS, content: [...new Set([...navigation, ...conversations])].join(' ') }, injectTo: 'head' as const };
        const signer = pathsFor(SIGNER, (id, part) => id.replaceAll('\\', '/').includes(part));
        // The app awaits these chunks before its first picture. Start the graph before the entry runs, so its imports
        // do not cost another trip for each layer. A phone's first hello waits for the signer, asked for ahead of the
        // rest; its views are the offline ones, once it holds a machine to open on, and only after the first picture,
        // which their scripts would hold back.
        const preload = `(function(){if(new URLSearchParams(location.search).get('view')==='quotas')return;` +
          `var paths=${JSON.stringify(desktop)},phone=false;` +
          `if(window.__TAURI_INTERNALS__===undefined&&matchMedia('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)').matches){` +
          `phone=true;paths=${JSON.stringify(signer)};try{if(localStorage.getItem('boite.core'))` +
          `paths=paths.concat(document.querySelector('meta[name="${OFFLINE_VIEWS}"]').content.split(' '))}catch(e){}}` +
          `var add=function(){var linked=new Set(Array.from(document.querySelectorAll('link[rel="modulepreload"],link[rel="preload"],link[rel="stylesheet"]'),function(link){return link.href}));` +
          `paths.forEach(function(path){` +
          `if(linked.has(new URL(path,document.baseURI).href))return;var link=document.createElement('link');` +
          `link.href=path;link.crossOrigin='anonymous';if(/\\.css$/.test(path)){link.rel='preload';link.as='style'}` +
          `else{link.rel='modulepreload'}document.head.appendChild(link)})};` +
          `if(phone)requestAnimationFrame(function(){setTimeout(add)});else add()})()`;
        return [offline, { tag: 'script', children: preload, injectTo: 'head' }];
      },
    },
  };
}

/** The kind, the feature flags and, for a build of another version than the stamped one, the app's own build. */
function buildDefines(other: string | undefined): Record<string, string> {
  return other ? { ...featureDefines(other), __BOITE_SUITE_BUILD__: JSON.stringify(other) } : featureDefines(releaseVersion());
}

export default defineConfig(({ mode }) => ({
  plugins: [lucideGlyphs(), completeCatalogues(), svelte(), themePrepaint(), browserFloor(), dropFakeClient(), localePreload(), conversationAssets(mode === 'mobile'), prepaintMinify(), oneByteScripts(), ...(mode === 'mobile' ? [dropWorker()] : [precompress()])],
  // Workers are bundles of their own and keep the same one-byte text.
  worker: { plugins: () => [oneByteScripts()] },
  base: './',
  // The build's kind and one flag per tagged feature, from the stamped version: a
  // Release bundle holds no nightly or dev feature (docs/internals/experiments.md#out-of-the-build).
  // BOITE_BUILD_VERSION builds another kind without restamping the tree, as the app's own build
  // (`lib/experiments.ts`): `scripts/ci/feature-cut.ts` builds each kind, and the end-to-end harness
  // a Dev one (`tests/preload.ts`, `tests/e2e/lib/suite-build.ts`). The version the app reports stays the stamped one.
  define: { __BOITE_VERSION__: JSON.stringify(releaseVersion()), ...buildDefines(process.env.BOITE_BUILD_VERSION) },
  // AudioWorklet modules must be same-origin files, never data URLs under the shell CSP.
  build: {
    outDir: 'dist', emptyOutDir: true, target: 'es2022', assetsInlineLimit: (file) => file.endsWith('speech-worklet.js') ? false : undefined,
    // The core speaks HTTP/1.1, so a browser fetches six files at a time: the
    // modules the boot shares with a lazy chunk (Svelte, the store, Lucide
    // icons) are one chunk rather than dozens of small ones. A module only the
    // boot uses stays in the entry, and one no boot module imports stays lazy.
    rolldownOptions: {
      // Keep lazy references visible to the boot group. The redundant-load
      // pass removes those references and puts shared modules in the entry.
      experimental: { chunkOptimization: { avoidRedundantChunkLoads: false } },
      output: { codeSplitting: { groups: [
        { name: 'boot', tags: ['$initial'], minShareCount: 2 },
        // Fetch the connected views and their shared modules without dozens of
        // round trips on the core's HTTP/1.1 connection.
        { name: 'conversations', test: id => CONVERSATION_VIEWS.some(view => isView(id, view)) },
      ] } }
    }
  },
  server: { port: 5173, strictPort: true }
}));
