import { describe, expect, test } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { appCss } from '../test/app-css';
import { accentHex, contrast, mixColor, paletteTokens } from './color-math';

const css = appCss();

/**
 * The text tiers of `app.css` against every ground they sit on, in both
 * themes. The subtle tier carries paths, timestamps and hints, so it is text
 * and has to clear WCAG AA (4.5:1) on the raised surface-3 too, with margin:
 * 8:1 on every ground, and within 7 L* of the muted tier, while
 * the three tiers stay at least 3 L* apart so the hierarchy still reads.
 */

function block(selector: string): string {
  const start = css.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`app.css has no ${selector} block`);
  return css.slice(start, css.indexOf('}', start));
}

function token(scope: string, name: string): string {
  const match = new RegExp(`${name}:\\s*(#[0-9a-f]{6})\\s*;`, 'i').exec(scope);
  if (!match?.[1]) throw new Error(`no hex ${name}`);
  return match[1];
}

function luminance(hex: string): number {
  const channel = (i: number) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

function ratio(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** CIE lightness (0 to 100): equal steps look equal, which a contrast ratio near white does not. */
function lightness(hex: string): number {
  const y = luminance(hex);
  return y > 216 / 24389 ? 116 * Math.cbrt(y) - 16 : (24389 / 27) * y;
}

const GROUNDS = ['--color-background', '--color-frame', '--color-surface', '--color-surface-2', '--color-surface-3'];

/** The alpha of a hairline written as `rgba(r, g, b, a)`. */
function alpha(scope: string, name: string): number {
  const match = new RegExp(`${name}:\\s*rgba\\([^)]*,\\s*([\\d.]+)\\)\\s*;`, 'i').exec(scope);
  if (!match?.[1]) throw new Error(`no rgba ${name}`);
  return Number(match[1]);
}

/**
 * Secondary text, the hairline and the edge that must read sit high enough
 * that small meta (timestamps, counts, diff line numbers, the quota line)
 * never reads as dim. A dimmer pair, such as 13.78:1 and 12.39:1 in dark or
 * 13.6:1 and 12.51:1 in light, fails the floors below.
 */
const FLOORS = {
  dark: { muted: 14.1, subtle: 13, border: 0.09, edge: 0.13 },
  light: { muted: 13.8, subtle: 13, border: 0.095, edge: 0.19 }
};

describe.each([
  ['dark', ':root'],
  ['light', "[data-theme='light']"]
] as const)('%s theme', (theme, selector) => {
  const scope = block(selector);

  test('the Activity count clears 4.5:1 on its solid badge', () => {
    const ink = /--color-on-live:\s*var\((--[\w-]+)\)/.exec(scope)?.[1];
    expect(ink).toBeDefined();
    expect(ratio(token(scope, ink!), token(scope, '--color-live'))).toBeGreaterThanOrEqual(4.5);
  });

  test('the figure of a limit clears 4.5:1 on every ground, green, yellow and red', () => {
    const mixed = (one: string, other: string, share: number) => '#' + [1, 3, 5].map((at) =>
      Math.round(parseInt(one.slice(at, at + 2), 16) * share + parseInt(other.slice(at, at + 2), 16) * (1 - share)).toString(16).padStart(2, '0')).join('');
    const kept = [...block(':root').matchAll(/--limit-\w+-ink: color-mix\(in srgb, var\(--limit-\w+\) (\d+)%, var\(--color-foreground\)\)/g)];
    expect(kept).toHaveLength(3);
    for (const [at, colour] of ['--color-success', '--limit-low', '--color-danger'].entries()) {
      const ink = mixed(token(scope, colour), token(scope, '--color-foreground'), Number(kept[at]![1]) / 100);
      for (const ground of GROUNDS) expect(ratio(ink, token(scope, ground)), `${colour} on ${ground}`).toBeGreaterThanOrEqual(4.5);
    }
  });

  test('secondary and tertiary text read at a glance on every ground', () => {
    for (const ground of GROUNDS) {
      expect(ratio(token(scope, '--color-muted-foreground'), token(scope, ground)), `muted on ${ground}`).toBeGreaterThanOrEqual(FLOORS[theme].muted);
      expect(ratio(token(scope, '--color-subtle'), token(scope, ground)), `subtle on ${ground}`).toBeGreaterThanOrEqual(FLOORS[theme].subtle);
    }
  });

  test('the hairline and the edge read one step stronger, the edge still over the hairline', () => {
    const [border, edge] = [alpha(scope, '--color-border'), alpha(scope, '--color-edge')];
    expect(border).toBeGreaterThanOrEqual(FLOORS[theme].border);
    expect(edge).toBeGreaterThanOrEqual(FLOORS[theme].edge);
    expect(edge).toBeGreaterThan(border);
  });

  test.each(['--color-subtle', '--color-muted-foreground'])('%s clears 4.5:1 on every ground', (tier) => {
    for (const ground of GROUNDS) expect(ratio(token(scope, tier), token(scope, ground)), `${tier} on ${ground}`).toBeGreaterThanOrEqual(4.5);
  });

  test('subtle, the faintest informational text, clears 8:1 on every ground', () => {
    for (const ground of GROUNDS) expect(ratio(token(scope, '--color-subtle'), token(scope, ground)), `subtle on ${ground}`).toBeGreaterThanOrEqual(8);
  });

  test('the three tiers stay a visible step apart, subtle one step under muted', () => {
    const [primary, muted, subtle] = ['--color-foreground', '--color-muted-foreground', '--color-subtle'].map((name) => lightness(token(scope, name)));
    expect(Math.abs(primary! - muted!), 'primary to muted').toBeGreaterThanOrEqual(3);
    expect(Math.abs(muted! - subtle!), 'muted to subtle').toBeGreaterThanOrEqual(3);
    // More than one step under muted reads as dim (8.6 L* in dark, 8.8 in light).
    expect(Math.abs(muted! - subtle!), 'muted to subtle').toBeLessThanOrEqual(7);
  });
});

/**
 * The frame, the page, a card and a raised fill each sit one visible
 * tonal step apart, so a card reads as a card without glass or a gradient.
 * The dark ladder climbs about 4 L* a step and the light frame sits 6.9 L*
 * under the page; a ladder of 3.8, 3.5 and 2.5 (dark) or a frame 5.5 under
 * the page (light) fails these floors.
 */
test.each([
  ['dark', ':root', { framePage: 4, pageCard: 3.5, cardRaised: 3.5, pageRaised: 7.5 }],
  ['light', "[data-theme='light']", { framePage: 6.5, pageCard: 2, cardRaised: 1.5, pageRaised: 4 }]
] as const)('%s: frame, page, card and raised fill are one tonal step apart', (_theme, selector, floors) => {
  const scope = block(selector);
  const [frame, page, card, raised] = ['--color-frame', '--color-background', '--color-surface', '--color-surface-2'].map((name) => lightness(token(scope, name)));
  expect(Math.abs(page! - frame!), 'frame to page').toBeGreaterThanOrEqual(floors.framePage);
  expect(Math.abs(card! - page!), 'page to card').toBeGreaterThanOrEqual(floors.pageCard);
  expect(Math.abs(raised! - card!), 'card to raised fill').toBeGreaterThanOrEqual(floors.cardRaised);
  expect(Math.abs(raised! - page!), 'page to raised fill').toBeGreaterThanOrEqual(floors.pageRaised);
});

/**
 * One soft elevation for the composer card and a sheet, its top light
 * no stronger than the hairline and its falloff short, so it lifts without a
 * glow; a phone sheet wears it on the sheet fill, the top of the ladder.
 */
test.each([
  ['dark', ':root'],
  ['light', "[data-theme='light']"]
] as const)('%s: one soft elevation, a hairline top light and no glow', (theme, selector) => {
  const scope = block(selector);
  const rule = /--elevation-soft:\s*inset 0 1px 0 rgb\(255 255 255 \/ ([\d.]+)\)([^;]*);/.exec(scope);
  expect(rule, '--elevation-soft').not.toBeNull();
  if (theme === 'dark') expect(Number(rule![1]), 'top light under the hairline').toBeLessThanOrEqual(alpha(scope, '--color-border'));
  const shadows = [...rule![2]!.matchAll(/0 (\d+)px (\d+)px(?: (-?\d+)px)? rgb\(0 0 0 \/ ([\d.]+)\)/g)];
  expect(shadows.length, 'a contact shadow and a falloff').toBe(2);
  // A falloff pulled in under the card by its spread: no halo past its edges.
  for (const [, , blur, spread] of shadows) expect(Number(blur) + 2 * Number(spread ?? 0)).toBeLessThanOrEqual(8);
  expect(block(':root')).toMatch(/--shadow-composer:\s*var\(--elevation-soft\);/);
  expect(css).toMatch(/\[data-mobile-sheet='true'\] \{ background: var\(--color-sheet\) !important; box-shadow: var\(--elevation-soft\) !important; \}/);
});

/**
 * A phone's sheet dims the screen behind it less than a dialog does,
 * so the screen it rose from stays in view (a dialog's 0.55 and 0.35 would hide
 * it). The inset card's top light reads as a layer over the frame without a
 * wide blur, glass or a gradient (0.035 in dark).
 */
test.each([
  ['dark', ':root', { sheet: 0.35, light: 0.06 }],
  ['light', "[data-theme='light']", { sheet: 0.22, light: 0.85 }]
] as const)('%s: a sheet dims less than a dialog, the inset card carries a top light', (_theme, selector, most) => {
  const scope = block(selector);
  const [sheet, dialog] = [alpha(scope, '--sheet-scrim'), alpha(scope, '--color-scrim')];
  expect(sheet).toBeLessThanOrEqual(most.sheet);
  expect(sheet).toBeLessThan(dialog);
  expect(sheet, 'still a dim').toBeGreaterThanOrEqual(0.15);
  const frame = /--shadow-frame:\s*inset 0 1px 0 rgb\(255 255 255 \/ ([\d.]+)\)([^;]*);/.exec(scope);
  expect(Number(frame?.[1]), 'top light').toBeGreaterThanOrEqual(most.light);
  // A contact shadow only: no wide blur beside the card.
  for (const blur of [...(frame?.[2] ?? '').matchAll(/0 \d+px (\d+)px/g)].map((match) => Number(match[1]))) expect(blur).toBeLessThanOrEqual(4);
});

test('a phone sheet draws the sheet scrim behind it', () => {
  expect(css).toMatch(/\.mobile-sheet-backdrop \{[^}]*background: var\(--sheet-scrim\)/);
});

/** `oklch()` as a browser paints it on an sRGB screen: each channel clipped. */
function oklch(l: number, c: number, hue: number): string {
  const a = c * Math.cos(hue * Math.PI / 180), b = c * Math.sin(hue * Math.PI / 180);
  const [x, y, z] = [(l + 0.3963377774 * a + 0.2158037573 * b) ** 3, (l - 0.1055613458 * a - 0.0638541728 * b) ** 3, (l - 0.0894841775 * a - 1.291485548 * b) ** 3] as const;
  return '#' + [4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z, -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z, -0.0041960863 * x - 0.7034186147 * y + 1.707614701 * z]
    .map((v) => Math.round(255 * Math.min(1, Math.max(0, v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055))).toString(16).padStart(2, '0')).join('');
}

/**
 * The accent and the amber as words: a count, a clock, a marker. The two lively tones read at 1.5 to 2.3:1 and 2.3 to
 * 3.7:1 on light paper, so words take an ink of their own: 4.5:1 on every ground, at rest, hovered, pressed and under
 * a wash of their colour, whatever hue the accent wears.
 */
describe.each([
  ['dark', ':root', '#ffffff'],
  ['light', "[data-theme='light']", '#000000']
] as const)('the accent and the amber as words, %s theme', (theme, selector, veil) => {
  const scope = block(selector);
  const value = (name: string) => new RegExp(`${name}:\\s*([^;]+);`).exec(scope)?.[1]?.trim();
  const amber = token(scope, '--color-live');
  const inks = [...Array(72).keys()].map((step): [string, string, string] => {
    const hue = step * 5;
    const own = /^oklch\(([\d.]+)% ([\d.]+) var\(--accent-hue\)\)$/.exec(value('--color-accent-text') ?? '');
    return [`accent ${hue}`, accentHex(hue), own ? oklch(Number(own[1]) / 100, Number(own[2]), hue) : accentHex(hue)];
  });
  inks.push(['amber', amber, value('--color-live-text') === 'var(--color-live)' ? amber : token(scope, '--color-live-text')]);

  test('read at 4.5:1 on every ground, hovered, pressed and washed', () => {
    const under: string[] = [];
    for (const [name, fill, ink] of inks) {
      for (const ground of GROUNDS) {
        const base = token(scope, ground);
        const states = { rest: base, hover: mixColor(base, veil, alpha(scope, '--color-hover')), pressed: mixColor(base, veil, alpha(scope, '--color-active')), washed: mixColor(base, ink, 0.14), soft: mixColor(base, fill, 0.18) };
        for (const [state, paper] of Object.entries(states)) {
          if (contrast(ink, paper) < 4.5) under.push(`${theme} ${name} ${ink} on ${ground} ${state}: ${contrast(ink, paper).toFixed(2)}`);
        }
      }
    }
    expect(under).toEqual([]);
  });

  test('a palette with no accent or amber of its own takes the same inks', () => {
    const [paper, ink] = theme === 'light' ? ['#ffffff', '#111111'] : ['#111111', '#ffffff'];
    const tokens = paletteTokens({ background: paper, frame: paper, surface: paper, foreground: ink });
    for (const name of ['--color-accent-text', '--color-live-text']) expect(tokens[name], name).toBe(value(name));
  });
});

/** A switch that is on reads as on at a glance, without the accent: the filled foreground track, a primary's ink as the knob. */
test('a switch on wears the foreground track and its ink knob; off, a ringed track with a knob nearer the ink than the rim', () => {
  const root = block(':root');
  expect(root).toMatch(/--switch-on:\s*var\(--color-foreground\);/);
  expect(root).toMatch(/--switch-knob-on:\s*var\(--color-on-foreground\);/);
  expect(root).toMatch(/--switch-off:\s*var\(--color-surface-3\);/);
  expect(root).toMatch(/--switch-knob:\s*color-mix\(in oklab, var\(--color-foreground\) \d+%, var\(--color-surface\)\);/);
  expect(css).toMatch(/role=switch\], \.switch \{[^}]*border: [^;]*solid var\(--switch-rim\)/);
});

/** sRGB to OKLab and back, for the `color-mix(in oklab, ...)` a token is written as. */
function oklab(hex: string): number[] {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s];
}

function fromOklab([L, a, b]: number[]): string {
  const l = (L! + 0.3963377774 * a! + 0.2158037573 * b!) ** 3;
  const m = (L! - 0.1055613458 * a! - 0.0638541728 * b!) ** 3;
  const s = (L! - 0.0894841775 * a! - 1.291485548 * b!) ** 3;
  const linear = [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  return '#' + linear.map((v) => {
    const c = Math.min(1, Math.max(0, v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055));
    return Math.round(c * 255).toString(16).padStart(2, '0');
  }).join('');
}

function mixOklab(a: string, b: string, share: number): string {
  const [x, y] = [oklab(a), oklab(b)];
  return fromOklab(x.map((v, i) => v * share + y[i]! * (1 - share)));
}

/**
 * An off switch is drawn, not guessed: its rim and its knob clear 3:1 against
 * every card surface it sits on, the raised one its track is filled with
 * included, in both themes and every curated palette. The knob sits nearer the
 * ink than the rim, so off reads as available rather than dimmed.
 */
describe('an off switch reads on every card', () => {
  const rim = /--switch-rim:\s*color-mix\(in oklab, var\(--color-foreground\) (\d+)%, var\(--color-surface\)\);/.exec(block(':root'));
  const share = Number(rim?.[1]) / 100;
  const knob = /--switch-knob:\s*color-mix\(in oklab, var\(--color-foreground\) (\d+)%, var\(--color-surface\)\);/.exec(block(':root'));
  const knobShare = Number(knob?.[1]) / 100;
  const themes: [string, string, string, string[]][] = [
    ...([['dark', ':root'], ['light', "[data-theme='light']"]] as const).map(([name, selector]): [string, string, string, string[]] => {
      const scope = block(selector);
      return [name, token(scope, '--color-foreground'), token(scope, '--color-surface'), ['--color-surface', '--color-surface-2', '--color-surface-3'].map((ground) => token(scope, ground))];
    }),
    ...[...css.matchAll(/--palette-((?:dark|light)-[\w-]+?)-surface-low:/g)].map((match): [string, string, string, string[]] => {
      const role = (name: string) => token(css, `--palette-${match[1]}-${name}`);
      return [match[1]!, role('foreground'), role('surface-low'), [role('surface-low'), role('surface'), role('surface-high')]];
    })
  ];

  test('the rim is a mix of the ink into the card', () => {
    expect(share).toBeGreaterThan(0);
    expect(knobShare).toBeGreaterThan(share);
    expect(themes.length).toBeGreaterThanOrEqual(8);
  });

  test.each(themes)('%s: the rim and knob clear 3:1 on every card surface', (_name, ink, surface, grounds) => {
    const color = mixOklab(ink, surface, share);
    const knobColor = mixOklab(ink, surface, knobShare);
    for (const ground of grounds) {
      expect(ratio(color, ground), `rim ${color} on ${ground}`).toBeGreaterThanOrEqual(3);
      expect(ratio(knobColor, ground), `knob ${knobColor} on ${ground}`).toBeGreaterThanOrEqual(3);
    }
  });
});

/**
 * The suggested next message is an offer the owner may take, not words they
 * wrote: it sits a clear step under the subtle tier, so it never passes for a
 * typed draft. It clears 4.5:1 on the composer's fill in both default themes,
 * and 3:1 in every curated palette, whose softer inks and fills leave less room
 * under their subtle tier: still far over a placeholder, which may be faint.
 */
describe('the suggested next message reads under typed text', () => {
  const mix = /--color-suggestion:\s*color-mix\(in oklab, var\(--color-foreground\) (\d+)%, var\(--color-surface-2\)\);/.exec(block(':root'));
  const share = Number(mix?.[1]) / 100;
  const themes: [string, string, string, string, number][] = [
    ...([['dark', ':root'], ['light', "[data-theme='light']"]] as const).map(([name, selector]): [string, string, string, string, number] => {
      const scope = block(selector);
      return [name, token(scope, '--color-foreground'), token(scope, '--color-subtle'), token(scope, '--color-surface-2'), 4.5];
    }),
    ...[...css.matchAll(/--palette-((?:dark|light)-[\w-]+?)-surface-low:/g)].map((match): [string, string, string, string, number] => {
      const role = (name: string) => token(css, `--palette-${match[1]}-${name}`);
      return [match[1]!, role('foreground'), role('subtle'), role('surface'), 3];
    })
  ];

  test('it is a mix of the ink into the composer fill', () => {
    expect(share).toBeGreaterThan(0);
    expect(share).toBeLessThan(1);
    expect(themes.length).toBeGreaterThanOrEqual(8);
  });

  test.each(themes)('%s: readable on the composer, at least 15 L* under the subtle tier', (_name, ink, subtle, ground, floor) => {
    const color = mixOklab(ink, ground, share);
    expect(ratio(color, ground), `${color} on ${ground}`).toBeGreaterThanOrEqual(floor);
    expect(Math.abs(lightness(subtle) - lightness(color)), `${color} against ${subtle}`).toBeGreaterThanOrEqual(15);
  });
});

test('a menu or popover edge sits one step over the edge, toward the text, in every theme and palette', () => {
  expect(block(':root')).toMatch(/--overlay-edge:\s*color-mix\(in srgb, var\(--color-edge\), var\(--color-foreground\) \d+%\);/);
});

/**
 * The curated palettes carry their own text tiers. Their subtle gets the same
 * lift as the default: within 7 L* of its muted tier, so tertiary text does
 * not read dim on any theme. The small tier keeps a margin over AA: muted
 * 7.35:1 and subtle 6.7:1 on every ground the palette draws, and the
 * foreground stays 3 L* clear of the lifted muted, the subtle 3 L* under it,
 * so the hierarchy still reads. The selection stands 5 L* off the surface and the
 * raised fill, so a selected row never differs by a near-identical grey (2.5
 * L* under a raised fill does).
 */
describe('curated palettes', () => {
  const ids = [...css.matchAll(/--palette-((?:dark|light)-[\w-]+?)-subtle:/g)].map((match) => match[1]!);
  const PALETTE_GROUNDS = ['background', 'frame', 'surface', 'surface-low', 'surface-high'];

  test('every curated palette is read', () => {
    expect(ids.length).toBeGreaterThanOrEqual(11);
  });

  // Each palette with margin over the floor, not on it (a subtle at 6.6 or a muted at 7.3 fails).
  test.each(ids)('%s: muted clears 7.35:1 and subtle 6.7:1 on every ground, subtle 3 to 7 L* under muted, the foreground 3 L* past muted', (id) => {
    const value = (name: string) => new RegExp(`--palette-${id}-${name}:\\s*(#[0-9a-f]{6})\\s*;`, 'i').exec(css)?.[1];
    const grounds = PALETTE_GROUNDS.map(value).filter((hex): hex is string => !!hex);
    const [foreground, muted, subtle] = [value('foreground'), value('muted-foreground'), value('subtle')];
    expect(grounds.length, 'grounds').toBeGreaterThanOrEqual(4);
    expect(muted && subtle, 'muted and subtle').toBeTruthy();
    for (const ground of grounds) {
      expect(ratio(subtle!, ground), `subtle on ${ground}`).toBeGreaterThanOrEqual(6.7);
      expect(ratio(muted!, ground), `muted on ${ground}`).toBeGreaterThanOrEqual(7.35);
      expect(ratio(foreground!, ground), `foreground on ${ground}`).toBeGreaterThanOrEqual(7.25);
    }
    expect(Math.abs(lightness(muted!) - lightness(subtle!)), 'muted to subtle').toBeLessThanOrEqual(7);
    expect(Math.abs(lightness(muted!) - lightness(subtle!)), 'muted to subtle').toBeGreaterThanOrEqual(3);
    expect(Math.abs(lightness(foreground!) - lightness(muted!)), 'foreground to muted').toBeGreaterThanOrEqual(3);
  });

  /**
   * Every palette's ladder a clear step a layer. Dark: frame, page, card, raised and pressed climb
   * (Catppuccin's raised fill sat 3 L* under its page, Tokyo Night's frame 2.5 under it); OLED keeps
   * its black frame and page. Light: the frame well under the page, the raised fill over it, the pressed fill under.
   */
  test.each(ids)('%s: frame, page, card, raised and pressed fills are a clear step apart', (id) => {
    const value = (name: string) => lightness(new RegExp(`--palette-${id}-${name}:\\s*(#[0-9a-f]{6})\\s*;`, 'i').exec(css)![1]!);
    const [frame, page, card, raised, pressed] = ['frame', 'background', 'surface-low', 'surface', 'surface-high'].map(value);
    if (id.startsWith('dark')) {
      if (id !== 'dark-oled') expect(page! - frame!, 'frame to page').toBeGreaterThanOrEqual(4);
      expect(card! - page!, 'page to card').toBeGreaterThanOrEqual(3);
      expect(raised! - card!, 'card to raised').toBeGreaterThanOrEqual(3);
      expect(pressed! - raised!, 'raised to pressed').toBeGreaterThanOrEqual(3);
    } else {
      expect(page! - frame!, 'frame to page').toBeGreaterThanOrEqual(6.5);
      expect(raised! - page!, 'page to raised').toBeGreaterThanOrEqual(4);
      expect(page! - pressed!, 'pressed under the page').toBeGreaterThanOrEqual(3.5);
    }
  });

  test.each(ids)('%s: the selection stands 5 L* off the surface and the raised fill', (id) => {
    const value = (name: string) => new RegExp(`--palette-${id}-${name}:\\s*(#[0-9a-f]{6})\\s*;`, 'i').exec(css)?.[1];
    const selection = lightness(value('selection')!);
    for (const ground of ['surface', 'surface-high']) expect(Math.abs(selection - lightness(value(ground)!)), `selection to ${ground}`).toBeGreaterThanOrEqual(5);
  });
});

/**
 * The floor in the components: informational text (timestamps, machine
 * names, meta, diff context, setting descriptions) takes a text token at
 * `--color-subtle` or brighter, never a fade of one. Faint is for disabled
 * text and placeholders only, and a rule that colours text does not fade it
 * with opacity, which would drop it under the floor on every ground.
 */
describe('text in the components stays at or above the subtle tier', () => {
  /** The tokens text may wear: the three text tiers, the state inks and the inks of a filled chip. */
  const TEXT = new Set([
    '--color-foreground', '--color-muted-foreground', '--color-subtle', '--color-code-foreground',
    '--color-danger', '--color-live-text', '--color-on-live', '--color-success', '--color-accent-text', '--color-resident',
    '--color-accent-ink', '--color-on-danger', '--color-on-foreground', '--primary-ink', '--color-background', '--color-surface',
    // Code's inks and the warning that asks nothing, each set in app.css at reading contrast.
    '--syntax-keyword', '--syntax-string', '--syntax-comment', '--color-caution',
    // How near its end a limit is, for figures.
    '--limit-ok-ink', '--limit-low-ink', '--limit-end-ink',
    // The instrumental tier of a thread (app.css): the secondary and subtle inks under other names.
    '--instrument-ink', '--instrument-meta',
    // Set by a component to one of the above.
    '--tone', '--verdict', '--mark', '--tint',
    // A palette tile's sample: that palette's own foreground on its own ground (ThemeColors.svelte).
    '--tile-ink',
    // The agent's suggested next message: under the tiers on purpose, held at 4.5:1 below.
    '--color-suggestion'
  ]);
  const KEYWORDS = new Set(['inherit', 'currentColor', 'transparent']);
  /** Where a fade is no text: an idle overlay kept above the floor (0.9 of foreground), icons and bars drawn in a colour. */
  const FADES = new Set(['.pinned-quota', '.spectrum.still', '.omnibox.secure .site', "[data-ring='queued'] .track"]);
  const exempt = (selector: string) => /disabled|placeholder/.test(selector);
  /** Rules that colour a drawing and no word: an icon, a check, a spinner. They keep the lively accent and amber. */
  const GLYPH = /svg(?::first-child)?\)|\.(?:turning|spinner|check|glyph|ring|mark|task-mark|logo|sync-mark|received|bell|bolt-mark|spectrum|microphone|draft|pin-go|bolt)(?![\w-])/;
  const LIVELY = new Set(['--color-accent', '--color-live']);
  /** Rules that colour the icon inside them, whose words have a colour of their own. */
  const AROUND = new Set([
    'components/ActivityNews.svelte: .version-title', 'components/PasteKeyDialog.svelte: header',
    'components/PluginConsent.svelte: .badge', 'components/WorkflowGraph.svelte: .loop-mark.live'
  ]);

  function sources(dir: string): string[] {
    return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
      const path = join(dir, entry.name);
      if (entry.isDirectory()) return sources(path);
      return /\.(svelte|css)$/.test(entry.name) ? [path] : [];
    });
  }

  /** Each rule's selector and declarations, `@keyframes` left out. */
  function rules(path: string): { selector: string; body: string }[] {
    let text = readFileSync(path, 'utf8');
    if (path.endsWith('.svelte')) text = [...text.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((match) => match[1]).join('\n');
    text = text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/@keyframes[^{]*\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, '');
    return [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((match) => ({ selector: match[1]!.trim().replace(/\s+/g, ' '), body: match[2]! }));
  }

  function allowed(value: string, selector: string): boolean {
    const plain = value.replace(/!important/, '').trim();
    if (KEYWORDS.has(plain)) return true;
    if (/transparent/.test(plain) && plain.startsWith('color-mix')) return false;
    const tokens = [...plain.matchAll(/var\((--[\w-]+)/g)].map((match) => match[1]!);
    if (tokens.length === 0 || /#[0-9a-f]{3,8}\b|rgba?\(|hsla?\(/i.test(plain)) return false;
    return tokens.every((name) => TEXT.has(name) || (LIVELY.has(name) && GLYPH.test(selector)) || (name === '--color-faint' && exempt(selector)));
  }

  const files = sources(resolve('src'));

  test('every text colour is a text token, faint only where text is disabled or a placeholder', () => {
    const below: string[] = [];
    for (const file of files) {
      for (const { selector, body } of rules(file)) {
        for (const match of body.matchAll(/(?:^|;)\s*color:\s*([^;]+)/g)) {
          const at = `${relative(resolve('src'), file)}: ${selector}`;
          if (!allowed(match[1]!, AROUND.has(at) ? '.glyph' : selector)) below.push(`${at} { color: ${match[1]!.trim()} }`);
        }
      }
    }
    expect(below).toEqual([]);
  });

  test('a rule that colours text does not fade it with opacity', () => {
    const faded: string[] = [];
    for (const file of files) {
      for (const { selector, body } of rules(file)) {
        const opacity = /(?:^|;)\s*opacity:\s*([\d.]+)/.exec(body);
        const value = Number(opacity?.[1] ?? 1);
        if (value <= 0 || value >= 1 || !/(?:^|;)\s*color:\s*(?!transparent)/.test(body) || exempt(selector) || FADES.has(selector)) continue;
        faded.push(`${relative(resolve('src'), file)}: ${selector} { opacity: ${value} }`);
      }
    }
    expect(faded).toEqual([]);
  });

  test('the scan reads the components: a faded or faint informational colour is caught', () => {
    expect(allowed('color-mix(in srgb, var(--color-foreground) 78%, transparent)', '.preview')).toBe(false);
    expect(allowed('var(--color-faint)', '.bot-section-count')).toBe(false);
    expect(allowed('var(--color-faint)', 'input::placeholder')).toBe(true);
    expect(allowed('var(--color-subtle)', '.meta')).toBe(true);
    expect(allowed('var(--color-accent)', '.state.working')).toBe(false);
    expect(allowed('var(--color-accent)', '.tab.active :global(svg)')).toBe(true);
    expect(files.length).toBeGreaterThan(100);
  });
});

/**
 * One segmented control everywhere, its chosen option a raised neutral: a
 * step over the frame its track sits on, with the edge hairline, never the
 * full ink (white would be louder than the accent and every primary button
 * on the page). A component that restyles the chosen segment brings a
 * second look back.
 */
describe('the chosen segment', () => {
  const rule = /\.segmented button:is\(\.on, \[aria-pressed='true'\]\) \{([^}]*)\}/.exec(css)?.[1] ?? '';

  test('is drawn once in app.css, raised on the segment token with the edge, in the ink', () => {
    expect(rule).toMatch(/background:\s*var\(--segment-on\)/);
    expect(rule).toMatch(/border-color:\s*var\(--color-edge\)/);
    expect(rule).toMatch(/(?:^|;)\s*color:\s*var\(--color-foreground\)/);
    expect(rule).not.toMatch(/--color-on-foreground/);
  });

  test('sits a visible step over the frame in dark and is the white card over the grey frame in light', () => {
    const dark = block(':root');
    // `--segment-on` mixes surface-3 toward the ink in oklab; for a neutral grey oklab's L is the cube root of luminance.
    const mix = /--segment-on:\s*color-mix\(in oklab, var\(--color-surface-3\), var\(--color-foreground\) (\d+)%\);/.exec(dark);
    expect(mix, 'dark --segment-on').not.toBeNull();
    const share = Number(mix![1]) / 100;
    const oklabL = (1 - share) * Math.cbrt(luminance(token(dark, '--color-surface-3'))) + share * Math.cbrt(luminance(token(dark, '--color-foreground')));
    const y = oklabL ** 3;
    const cie = y > 216 / 24389 ? 116 * Math.cbrt(y) - 16 : (24389 / 27) * y;
    expect(cie - lightness(token(dark, '--color-frame')), 'raise over the frame').toBeGreaterThanOrEqual(15);
    expect(lightness(token(dark, '--color-foreground')) - cie, 'still far under the ink').toBeGreaterThanOrEqual(60);
    expect(block("[data-theme='light']")).toMatch(/--segment-on:\s*var\(--color-surface-2\);/);
    const light = block("[data-theme='light']");
    expect(lightness(token(light, '--color-surface-2'))).toBeGreaterThan(lightness(token(light, '--color-frame')));
  });

  test('no component draws its own chosen segment', () => {
    const own: string[] = [];
    for (const file of readdirSync(resolve('src/components'), { recursive: true, encoding: 'utf8' })) {
      if (!file.endsWith('.svelte')) continue;
      const text = readFileSync(join(resolve('src/components'), file), 'utf8');
      const style = [...text.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((match) => match[1]).join('\n');
      if (/\.segmented button(?:\.on|\[aria-pressed='true'\])[^{]*\{[^}]*background/.test(style)) own.push(file);
    }
    expect(own).toEqual([]);
  });
});

/** `color-mix(in srgb, a p%, b)` on two hex colours: sRGB mixes the encoded channels. */
/** OKLab chroma: how coloured a fill reads, whatever its lightness. */
function chroma(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return Math.hypot(1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s);
}

function mixHex(a: string, share: number, b: string): string {
  const channel = (hex: string, i: number) => parseInt(hex.slice(i, i + 2), 16);
  return `#${[1, 3, 5].map((i) => Math.round(channel(a, i) * share + channel(b, i) * (1 - share)).toString(16).padStart(2, '0')).join('')}`;
}

/** An `rgba(r, g, b, a)` token laid over a hex ground. */
function over(scope: string, name: string, ground: string): string {
  const match = new RegExp(`${name}:\\s*rgba\\((\\d+),\\s*(\\d+),\\s*(\\d+),\\s*([\\d.]+)\\)\\s*;`, 'i').exec(scope);
  if (!match) throw new Error(`no rgba ${name}`);
  const top = `#${match.slice(1, 4).map((v) => Number(v).toString(16).padStart(2, '0')).join('')}`;
  return mixHex(top, Number(match[4]), ground);
}

/**
 * A diff reads at a glance: 5 and 16 percent washes read as no change at
 * all, so a changed line carries a wash the eye finds at a glance,
 * the changed words a clear step deeper, add and remove well apart, and code
 * keeps 12:1 on a line, 9:1 on a word, its line number (the secondary ink) 11:1.
 */
describe.each([
  ['dark', ':root'],
  ['light', "[data-theme='light']"]
] as const)('%s: diff washes', (_theme, selector) => {
  const scope = block(selector);
  const root = block(':root');
  const share = (name: string) => {
    const match = new RegExp(`${name}:\\s*color-mix\\(in srgb, var\\((--(?:color|diff)-[\\w-]+)\\) (\\d+)%, var\\(--color-surface-2\\)\\);`).exec(root);
    if (!match) throw new Error(`no ${name}`);
    return mixHex(token(scope, match[1]!), Number(match[2]) / 100, token(scope, '--color-surface-2'));
  };
  const raised = token(scope, '--color-surface-2');
  const [addWash, removeWash, addWord, removeWord] = ['--diff-add-wash', '--diff-remove-wash', '--diff-add-word', '--diff-remove-word'].map(share);
  const distance = (a: string, b: string) => Math.hypot(...[1, 3, 5].map((i) => parseInt(a.slice(i, i + 2), 16) - parseInt(b.slice(i, i + 2), 16)));

  test('a changed line carries a visible wash, the changed words a step deeper', () => {
    // Washes 10 and 12 apart from the raised fill in sRGB sit under this floor.
    for (const wash of [addWash!, removeWash!]) expect(distance(wash, raised), `${wash} reads as tinted`).toBeGreaterThanOrEqual(18);
    // The lines are quiet tints, still told apart by hue; the words, the sign and the bar carry the full colours.
    expect(distance(addWash!, removeWash!), 'add and remove lines apart').toBeGreaterThanOrEqual(10);
    expect(distance(addWord!, removeWord!), 'add and remove words apart').toBeGreaterThanOrEqual(20);
    expect(Math.abs(lightness(addWord!) - lightness(addWash!)), 'added words').toBeGreaterThanOrEqual(4);
    expect(Math.abs(lightness(removeWord!) - lightness(removeWash!)), 'removed words').toBeGreaterThanOrEqual(4);
  });

  // A line's wash is a tint, the words the signal: a wash mixed from the full status colour (0.020 OKLab
  // chroma dark, 0.023 light) is the loudest surface of the app. Half the chroma, the same lightness step.
  test('a changed line is a quiet tint: half the chroma of the words, its lightness step kept', () => {
    const pairs: [string, string][] = [[addWash!, addWord!], [removeWash!, removeWord!]];
    for (const [wash, word] of pairs) {
      expect(chroma(wash), `${wash} chroma`).toBeLessThanOrEqual(0.015);
      expect(chroma(wash), `${wash} under its words`).toBeLessThanOrEqual(chroma(word) / 2.5);
      expect(Math.abs(lightness(wash) - lightness(raised)), `${wash} lightness step`).toBeGreaterThanOrEqual(4.5);
    }
  });

  test('code reads at 12:1 on a changed line and 9:1 on a changed word, its line number at 11:1', () => {
    for (const wash of [addWash!, removeWash!]) expect(ratio(token(scope, '--color-foreground'), wash), `code on ${wash}`).toBeGreaterThanOrEqual(12);
    for (const wash of [addWord!, removeWord!]) expect(ratio(token(scope, '--color-foreground'), wash), `code on ${wash}`).toBeGreaterThanOrEqual(9);
    for (const wash of [addWash!, removeWash!]) expect(ratio(token(scope, '--color-muted-foreground'), wash), `line number on ${wash}`).toBeGreaterThanOrEqual(11);
  });

  test('the selection stands a clear step off the surface and the raised fill', () => {
    for (const ground of ['--color-surface', '--color-surface-2']) {
      const base = token(scope, ground);
      expect(Math.abs(lightness(over(scope, '--color-selection', base)) - lightness(base)), `selection on ${ground}`).toBeGreaterThanOrEqual(10);
    }
  });
});

/** Four neutral roles, an instrumental tier on the secondary inks, one icon stroke by optical size. */
describe('round 20 roles', () => {
  const root = block(':root');

  test('ground, surface, raised and selected name one layer each', () => {
    expect(root).toMatch(/--role-ground:\s*var\(--color-background\);/);
    expect(root).toMatch(/--role-surface:\s*var\(--color-surface\);/);
    expect(root).toMatch(/--role-raised:\s*var\(--color-surface-2\);/);
    expect(root).toMatch(/--role-selected:\s*var\(--color-selection\);/);
  });

  test('the instrumental tier sits one step under the agent words: smaller, on the secondary inks', () => {
    expect(root).toMatch(/--instrument-ink:\s*var\(--color-muted-foreground\);/);
    expect(root).toMatch(/--instrument-meta:\s*var\(--color-subtle\);/);
    expect(root).toMatch(/--instrument-size:\s*var\(--text-body\);/);
    expect(parseInt(/--text-body:\s*(\d+)px/.exec(root)![1]!)).toBeLessThan(parseInt(/--text-title:\s*(\d+)px/.exec(root)![1]!));
    expect(root).toMatch(/--text-min:\s*var\(--text-meta\);/);
  });

  // The desktop's secondary tier half a step up and the instrument meta in the secondary ink; the phone, held sideways too, keeps 13 px.
  test('the desktop meta reads half a step larger and brighter, still under the body', () => {
    const desktop = /@media \(min-width: 961px\), \(min-width: 721px\) and \(min-height: 501px\), \(min-width: 721px\) and \(pointer: fine\) \{\s*:root \{ --text-meta: ([\d.]+)px; --instrument-meta: var\(--color-muted-foreground\); \}/.exec(css);
    expect(desktop, 'desktop meta rule').not.toBeNull();
    const [meta, body] = [Number(desktop![1]), parseInt(/--text-body:\s*(\d+)px/.exec(root)![1]!)];
    expect(meta).toBeGreaterThan(parseInt(/--text-meta:\s*(\d+)px/.exec(root)![1]!));
    expect(meta).toBeLessThan(body);
  });

  test('every line-set Lucide icon takes the stroke token by optical size; heavier marks keep theirs', () => {
    expect(root).toMatch(/--icon-stroke:\s*1\.75;/);
    const small = Number(/--icon-stroke-small:\s*([\d.]+);/.exec(root)![1]);
    const large = Number(/--icon-stroke-large:\s*([\d.]+);/.exec(root)![1]);
    // About one drawn pixel at 12, 16 and 24 px: stroke times size over Lucide's 24 unit box.
    for (const [stroke, size] of [[small, 12], [1.75, 16], [large, 24]] as const) expect((stroke * size) / 24).toBeGreaterThanOrEqual(0.95);
    expect(css).toMatch(/svg\.lucide:is\(\[stroke-width='1\.5'\], \[stroke-width='1\.6'\], \[stroke-width='1\.75'\], \[stroke-width='2'\]\) \{ stroke-width: var\(--icon-stroke\); \}/);
    expect(css).not.toMatch(/svg\.lucide[^{]*\[stroke-width='2\.25'\]/);
  });
});
