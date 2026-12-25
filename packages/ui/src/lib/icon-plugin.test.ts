import { readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { parse } from 'svelte/compiler';
import { flushSync, mount, unmount, type Component } from 'svelte';
import { Copy, Ellipsis } from '@lucide/svelte';
import LucideIcon from '../../node_modules/@lucide/svelte/dist/Icon.svelte';
import { afterEach, expect, test } from 'vitest';
import { directIcons, GLYPH_PROPS, glyphSource, readGlyph } from '../../icon-plugin.ts';

/**
 * `icon-plugin.ts` rewrites every icon the app draws. The barrel still exports Lucide's own component, so the two can
 * be drawn side by side: the svg they leave in the page must be the same.
 */
const mounted: Record<string, unknown>[] = [];
afterEach(() => { for (const instance of mounted.splice(0)) void unmount(instance); document.body.innerHTML = ''; });

type Shape = { tag: string; attributes: Record<string, string>; children: Shape[] };
const shape = (element: Element): Shape => ({
  tag: element.tagName,
  attributes: Object.fromEntries([...element.attributes].map(attribute => [attribute.name, attribute.value])),
  children: [...element.children].map(shape),
});

const lucide = (name: string) => readGlyph(resolve(import.meta.dirname, `../../node_modules/@lucide/svelte/dist/icons/${name}.svelte`));

function draw(component: unknown, props: Record<string, unknown>): Shape {
  const target = document.body.appendChild(document.createElement('div'));
  mounted.push(mount(component as Component<Record<string, unknown>>, { target, props }));
  flushSync();
  return shape(target.querySelector('svg')!);
}

test.each([
  {},
  { size: 13 },
  { size: 14, strokeWidth: 1.5 },
  { size: 16, class: 'spin' },
  { size: 16, class: undefined },
  { color: 'red' },
  { fill: 'currentColor' },
  { 'aria-hidden': 'false' },
  { 'aria-label': 'Copied' },
  { style: 'color: red;' }
])('draws the svg Lucide draws with %o', (props) => {
  // Attribute order aside, the element, its attributes and its shapes are equal.
  expect(draw(Copy, props)).toEqual(draw(LucideIcon, { icon: lucide('copy'), ...props }));
  // An icon with former names carries them as classes.
  expect(draw(Ellipsis, props)).toEqual(draw(LucideIcon, { icon: lucide('ellipsis'), ...props }));
});

test('a shape keeps what would be read as markup', () => {
  const source = glyphSource({ name: 'odd', node: [['path', { d: 'M1 1', id: 'a"b<c>&' }]] });
  const svg = document.body.appendChild(document.createElement('div'));
  svg.innerHTML = JSON.parse(/glyph\(.*, (".*")\);$/m.exec(source)![1]!) as string;
  expect(svg.firstElementChild!.id).toBe('a"b<c>&');
});

test('an import from the barrel reaches the files of its icons alone', () => {
  expect(directIcons(`import { type Icon as Glyph, Copy,\n  CircleAlert as Failed } from '@lucide/svelte';\nconst line = 3;`)).toBe(
    `import Copy from '@lucide/svelte/icons/copy'; import Failed from '@lucide/svelte/icons/circle-alert'; import { type Icon as Glyph } from '@lucide/svelte';\n\nconst line = 3;`);
});

/** An attribute the rewritten icons do not take would be dropped in silence: the caller is named here instead. */
test('no icon of the app is given an attribute its component does not take', () => {
  const root = resolve(import.meta.dirname, '..');
  const extra: string[] = [];
  for (const file of readdirSync(root, { recursive: true, encoding: 'utf8' }).filter(file => file.endsWith('.svelte'))) {
    const source = readFileSync(join(root, file), 'utf8');
    const icons = new Set([...source.matchAll(/import\s*\{([^}]*)\}\s*from\s*'@lucide\/svelte'/g)].flatMap(found => found[1]!.split(',').map(name => name.trim().split(/\s+as\s+/).pop()!)));
    if (!icons.size && !/<[\w.]*icon\b/i.test(source)) continue;
    const walk = (node: unknown): void => {
      if (Array.isArray(node)) { node.forEach(walk); return; }
      if (!node || typeof node !== 'object') return;
      const { type, name, attributes, fragment } = node as { type?: string; name?: string; attributes?: { type: string; name?: string }[]; fragment?: { nodes: unknown[] } };
      if (type === 'Component' && (icons.has(name!) || /(^|\.)icon$/i.test(name!))) {
        for (const attribute of attributes!) if (attribute.type !== 'Attribute' || !GLYPH_PROPS.includes(attribute.name!)) extra.push(`${file}: <${name} ${attribute.name ?? attribute.type}>`);
        if (fragment!.nodes.length) extra.push(`${file}: <${name}> with children`);
      }
      for (const value of Object.values(node)) walk(value);
    };
    walk(parse(source, { modern: true }).fragment);
  }
  expect(extra).toEqual([]);
});
