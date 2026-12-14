/**
 * Extracts a repo's existing CSS custom properties and component inventory
 * so designs start grounded in the project's real design system.
 */
import { existsSync } from 'node:fs';
import { readdir, readFile } from 'node:fs/promises';
import { basename, join } from 'node:path';
import { markFeature, type DesignSystemExtraction } from '@boite/contracts';
import { existingInside } from '../workdir.ts';

markFeature('boite-feature:design');

const CANDIDATE_STYLE_FILES = [
  'packages/ui/src/app.css',
  'src/app.css',
  'app.css',
  'src/index.css',
  'src/styles/globals.css',
  'src/styles/tokens.css',
  'styles/globals.css',
  'styles/tokens.css',
  'tokens.css',
  'src/tokens.css',
  'app/globals.css',
];

const CANDIDATE_COMPONENT_DIRS = [
  'packages/ui/src/components',
  'src/components',
  'components',
  'app/components',
];

const MAX_TOKENS = 200;
const MAX_COMPONENTS = 40;

export async function extractProjectDesignSystem(cwd: string): Promise<DesignSystemExtraction> {
  const vars = new Map<string, string>();
  const sources: string[] = [];

  for (const rel of CANDIDATE_STYLE_FILES) {
    const abs = join(cwd, rel);
    if (!existsSync(abs)) continue;
    let found;
    let raw: string;
    try {
      found = existingInside(cwd, rel, 'file', 'design system source');
      if (found.stats.size > 512 * 1024) continue;
      raw = await readFile(found.absolute, 'utf8');
    } catch {
      continue;
    }
    const content = raw.replace(/\/\*[\s\S]*?\*\//g, '');
    const propRe = /(--[A-Za-z0-9_-]{1,64})\s*:\s*([^;{}]+?)(?:;|(?=\s*\}))/g;
    let count = 0;
    let m: RegExpExecArray | null;
    while ((m = propRe.exec(content)) !== null && vars.size < MAX_TOKENS) {
      const name = m[1]!;
      const value = m[2]!.trim();
      if (value.length > 0 && value.length <= 180 && !/<\/style/i.test(value) && !vars.has(name)) {
        vars.set(name, value);
        count += 1;
      }
    }
    if (count > 0) sources.push(found.relative);
  }

  const components: string[] = [];
  for (const rel of CANDIDATE_COMPONENT_DIRS) {
    const abs = join(cwd, rel);
    if (!existsSync(abs)) continue;
    try {
      const found = existingInside(cwd, rel, 'dir', 'component dir');
      const entries = await readdir(found.absolute, { withFileTypes: true });
      for (const entry of entries) {
        if (components.length >= MAX_COMPONENTS) break;
        if (!entry.isFile()) continue;
        if (/\.(svelte|tsx|jsx|vue)$/.test(entry.name) && !entry.name.includes('.test.')) {
          components.push(basename(entry.name).replace(/\.[^.]+$/, ''));
        }
      }
      if (components.length > 0) break;
    } catch {
      // Ignore unreadable component dirs.
    }
  }

  const colorTokens: string[] = [];
  const radiusTokens: string[] = [];
  const fontTokens: string[] = [];
  const lines: string[] = [
    '/* Extracted from project stylesheets by Boite Design */',
    ':root {',
  ];
  for (const [name, value] of vars) {
    lines.push(`  ${name}: ${value};`);
    if (/color|bg|surface|accent|ink|border|edge|fg|foreground|muted/i.test(name)) colorTokens.push(`${name}: ${value}`);
    else if (/radius/i.test(name)) radiusTokens.push(`${name}: ${value}`);
    else if (/font/i.test(name)) fontTokens.push(`${name}: ${value}`);
  }
  lines.push('}', '');

  const summaryLines = [
    `Extracted ${vars.size} CSS custom properties from ${sources.length > 0 ? sources.join(', ') : 'no project stylesheets'}.`,
  ];
  if (colorTokens.length > 0) summaryLines.push(`Colors (${colorTokens.length}): ${colorTokens.slice(0, 8).join(', ')}`);
  if (radiusTokens.length > 0) summaryLines.push(`Radii (${radiusTokens.length}): ${radiusTokens.slice(0, 6).join(', ')}`);
  if (fontTokens.length > 0) summaryLines.push(`Fonts (${fontTokens.length}): ${fontTokens.slice(0, 4).join(', ')}`);
  if (components.length > 0) summaryLines.push(`Components (${components.length}): ${components.slice(0, 20).join(', ')}`);

  return {
    tokensCss: lines.join('\n'),
    summary: summaryLines.join('\n'),
    sources,
    tokenCount: vars.size,
  };
}
