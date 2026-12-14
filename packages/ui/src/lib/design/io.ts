/** Design canvas edits, dropped file parsing, starter frames and pin feedback. */
import { DESIGN_PIN_REFERENCES_PER_TURN, DESIGN_IMPORT_MAX_BYTES, markFeature, type DesignDevice, type DesignDocument, type DesignFrame, type DesignImportSource, type PreviewReference } from '@boite/contracts';

import { strings } from '../strings';

markFeature('boite-feature:design');

// The core announces a revision before the RPC returns. Hold those events
// until the queue drains, then reload only if another writer or disk edit saved.
export class DesignEditQueue {
  private tail = Promise.resolve();
  private pending = 0;
  private updates = new Set<number>();
  private diskPending = false;

  get busy(): boolean {
    return this.pending > 0;
  }

  defer(at: number, disk = false): boolean {
    if (!this.pending) return false;
    if (disk) this.diskPending = true;
    else this.updates.add(at);
    return true;
  }

  run(write: () => Promise<number | void>, refresh: () => void): Promise<void> {
    this.pending++;
    this.tail = this.tail.then(async () => {
      try {
        const revision = await write();
        if (revision !== undefined) this.updates.delete(revision);
      } finally {
        if (--this.pending === 0 && (this.updates.size > 0 || this.diskPending)) {
          this.updates.clear();
          this.diskPending = false;
          refresh();
        }
      }
    });
    return this.tail;
  }
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}

export async function fileToImportSource(file: File): Promise<DesignImportSource | null> {
  if (file.size > DESIGN_IMPORT_MAX_BYTES) throw new Error(strings.design.importTooLarge);
  const lower = file.name.toLowerCase();
  if (lower.endsWith('.fig')) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    return { kind: 'figma-file', bytesBase64: bytesToBase64(bytes), fileName: file.name };
  }
  if (lower.endsWith('.zip')) {
    const bytes = new Uint8Array(await file.arrayBuffer());
    return { kind: 'claude-design', zipBase64: bytesToBase64(bytes), fileName: file.name };
  }
  if (lower.endsWith('.html') || lower.endsWith('.htm')) {
    return { kind: 'claude-design', html: await file.text(), fileName: file.name };
  }
  return null;
}

export function buildPresetFrame(
  preset: 'desktop' | 'tablet' | 'mobile',
  existingIds: ReadonlySet<string>,
): { frame: DesignFrame; html: string } {
  const specs: Record<'desktop' | 'tablet' | 'mobile', { w: number; h: number; label: string; device: DesignDevice }> = {
    desktop: { w: 1280, h: 800, label: 'Desktop', device: 'desktop' },
    tablet: { w: 820, h: 1080, label: 'Tablet', device: 'tablet' },
    mobile: { w: 390, h: 844, label: 'Mobile', device: 'mobile' },
  };
  const spec = specs[preset];
  let n = existingIds.size + 1;
  while (existingIds.has(`${preset}-${n}`)) n += 1;
  const id = `${preset}-${n}`;
  const title = `${spec.label} ${n}`;
  const frame: DesignFrame = {
    id,
    title,
    file: `frames/${id}.html`,
    x: 0,
    y: 0,
    width: spec.w,
    height: spec.h,
    device: spec.device,
  };
  const html = `<!doctype html>\n<html><head><meta charset="utf-8"><link rel="stylesheet" href="../tokens.css"><style>body{margin:0;padding:32px;font-family:var(--font-sans,system-ui);background:var(--bg,Canvas);color:var(--text,CanvasText)}</style></head><body><h1>${title}</h1></body></html>\n`;
  return { frame, html };
}

export function nextDuplicateFrameId(baseId: string, existingIds: ReadonlySet<string>): string {
  const stem = baseId.slice(0, 48);
  let candidate = `${stem}-copy`;
  let n = 2;
  while (existingIds.has(candidate)) {
    candidate = `${stem}-copy-${n++}`;
  }
  return candidate;
}

/** Build structured composer attachment cards from a design's open annotation pins. */
export function designPinsToReferences(doc: DesignDocument, pinIds?: readonly string[]): PreviewReference[] {
  const filter = pinIds ? new Set(pinIds) : null;
  const open = doc.annotations.filter((a) => !a.resolved && (!filter || filter.has(a.id)));
  const frameMap = new Map(doc.frames.map((f) => [f.id, f]));
  return open.slice(0, DESIGN_PIN_REFERENCES_PER_TURN).map((pin) => {
    const frame = frameMap.get(pin.frameId);
    const id = crypto.randomUUID();
    return {
      id,
      url: 'about:srcdoc',
      selector: (pin.selector ?? '').slice(0, 1000),
      text: pin.text,
      bounds: { x: Math.round(pin.x), y: Math.round(pin.y), width: 0, height: 0 },
      design: {
        slug: doc.slug,
        frameId: pin.frameId,
        pinId: pin.id,
        title: doc.title.slice(0, 200),
        ...(frame?.title ? { frameTitle: frame.title.slice(0, 200) } : {}),
        ...(frame?.file ? { frameFile: frame.file.slice(0, 240) } : {}),
        ...(pin.stroke?.length ? { hasStroke: true } : {}),
        ...(pin.author ? { author: pin.author } : {}),
      },
    };
  });
}
