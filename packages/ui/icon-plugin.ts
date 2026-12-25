import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import type { Plugin } from 'vite';

type Shape = [tag: string, attributes: Record<string, string | number>, children?: Shape[]];
interface Icon { name: string; size?: number; width?: number; height?: number; aliases?: string[]; node: Shape[] }

const escaped = (value: string | number): string => String(value).replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('{', '&#123;');
const markup = (shapes: Shape[]): string => shapes.map(([tag, attributes]) =>
  `<${tag}${Object.entries(attributes).map(([name, value]) => ` ${name}="${escaped(value)}"`).join('')} />`).join('');

/**
 * One icon as a component of its own: the svg `@lucide/svelte` draws, its shapes in the template. Lucide's file hands
 * the shapes to a shared component, which draws each as a `svelte:element` with its attributes spread on: two
 * components, a template and an effect a shape for a picture that never changes. Here a mount clones the finished svg
 * and one effect sets what the caller chose.
 *
 * It takes the attributes the app gives its icons and no other: `lib/icon-plugin.test.ts` names a caller that wants more.
 */
export const GLYPH_PROPS = ['size', 'strokeWidth', 'class', 'fill', 'color', 'style', 'aria-hidden', 'aria-label'];

export function glyphSource(icon: Icon): string {
  const classes = ['lucide', icon.name, ...(icon.aliases ?? [])].filter(name => name.trim() !== '').map((name, at) => at ? `lucide-${name}` : name).concat('lucide-icon').join(' ');
  return `<script>let { size, strokeWidth, class: extra, fill, color, style, 'aria-hidden': hidden, 'aria-label': label } = $props();</script>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${icon.size ?? icon.width ?? 24} ${icon.size ?? icon.height ?? 24}" stroke-linecap="round" stroke-linejoin="round" width={size ?? 24} height={size ?? 24} fill={fill ?? 'none'} stroke={color || 'currentColor'} stroke-width={strokeWidth ?? 2} class={['${classes}', extra]} {style} aria-hidden={hidden ?? (label ? undefined : 'true')} aria-label={label}>${markup(icon.node)}</svg>
`;
}

/** The shapes one of Lucide's own files holds. */
export function readGlyph(file: string): Icon {
  const data = /^<script module[^>]*>export const __iconData = (\{.*\});$/m.exec(readFileSync(file, 'utf8'))?.[1];
  if (!data) throw new Error(`${file} no longer holds its shapes as this plugin reads them`);
  return JSON.parse(data) as Icon;
}

const LUCIDE = dirname(createRequire(import.meta.url).resolve('@lucide/svelte'));
let files: Map<string, string> | undefined;

/** Lucide's file for each name its barrel exports, today's and former. */
function fileOf(name: string): string | undefined {
  files ??= new Map(['icons/index.js', 'aliases/aliases.js'].flatMap(list =>
    [...readFileSync(join(LUCIDE, list), 'utf8').matchAll(/^export \{ default as (\w+) \} from '.*\/([\w-]+)\.\w+';$/gm)].map((found): [string, string] => [found[1]!, found[2]!])));
  return files.get(name);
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
    load(id) {
      return /[\\/]@lucide[\\/]svelte[\\/]dist[\\/]icons[\\/][^\\/?]+\.svelte$/.test(id) ? glyphSource(readGlyph(id)) : null;
    },
    transform(code, id) {
      return !id.includes('node_modules') && code.includes(`from '@lucide/svelte'`) ? { code: directIcons(code), map: null } : null;
    },
  };
}
