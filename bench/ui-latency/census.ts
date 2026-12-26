import { resolve } from 'node:path';
import { KINDS } from './kinds.ts';
import { Bench, launch, serve } from './run.ts';

/** What Svelte keeps for each effect and derived, reported by the build (`ui-latency.ts`). */
interface Reaction { parent: Reaction | null; ctx: object | null; nodes?: { start: Node | null } | null }

function installCensus(): void {
  const effects: Reaction[] = [], deriveds: Reaction[] = [], listeners = new WeakMap<EventTarget, number>();
  const listen = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (this: EventTarget, ...rest: Parameters<typeof listen>) {
    listeners.set(this, (listeners.get(this) ?? 0) + 1);
    return listen.apply(this, rest);
  };
  /** The message a reaction draws in: that of the nearest one above it that holds nodes. */
  const rowOf = (reaction: Reaction) => {
    for (let one: Reaction | null = reaction; one; one = one.parent) {
      const start = one.nodes?.start;
      if (start) return (start instanceof Element ? start : start.parentElement)?.closest('[data-mid]');
    }
    return null;
  };
  Object.assign(globalThis, {
    __born: (reaction: Reaction, derived: boolean) => { (derived ? deriveds : effects).push(reaction); },
    __census: () => [...document.querySelectorAll('[data-testid=timeline] [data-mid]')].map(row => {
      const all = [row, ...row.querySelectorAll('*')], own = effects.filter(effect => rowOf(effect) === row);
      const handlers = all.flatMap(element => Object.getOwnPropertySymbols(element).filter(symbol => symbol.description === 'events')
        .flatMap(symbol => Object.keys((element as unknown as Record<symbol, object>)[symbol]!)));
      return {
        kind: row.getAttribute('data-mid')!,
        elements: all.length,
        hidden: all.filter(element => !element.checkVisibility({ opacityProperty: true, visibilityProperty: true })).length,
        icons: all.filter(element => element instanceof SVGElement).length,
        listeners: all.reduce((sum, element) => sum + (listeners.get(element) ?? 0), handlers.length),
        effects: own.length,
        deriveds: deriveds.filter(derived => rowOf(derived) === row).length,
        components: new Set(own.map(effect => effect.ctx)).size,
        tree: row.outerHTML,
      };
    }),
  });
}

interface Row { kind: string; elements: number; hidden: number; icons: number; listeners: number; effects: number; deriveds: number; components: number; tree: string }
const COLUMNS = ['elements', 'hidden', 'icons', 'listeners', 'effects', 'deriveds', 'components'] as const;

/** What one message of each kind is made of, at rest and with no pointer on it. */
export async function runCensus(options: { bundle?: string; against?: string; browser?: string; json?: string }): Promise<void> {
  if (!options.bundle) throw new Error('--census needs --bundle <dir>: build one with --build <dir>');
  const said: Record<string, Row[][]> = {};
  for (const phone of [false, true]) {
    const sides = [options.against, options.bundle].filter(side => side !== undefined);
    for (const side of sides) {
      const server = serve(resolve(side));
      const page = await launch(server.url.origin, phone ? { width: 390, height: 844 } : { width: 1440, height: 900 }, options.browser, phone);
      try {
        await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `(${installCensus.toString()})()` });
        const bench = new Bench(page, server.url.origin, undefined);
        await page.navigate(`${server.url.origin}/?fake=1&latency=100`);
        await page.waitFor('__bench.store.booted', 30_000);
        await page.evaluate(`void __bench.store.open(${JSON.stringify(KINDS)})`);
        await page.waitFor(`document.querySelector('[data-mid="prose and summary"]')`, 10_000);
        await bench.frames(20);
        (said[phone ? 'phone' : 'desktop'] ??= []).push(await page.evaluate<Row[]>('__census()'));
      } finally {
        await page.close();
        server.stop(true);
      }
    }
  }
  for (const [screen, sides] of Object.entries(said)) {
    console.log(`\n| ${screen}${sides.length > 1 ? ', before > after' : ''} | ${COLUMNS.join(' | ')} |\n| --- |${' ---: |'.repeat(COLUMNS.length)}`);
    for (const { kind } of sides.at(-1)!) {
      console.log(`| ${kind} | ${COLUMNS.map(column => sides.map(rows => rows.find(row => row.kind === kind)?.[column] ?? 'none').join(' > ')).join(' | ')} |`);
    }
  }
  if (options.json) await Bun.write(options.json, JSON.stringify(said, null, 1));
}
