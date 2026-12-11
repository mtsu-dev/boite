/** Pure helpers for DesignSurface: dropped file parsing, starter frames, and pin feedback prompts. */
import { DESIGN_PIN_REFERENCES_PER_TURN, DESIGN_ROOT, type DesignDevice, type DesignDocument, type DesignFrame, type DesignImportSource, type PreviewReference } from '@boite/contracts';

export function bytesToBase64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}

export async function fileToImportSource(file: File): Promise<DesignImportSource | null> {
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
    const id = `pin-${doc.slug.slice(0, 32)}-${pin.id.slice(0, 40)}`.replace(/[^\w-]/g, '-');
    return {
      id,
      url: 'about:srcdoc',
      selector: (pin.selector ?? '').slice(0, 1000),
      text: pin.text.slice(0, 1000),
      bounds: { x: Math.round(pin.x), y: Math.round(pin.y), width: 0, height: 0 },
      design: {
        slug: doc.slug,
        frameId: pin.frameId,
        pinId: pin.id,
        title: doc.title.slice(0, 200),
        ...(frame?.title ? { frameTitle: frame.title.slice(0, 200) } : {}),
        ...(frame?.file ? { frameFile: frame.file.slice(0, 240) } : {}),
        ...(pin.stroke?.length ? { hasStroke: true } : {}),
      },
    };
  });
}

export function formatPinsPrompt(doc: DesignDocument): { text: string; count: number } {
  const open = doc.annotations.filter((a) => !a.resolved);
  const frameMap = new Map(doc.frames.map((f) => [f.id, f]));
  const lines = [
    `Design feedback for \`${DESIGN_ROOT}/${doc.slug}\` (${doc.title}):`,
    ...open.map((pin, idx) => {
      const frame = frameMap.get(pin.frameId);
      const where = frame ? `${frame.title} (${frame.file})` : pin.frameId;
      const sel = pin.selector ? ` selector \`${pin.selector}\`` : '';
      return `${idx + 1}. [${pin.id}] ${where} at (${Math.round(pin.x)}, ${Math.round(pin.y)})${sel}: ${pin.text}`;
    }),
    `Please update the artboards and resolve applied pins with \`boite design resolve ${doc.slug} <pin-id>\`.`,
  ];
  return { text: lines.join('\n'), count: open.length };
}
