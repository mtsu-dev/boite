/*
 * The terminal's colours and font, read from the chrome's theme tokens so the
 * screen changes with the theme. xterm takes `#rrggbb` only for a decoration:
 * `hexColour` resolves any CSS colour through a canvas.
 */

const ANSI = ['black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white'] as const;
const capitalized = (name: string) => name[0]!.toUpperCase() + name.slice(1);

export function token(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/** The chrome's own tokens, ANSI colours included, so the terminal changes with the theme. */
export function theme() {
  const colours: Record<string, string> = {};
  for (const name of ANSI) {
    colours[name] = token(`--ansi-${name}`);
    colours[`bright${capitalized(name)}`] = token(`--ansi-bright-${name}`);
  }
  return {
    ...colours,
    background: token('--color-terminal-background'),
    foreground: token('--color-foreground'),
    cursor: token('--color-foreground'),
    cursorAccent: token('--color-terminal-background'),
    selectionBackground: token('--color-selection'),
    scrollbarSliderBackground: token('--color-border'),
    scrollbarSliderHoverBackground: token('--color-edge'),
    scrollbarSliderActiveBackground: token('--color-edge'),
    // The line left of the scrollbar ruler, drawn in the screen's own colour so it does
    // not show. xterm takes no transparent colour there and draws white instead.
    overviewRulerBorder: hexColour(token('--color-terminal-background'), '#000000')
  };
}

let probe: CanvasRenderingContext2D | null | undefined;

/** A 2D canvas, which xterm's scrollbar ruler draws on. A test page (jsdom) has none. */
export function canDraw(): boolean {
  probe ??= document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  return probe !== null;
}

/**
 * Any CSS colour as `#rrggbb`, the only form xterm takes for a decoration.
 * A theme token can be `oklch(...)` or `color-mix(...)`: the canvas resolves it.
 */
export function hexColour(colour: string, fallback: string): string {
  if (/^#[0-9a-f]{6}$/i.test(colour)) return colour;
  probe ??= document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  if (!probe || colour.length === 0) return fallback;
  probe.clearRect(0, 0, 1, 1);
  probe.fillStyle = fallback;
  probe.fillStyle = colour;
  probe.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = probe.getImageData(0, 0, 1, 1).data;
  if (a === 0) return fallback;
  return `#${[r, g, b].map((n) => n!.toString(16).padStart(2, '0')).join('')}`;
}

/** `a` moved toward `b` by `amount`, both `#rrggbb`: a match tint that keeps the text under it legible. */
export function mixHex(a: string, b: string, amount: number): string {
  const channel = (hex: string, at: number) => parseInt(hex.slice(at, at + 2), 16);
  return `#${[1, 3, 5].map((at) => Math.round(channel(a, at) + (channel(b, at) - channel(a, at)) * amount).toString(16).padStart(2, '0')).join('')}`;
}

export function fontFamily(): string {
  return token('--font-terminal');
}
