import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import type { Plugin } from 'vite';

type Shape = [tag: string, attributes: Record<string, string | number>, children?: Shape[]];
interface Icon { name: string; size?: number; width?: number; height?: number; aliases?: string[]; node: Shape[] }

const escaped = (value: string | number): string => String(value).replaceAll('&', '&amp;').replaceAll('"', '&quot;');
const markup = (shapes: Shape[]): string => shapes.map(([tag, attributes]) =>
  `<${tag}${Object.entries(attributes).map(([name, value]) => ` ${name}="${escaped(value)}"`).join('')}/>`).join('');

/** The attributes the app gives its icons. One takes no other: `lib/icon-plugin.test.ts` names a caller that wants more. */
export const GLYPH_PROPS = ['size', 'strokeWidth', 'class', 'fill', 'color', 'style', 'aria-hidden', 'aria-label'];

const SHARED = '\0boite-glyph/glyph.js';
/**
 * What every icon does, once for all: a mount clones the finished svg `@lucide/svelte` draws and one effect sets what
 * the caller chose. Lucide's file hands its shapes to a shared component, which draws each as a `svelte:element` with
 * its attributes spread on: two components, a template and an effect a shape for a picture that never changes.
 *
 * These are the calls Svelte's compiler writes for such a component, by hand because it writes them again for each: 300
 * icons weighed 100 KB more. A Svelte that renames one fails the build, one that changes one fails the test.
 */
const GLYPH = `import * as $ from 'svelte/internal/client';
export const glyph = (box, classes, shapes) => {
  const root = $.from_svg('<svg xmlns="http://www.w3.org/2000/svg" viewBox="' + box + '" stroke-linecap="round" stroke-linejoin="round">' + shapes + '</svg>');
  return ($$anchor, $$props) => {
    const svg = root();
    $.template_effect(() => {
      $.set_attribute(svg, 'width', $$props.size ?? 24);
      $.set_attribute(svg, 'height', $$props.size ?? 24);
      $.set_attribute(svg, 'fill', $$props.fill ?? 'none');
      $.set_attribute(svg, 'stroke', $$props.color || 'currentColor');
      $.set_attribute(svg, 'stroke-width', $$props.strokeWidth ?? 2);
      $.set_class(svg, 0, $.clsx(['lucide ' + classes + ' lucide-icon', $$props.class]));
      $.set_style(svg, $$props.style);
      $.set_attribute(svg, 'aria-hidden', $$props['aria-hidden'] ?? ($$props['aria-label'] ? undefined : 'true'));
      $.set_attribute(svg, 'aria-label', $$props['aria-label']);
    });
    $.append($$anchor, svg);
  };
};
`;

/** One icon as a component of its own, which holds its shapes and its names alone. */
export function glyphSource(icon: Icon): string {
  const classes = [icon.name, ...(icon.aliases ?? [])].filter(name => name.trim() !== '').map(name => `lucide-${name}`).join(' ');
  const box = `0 0 ${icon.size ?? icon.width ?? 24} ${icon.size ?? icon.height ?? 24}`;
  return `import { glyph } from ${JSON.stringify(SHARED)};\nexport default /*#__PURE__*/ glyph(${[box, classes, markup(icon.node)].map(text => JSON.stringify(text)).join(', ')});\n`;
}

/** The shapes one of Lucide's own files holds. */
export function readGlyph(file: string): Icon {
  const data = /^<script module[^>]*>export const __iconData = (\{.*\});$/m.exec(readFileSync(file, 'utf8'))?.[1];
  if (!data) throw new Error(`${file} no longer holds its shapes as this plugin reads them`);
  return JSON.parse(data) as Icon;
}

const ICON = '\0boite-icon/';
const LUCIDE = dirname(createRequire(import.meta.url).resolve('@lucide/svelte'));
let files: Map<string, string> | undefined;

/** Lucide's file for each name its barrel exports, today's and former. */
function fileOf(name: string): string | undefined {
  files ??= new Map(['icons/index.js', 'aliases/aliases.js'].flatMap(list =>
    [...readFileSync(join(LUCIDE, list), 'utf8').matchAll(/^export \{ default as (\w+) \} from '.*\/([\w-]+)\.\w+';$/gm)].map((found): [string, string] => [found[1]!, found[2]!])));
  return files.get(name);
}

/** The icon a name of the package stands for: a former name leads to today's file. */
function iconOf(name: string): string {
  const icon = /^export \{ default \} from ["']\.\/([\w-]+)\.svelte["'];?$/m.exec(readFileSync(join(LUCIDE, 'icons', `${name}.js`), 'utf8'))?.[1];
  if (!icon) throw new Error(`@lucide/svelte/icons/${name} no longer leads to an icon as this plugin reads it`);
  return icon;
}

/**
 * `import { Copy } from '@lucide/svelte'` as an import of that one icon. Through the barrel, the first file to draw an
 * icon had all 2,200 compiled: 50 s of a cold test run, and as many requests of a page `vite dev` serves.
 */
export function directIcons(code: string): string {
  return code.replace(/import\s*\{([^}]*)\}\s*from\s*'@lucide\/svelte';?/g, (whole, list: string) => {
    const kept: string[] = [];
    const direct = list.split(',').map(name => name.trim()).filter(Boolean).flatMap((entry) => {
      const [name, local = name] = entry.split(/\s+as\s+/), file = fileOf(name!);
      if (!file) kept.push(entry);
      return file ? [`import ${local} from '@lucide/svelte/icons/${file}';`] : [];
    });
    if (kept.length) direct.push(`import { ${kept.join(', ')} } from '@lucide/svelte';`);
    return direct.join(' ') + '\n'.repeat(whole.split('\n').length - 1);
  });
}

/**
 * Every icon of `@lucide/svelte` is `glyphSource`, in the build and in the tests: what a test renders is what ships.
 * `vite dev` keeps the package as it bundled it ahead, once: icon by icon, each new one met has it bundle again and reload.
 */
export function lucideGlyphs(): Plugin {
  return {
    name: 'boite-lucide-glyphs',
    enforce: 'pre',
    apply: (_, { command }) => command === 'build' || !!process.env.VITEST,
    resolveId(id) {
      const name = /^@lucide\/svelte\/icons\/([\w-]+)$/.exec(id)?.[1];
      return name ? { id: `${ICON}${iconOf(name)}.js`, moduleSideEffects: false } : id === SHARED ? id : null;
    },
    load(id) {
      if (id === SHARED) return GLYPH;
      return id.startsWith(ICON) ? glyphSource(readGlyph(join(LUCIDE, 'icons', `${id.slice(ICON.length, -'.js'.length)}.svelte`))) : null;
    },
    transform(code, id) {
      return !id.includes('node_modules') && code.includes(`from '@lucide/svelte'`) ? { code: directIcons(code), map: null } : null;
    },
  };
}
