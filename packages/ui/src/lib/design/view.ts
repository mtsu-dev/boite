/**
 * Canvas geometry, camera framing, smooth flight interpolation and cubic bezier
 * flow connectors.
 */
import { markFeature, type DesignEdge, type DesignFrame, type DesignSide } from '@boite/contracts';

markFeature('boite-feature:design');

export interface Box {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface View {
  x: number;
  y: number;
  k: number;
}

export interface Insets {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

export const MIN_K = 0.08;
export const MAX_K = 3;

export function clampK(k: number): number {
  if (!Number.isFinite(k) || k <= 0) return MIN_K;
  return Math.min(MAX_K, Math.max(MIN_K, k));
}

const easeOutQuart = (t: number): number => 1 - Math.pow(1 - t, 4);

/**
 * Flight between two views: center moves in world space while zoom moves in
 * log space, dipping slightly on long flights so context stays visible.
 */
export function flight(from: View, to: View, w: number, h: number) {
  const fk = clampK(from.k);
  const tk = clampK(to.k);
  const safeFrom: View = { x: Number.isFinite(from.x) ? from.x : 0, y: Number.isFinite(from.y) ? from.y : 0, k: fk };
  const safeTo: View = { x: Number.isFinite(to.x) ? to.x : 0, y: Number.isFinite(to.y) ? to.y : 0, k: tk };
  const c0 = { x: (w / 2 - safeFrom.x) / fk, y: (h / 2 - safeFrom.y) / fk };
  const c1 = { x: (w / 2 - safeTo.x) / tk, y: (h / 2 - safeTo.y) / tk };
  const dist = Math.hypot(c1.x - c0.x, c1.y - c0.y) * Math.min(fk, tk);
  const far = Math.min(1, Math.max(0, dist / Math.max(1, Math.hypot(w, h)) - 0.4));
  const duration = 260 + 160 * far;
  const l0 = Math.log(fk);
  const l1 = Math.log(tk);
  return {
    duration,
    at(t: number): View {
      if (t >= 1) return safeTo;
      const e = easeOutQuart(t);
      const k = Math.exp(l0 + (l1 - l0) * e) * (1 - 0.22 * far * Math.sin(Math.PI * e));
      const cx = c0.x + (c1.x - c0.x) * e;
      const cy = c0.y + (c1.y - c0.y) * e;
      return { k, x: w / 2 - cx * k, y: h / 2 - cy * k };
    },
  };
}

/** Computes the View that frames `box` comfortably inside the viewport minus chrome insets. */
export function frameBox(
  box: Box,
  w: number,
  h: number,
  maxK = 1.0,
  inset: Insets = { top: 64, right: 32, bottom: 72, left: 32 },
  minK = 0,
): View {
  if (!Number.isFinite(w) || !Number.isFinite(h) || w <= 0 || h <= 0) {
    return { x: 0, y: 0, k: 1 };
  }
  const side = Math.min(40, w * 0.05);
  const fw = Math.max(64, w - inset.left - inset.right - side * 2);
  const fh = Math.max(64, h - inset.top - inset.bottom);
  const k = clampK(Math.max(minK, Math.min(fw / Math.max(1, box.width), fh / Math.max(1, box.height), maxK)));
  const y = box.height * k > fh
    ? inset.top - box.y * k
    : inset.top + fh / 2 - (box.y + box.height / 2) * k;
  return { k, x: inset.left + side + fw / 2 - (box.x + box.width / 2) * k, y };
}

/** Bounding box of all artboards on the canvas, or null when empty. */
export function framesBounds(frames: readonly DesignFrame[]): Box | null {
  if (frames.length === 0) return null;
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  for (const f of frames) {
    minX = Math.min(minX, f.x);
    minY = Math.min(minY, f.y);
    maxX = Math.max(maxX, f.x + f.width);
    maxY = Math.max(maxY, f.y + f.height);
  }
  return { x: minX, y: minY, width: Math.max(1, maxX - minX), height: Math.max(1, maxY - minY) };
}

const NORMAL: Record<DesignSide, [number, number]> = {
  top: [0, -1],
  right: [1, 0],
  bottom: [0, 1],
  left: [-1, 0],
};

export function anchor(box: Box, side: DesignSide): [number, number] {
  if (side === 'top') return [box.x + box.width / 2, box.y];
  if (side === 'bottom') return [box.x + box.width / 2, box.y + box.height];
  if (side === 'left') return [box.x, box.y + box.height / 2];
  return [box.x + box.width, box.y + box.height / 2];
}

export function autoSides(a: Box, b: Box): [DesignSide, DesignSide] {
  const dx = b.x + b.width / 2 - (a.x + a.width / 2);
  const dy = b.y + b.height / 2 - (a.y + a.height / 2);
  if (Math.abs(dx) * a.height > Math.abs(dy) * a.width) return dx > 0 ? ['right', 'left'] : ['left', 'right'];
  return dy > 0 ? ['bottom', 'top'] : ['top', 'bottom'];
}

export function edgeCurve(edge: DesignEdge, a: Box, b: Box): { d: string; mid: [number, number] } {
  const [fa, tb] = autoSides(a, b);
  const s1 = edge.fromSide ?? fa;
  const s2 = edge.toSide ?? tb;
  const p1 = anchor(a, s1);
  const p2 = anchor(b, s2);
  const dist = Math.max(40, Math.min(200, Math.hypot(p2[0] - p1[0], p2[1] - p1[1]) / 2));
  const n1 = NORMAL[s1];
  const n2 = NORMAL[s2];
  const c1: [number, number] = [p1[0] + n1[0] * dist, p1[1] + n1[1] * dist];
  const c2: [number, number] = [p2[0] + n2[0] * dist, p2[1] + n2[1] * dist];
  return {
    d: `M${p1[0]},${p1[1]} C${c1[0]},${c1[1]} ${c2[0]},${c2[1]} ${p2[0]},${p2[1]}`,
    mid: [(p1[0] + p2[0] + 3 * (c1[0] + c2[0])) / 8, (p1[1] + p2[1] + 3 * (c1[1] + c2[1])) / 8],
  };
}
