/**
 * `boite design` subcommand: lets any agent create, inspect, edit, import and
 * open multi-artboard designs stored under `.boite/designs/<slug>/`.
 */
import { extname, isAbsolute, resolve } from 'node:path';
import { markFeature, slugifyDesignTitle } from '@boite/contracts';
import type { DesignDevice, DesignFrame, DesignImportSource } from '@boite/contracts';
import type { CoreClient } from '../client.ts';

markFeature('boite-feature:design');

type Printer = (lines: string[], value: unknown) => void;

const ALLOWED_IMPORT_KINDS = new Set(['figma-file', 'claude-design', 'figma-api', 'html']);

export const DESIGN_HELP = `usage: boite design <action> [args]

  list                                     list designs in .boite/designs/
  create <title> [--slug s] [--from-project]
                                           create a new design workspace
  open [slug] [--frame <id>]               open the design canvas in the panel
  inspect <slug>                           print frames, tweaks, and open pins
  delete <slug>                            delete a design (owner only)
  frame add <slug> <id> [title] [--title t] [--file path] [--width 1280] [--height 800] [--device desktop|tablet|mobile|none]
                                           add or update an artboard (HTML from --file, or preserves existing file)
  frame link <slug> <from> <to> [--label text]
                                           connect two artboards with a flow arrow
  frame remove <slug> <id>                 remove an artboard from the canvas
  import <path-or-figma-url> [--slug s] [--title t] [--kind figma-file|claude-design|figma-api|html] [--token t]
                                           import .fig, Figma URL, Claude Design .zip/.html, or HTML (file paths must be inside this checkout)
  extract [slug] [--slug s]                extract CSS tokens and components from this repo
  resolve <slug> <annotation-id> [--reopen]
                                           mark a user pin/annotation resolved (or reopen it)

Files live in .boite/designs/<slug>/ (design.json, tokens.css, frames/*.html, assets/*).
Edit tokens.css or frames/*.html directly to live-reload; use boite design for design.json changes.`;

interface FlagMap {
  positional: string[];
  flags: Map<string, string | true>;
}

function parseDesignArgs(args: string[]): FlagMap {
  const positional: string[] = [];
  const flags = new Map<string, string | true>();
  const booleanFlags = new Set(['from-project', 'reopen']);
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i]!;
    if (arg.startsWith('--')) {
      const name = arg.slice(2);
      if (booleanFlags.has(name)) {
        flags.set(name, true);
      } else {
        const value = args[i + 1];
        if (value === undefined || value.startsWith('--')) {
          throw new Error(`design: --${name} needs a value`);
        }
        flags.set(name, value);
        i += 1;
      }
    } else {
      positional.push(arg);
    }
  }
  return { positional, flags };
}

function assertAllowedFlags(action: string, flags: Map<string, string | true>, allowed: readonly string[]): void {
  const set = new Set(allowed);
  for (const name of flags.keys()) {
    if (!set.has(name)) {
      const expected = allowed.length > 0 ? ` (expected: ${allowed.map((f) => `--${f}`).join(', ')})` : ' (takes no flags)';
      throw new Error(`design ${action}: unknown flag --${name}${expected}`);
    }
  }
}

function strFlag(flags: Map<string, string | true>, name: string): string | undefined {
  const v = flags.get(name);
  return typeof v === 'string' ? v : undefined;
}

function numFlag(flags: Map<string, string | true>, name: string, fallback: number): number {
  const v = strFlag(flags, name);
  if (v === undefined) return fallback;
  const n = Number(v);
  if (!Number.isFinite(n)) throw new Error(`design: --${name} must be a number, got ${v}`);
  return n;
}

function absPath(cwd: string, p: string): string {
  return isAbsolute(p) ? p : resolve(cwd, p);
}

export async function designCommand(
  client: CoreClient,
  threadId: string,
  cwd: string,
  rest: string[],
  print: Printer,
  figmaToken?: string,
): Promise<void> {
  const { positional, flags } = parseDesignArgs(rest);
  const action = positional[0] ?? 'help';

  if (action === 'help') {
    print(DESIGN_HELP.split('\n'), { help: DESIGN_HELP });
    return;
  }

  if (action === 'list') {
    assertAllowedFlags('list', flags, []);
    const list = await client.call('design.list', { threadId });
    print(
      list.length === 0
        ? ['designs: none']
        : list.map((d) => `${d.slug} ${JSON.stringify(d.title)} frames=${d.frameCount} openPins=${d.openAnnotations}`),
      list,
    );
    return;
  }

  if (action === 'create') {
    assertAllowedFlags('create', flags, ['slug', 'from-project']);
    const title = positional.slice(1).join(' ').trim();
    if (!title) throw new Error('design create needs a title');
    const slug = strFlag(flags, 'slug');
    const fromProjectTokens = flags.get('from-project') === true;
    const doc = await client.call('design.create', {
      threadId,
      title,
      ...(slug ? { slug } : {}),
      ...(fromProjectTokens ? { fromProjectTokens: true } : {}),
    });
    print(
      [
        `created: ${doc.slug}`,
        `dir: .boite/designs/${doc.slug}`,
        `frames: ${doc.frames.map((f) => `${f.id} (${f.file})`).join(', ')}`,
      ],
      doc,
    );
    return;
  }

  if (action === 'open') {
    assertAllowedFlags('open', flags, ['frame']);
    const slug = positional[1];
    const frameId = strFlag(flags, 'frame');
    const surface = {
      kind: 'design' as const,
      ...(slug ? { slug } : {}),
      ...(frameId ? { frameId } : {}),
    };
    const { shown } = await client.call('panel.open', { threadId, surface });
    print([`shown: ${shown ? 'yes' : 'no, queued on panel'}`], { shown, surface });
    return;
  }

  if (action === 'inspect') {
    assertAllowedFlags('inspect', flags, []);
    const slug = positional[1];
    if (!slug) throw new Error('design inspect needs a slug');
    const bundle = await client.call('design.get', { threadId, slug });
    const doc = bundle.document;
    const lines = [
      `design: ${doc.slug} ${JSON.stringify(doc.title)}`,
      `dir: .boite/designs/${doc.slug}`,
      `tokens: ${doc.tokensFile} (${bundle.tokensCss.length} bytes)`,
      `frames (${doc.frames.length}):`,
      ...doc.frames.map((f) => `  - ${f.id} ${JSON.stringify(f.title)} ${f.width}x${f.height} (${f.file})`),
    ];
    if (doc.edges.length > 0) {
      lines.push(`edges (${doc.edges.length}):`);
      for (const e of doc.edges) lines.push(`  - ${e.from} -> ${e.to}${e.label ? ` (${e.label})` : ''}`);
    }
    if (doc.tweaks.length > 0) {
      lines.push(`tweaks (${doc.tweaks.length}): ${doc.tweaks.map((t) => `${t.variable}=${t.value}`).join(', ')}`);
    }
    const openPins = doc.annotations.filter((a) => !a.resolved);
    lines.push(`open pins (${openPins.length}):`);
    for (const pin of openPins) {
      lines.push(`  - ${pin.id} @${pin.frameId} (${Math.round(pin.x)},${Math.round(pin.y)})${pin.selector ? ` [${pin.selector}]` : ''}: ${pin.text}`);
    }
    print(lines, bundle);
    return;
  }

  if (action === 'delete') {
    assertAllowedFlags('delete', flags, []);
    const slug = positional[1];
    if (!slug) throw new Error('design delete needs a slug');
    const result = await client.call('design.delete', { threadId, slug });
    print([result.deleted ? `deleted: ${slug}` : `not found: ${slug}`], result);
    return;
  }

  if (action === 'frame') {
    const sub = positional[1];
    const slug = positional[2];
    if (!sub || !slug) throw new Error('design frame expects add|link|remove <slug> ...');

    if (sub === 'add') {
      assertAllowedFlags('frame add', flags, ['title', 'file', 'width', 'height', 'device']);
      const id = positional[3];
      if (!id) throw new Error('design frame add needs <slug> <id> [title]');
      const titleFlag = strFlag(flags, 'title');
      const positionalTitle = positional.slice(4).join(' ').trim();
      const sourceFile = strFlag(flags, 'file');

      const bundle = await client.call('design.get', { threadId, slug });
      const existing = bundle.document.frames.find((f) => f.id === id);

      const title = titleFlag || positionalTitle || existing?.title || id;
      const width = flags.has('width') ? numFlag(flags, 'width', 1280) : (existing?.width ?? 1280);
      const height = flags.has('height') ? numFlag(flags, 'height', 800) : (existing?.height ?? 800);
      const device = flags.has('device')
        ? (strFlag(flags, 'device') as DesignDevice | undefined)
        : existing?.device;

      const frame: DesignFrame = {
        ...existing,
        id,
        title,
        file: existing?.file ?? `frames/${id}.html`,
        x: existing?.x ?? 0,
        y: existing?.y ?? 0,
        width,
        height,
        ...(device ? { device } : {}),
      };

      if (sourceFile) delete frame.url;
      const htmlFile = sourceFile ? absPath(cwd, sourceFile) : undefined;
      const html = !htmlFile && !existing
        ? `<!doctype html>\n<html><head><meta charset="utf-8"><link rel="stylesheet" href="../tokens.css"></head><body><h1>${title.replace(/[<>&]/g, '')}</h1></body></html>\n`
        : undefined;

      const doc = await client.call('design.frame.write', {
        threadId,
        slug,
        frame,
        ...(htmlFile ? { htmlFile } : {}),
        ...(html !== undefined ? { html } : {}),
      });
      print([`frame: ${id} written to .boite/designs/${slug}/${frame.file}`], doc);
      return;
    }

    if (sub === 'link') {
      assertAllowedFlags('frame link', flags, ['label']);
      const from = positional[3];
      const to = positional[4];
      if (!from || !to) throw new Error('design frame link needs <slug> <from> <to>');
      const label = strFlag(flags, 'label');
      const bundle = await client.call('design.get', { threadId, slug });
      const existingByPair = bundle.document.edges.find((e) => e.from === from && e.to === to);
      let edgeId = existingByPair?.id;
      if (!edgeId) {
        const baseId = `e_${slugifyDesignTitle(`${from}-${to}`).slice(0, 44)}`;
        const used = new Set(bundle.document.edges.map((e) => e.id));
        edgeId = baseId;
        let suffix = 2;
        while (used.has(edgeId)) edgeId = `${baseId}-${suffix++}`;
      }
      const edges = [
        ...bundle.document.edges.filter((e) => !(e.from === from && e.to === to)),
        { id: edgeId, from, to, ...(label ? { label } : {}) },
      ];
      const doc = await client.call('design.save', { threadId, slug, document: { ...bundle.document, edges } });
      print([`linked: ${from} -> ${to}${label ? ` (${label})` : ''}`], doc);
      return;
    }

    if (sub === 'remove') {
      assertAllowedFlags('frame remove', flags, []);
      const frameId = positional[3];
      if (!frameId) throw new Error('design frame remove needs <slug> <frame-id>');
      const doc = await client.call('design.frame.remove', { threadId, slug, frameId });
      print([`removed frame: ${frameId}`], doc);
      return;
    }

    throw new Error(`design frame: unknown action ${sub}`);
  }

  if (action === 'import') {
    assertAllowedFlags('import', flags, ['kind', 'slug', 'title', 'token']);
    const target = positional[1];
    if (!target) throw new Error('design import needs a local file path or Figma URL');
    const explicitKind = strFlag(flags, 'kind');
    if (explicitKind !== undefined && !ALLOWED_IMPORT_KINDS.has(explicitKind)) {
      throw new Error(`design import: unknown --kind "${explicitKind}" (expected: figma-file, claude-design, figma-api, html)`);
    }
    const slug = strFlag(flags, 'slug');
    const title = strFlag(flags, 'title');
    const tokenFlag = strFlag(flags, 'token');
    const cliWarnings: string[] = [];
    if (tokenFlag) {
      cliWarnings.push('Passing --token on the command line may expose it in process listings; prefer the FIGMA_TOKEN environment variable.');
    }

    let source: DesignImportSource;
    if (explicitKind === 'figma-api' || /^https?:\/\/([^/]*\.)?figma\.com\//i.test(target)) {
      const token = tokenFlag ?? figmaToken;
      source = { kind: 'figma-api', url: target, ...(token ? { token } : {}) };
    } else {
      const path = absPath(cwd, target);
      const ext = extname(target).toLowerCase();
      if (explicitKind === 'figma-file' || ext === '.fig') {
        source = { kind: 'figma-file', path };
      } else if (explicitKind === 'claude-design' || ext === '.zip') {
        source = { kind: 'claude-design', path };
      } else if (explicitKind === 'html') {
        source = { kind: 'html', path };
      } else {
        source = { kind: 'claude-design', path };
      }
    }

    const result = await client.call('design.import', {
      threadId,
      source,
      ...(slug ? { slug } : {}),
      ...(title ? { title } : {}),
    });
    const lines = [
      `imported: ${result.document.slug} (${result.document.title})`,
      `frames: ${result.framesImported}, tokens: ${result.tokensExtracted}, assets: ${result.assetsImported}`,
      `dir: .boite/designs/${result.document.slug}`,
      ...cliWarnings.map((w) => `warning: ${w}`),
      ...result.warnings.map((w) => `warning: ${w}`),
    ];
    print(lines, result);
    return;
  }

  if (action === 'extract') {
    assertAllowedFlags('extract', flags, ['slug']);
    const slug = strFlag(flags, 'slug') ?? positional[1];
    const result = await client.call('design.extractSystem', {
      threadId,
      ...(slug ? { slug } : {}),
    });
    print([result.summary, ...(slug ? [`updated: .boite/designs/${slug}/tokens.css`] : [])], result);
    return;
  }

  if (action === 'resolve') {
    assertAllowedFlags('resolve', flags, ['reopen']);
    const slug = positional[1];
    const resolveId = positional[2];
    if (!slug || !resolveId) throw new Error('design resolve needs <slug> <annotation-id>');
    const resolved = flags.get('reopen') !== true;
    const doc = await client.call('design.annotate', { threadId, slug, resolveId, resolved });
    print([`${resolved ? 'resolved' : 'reopened'}: ${resolveId} in ${slug}`], doc);
    return;
  }

  throw new Error(`design: unknown action ${action}. Run 'boite design help'.`);
}
