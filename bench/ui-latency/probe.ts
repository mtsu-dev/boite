export interface ClickSample {
  paintMs: number;
  stableMs: number;
}

interface AnimationFrame extends PerformanceEntry {
  blockingDuration: number;
  scripts: Array<{
    sourceURL: string;
    sourceFunctionName: string;
    sourceCharPosition: number;
    invoker: string;
    duration: number;
    forcedStyleAndLayoutDuration: number;
  }>;
}

export interface FrameSample {
  gaps: number[];
  longTasks: Array<{ atMs: number; duration: number }>;
  longFrames: Array<{ atMs: number; duration: number; blockingDuration: number; scripts: AnimationFrame['scripts'] }>;
}

/** One gesture, from its event to the last frame that changed. Times in ms after the event. */
export interface MoveSample {
  /** First frame drawn after the page's first change. */
  first: number;
  /** First frame where what was asked for is there. */
  view: number;
  /** Last frame that changed it, once every question it asked was answered. */
  whole: number;
  /** Longest task of the page's thread, 0 when none reached 50 ms. */
  held: number;
  /** Longest wait between two frames. */
  gap: number;
  /** Longest time a loading placeholder stood there, 0 when none did. */
  loading: number;
  /** Sum of the layout shifts. */
  shift: number;
  /** What each shift moved: when, how much it counts, and up to five boxes, from where to where. */
  shifts: Array<[at: number, value: number, moved: string[]]>;
  /** Every question asked of the core: its name, when it left, when its answer came. */
  asked: Array<[method: string, sent: number, answered: number]>;
  /** What was in view at each frame where it differed from the frame before: `picture`, and when. */
  pictures: Array<[picture: string, at: number]>;
  focus: string;
}

/** Serialized by CDP and evaluated in the browser, before navigation. */
export function installProbe(): void {
  const inputMs: number[] = [];
  const supported = PerformanceObserver.supportedEntryTypes;

  // A task posted from rAF samples after that rendering opportunity,
  // with no extra frame or CDP round trip in the measurement.
  const channel = new MessageChannel();
  const callbacks: Array<() => void> = [];
  channel.port1.onmessage = () => callbacks.shift()?.();
  const afterPaint = () => new Promise<void>(done => requestAnimationFrame(() => {
    callbacks.push(done);
    channel.port2.postMessage(0);
  }));

  // From the press of the key, its wait for a page at work included, which the input event it makes leaves out.
  let pressed: number | undefined;
  document.addEventListener('keydown', event => { pressed = event.timeStamp; }, true);
  document.addEventListener('input', event => {
    if (!(event.target instanceof Element) || !event.target.matches('[data-testid=composer-input]')) return;
    const start = pressed ?? event.timeStamp;
    pressed = undefined;
    void afterPaint().then(() => inputMs.push(performance.now() - start));
  }, true);

  let clickResult: Promise<ClickSample> | undefined;
  function armClick(selector: string, view: () => Element | null, label: string): void {
    clickResult = new Promise((resolve, reject) => {
      const listener = (event: MouseEvent) => {
        if (!(event.target instanceof Element) || !event.target.closest(selector)) return;
        document.removeEventListener('click', listener, true);
        clearTimeout(timeout);
        performance.mark(label + '/click', { startTime: event.timeStamp });
        void settleView(view, event.timeStamp, label).then(resolve, reject);
      };
      const timeout = setTimeout(() => {
        document.removeEventListener('click', listener, true);
        reject(new Error('Click did not reach ' + selector));
      }, 5000);
      document.addEventListener('click', listener, true);
    });
    void clickResult.catch(() => undefined);
  }

  async function settleView(view: () => Element | null, start: number, label: string): Promise<ClickSample> {
    let paintMs: number | undefined;
    let root: Element | null = null;
    let quietFrames = 0;
    let changed = false;
    let bounds = '';
    let animations: Animation[] = [];
    const observer = new MutationObserver(() => { changed = true; });
    try {
      while (performance.now() - start < 12_000) {
        await afterPaint();
        const next = view();
        if (root !== next) {
          observer.disconnect();
          root = next;
          if (root) observer.observe(root, {
            childList: true, subtree: true, characterData: true,
            attributeFilter: ['hidden', 'aria-busy', 'data-loading'],
          });
          changed = true;
        }
        if (!root || !root.checkVisibility({ contentVisibilityAuto: true, opacityProperty: true, visibilityProperty: true })) {
          quietFrames = 0;
          continue;
        }
        if (paintMs === undefined) {
          paintMs = performance.now() - start;
          performance.mark(label + '/first-paint');
        }
        animations = root.getAnimations({ subtree: true }).filter(animation =>
          Number.isFinite(animation.effect?.getComputedTiming().endTime)
          && animation.timeline === document.timeline
          && (animation.playState === 'running' || animation.pending)
          && (!(animation.effect instanceof KeyframeEffect) || animation.effect.target?.checkVisibility({ contentVisibilityAuto: true }) !== false));
        const { x, y, width, height } = root.getBoundingClientRect();
        const nextBounds = [x, y, width, height].join(',');
        quietFrames = changed || bounds !== nextBounds || animations.length > 0 || document.fonts.status !== 'loaded' ? 0 : quietFrames + 1;
        bounds = nextBounds;
        changed = false;
        if (quietFrames === 3) {
          performance.mark(label + '/stable');
          return { paintMs, stableMs: performance.now() - start };
        }
      }
      const pending = animations.map(animation => animation instanceof CSSAnimation ? animation.animationName
        : animation instanceof CSSTransition ? animation.transitionProperty : 'Web Animation');
      throw new Error('View did not become stable: ' + label
        + ` (painted=${paintMs !== undefined}, fonts=${document.fonts.status}, animations=${pending.join(',')})`);
    } finally {
      observer.disconnect();
    }
  }

  async function frames(ms: number, label: string): Promise<FrameSample> {
    const tasks: PerformanceEntry[] = [];
    const long: PerformanceEntry[] = [];
    const taskObserver = new PerformanceObserver(list => tasks.push(...list.getEntries()));
    const frameObserver = new PerformanceObserver(list => long.push(...list.getEntries()));
    if (supported.includes('longtask')) taskObserver.observe({ type: 'longtask' });
    if (supported.includes('long-animation-frame')) frameObserver.observe({ type: 'long-animation-frame' });
    const start = performance.now();
    performance.mark(label + '/begin');
    const stamps: number[] = [];
    const end = await new Promise<number>(done => {
      const frame = (time: number) => {
        stamps.push(time);
        if (time - start < ms) requestAnimationFrame(frame);
        else done(time);
      };
      requestAnimationFrame(frame);
    });
    await afterPaint();
    tasks.push(...taskObserver.takeRecords());
    long.push(...frameObserver.takeRecords());
    taskObserver.disconnect();
    frameObserver.disconnect();
    performance.mark(label + '/end');
    const within = (entry: PerformanceEntry) => entry.startTime >= start && entry.startTime < end;
    return {
      gaps: stamps.slice(1).map((stamp, index) => stamp - stamps[index]!),
      longTasks: tasks.filter(within).map(entry => ({ atMs: entry.startTime - start, duration: entry.duration })),
      longFrames: (long.filter(within) as AnimationFrame[]).map(entry => ({
        atMs: entry.startTime - start, duration: entry.duration, blockingDuration: entry.blockingDuration,
        scripts: entry.scripts.map(({ sourceURL, sourceFunctionName, sourceCharPosition, invoker, duration, forcedStyleAndLayoutDuration }) =>
          ({ sourceURL, sourceFunctionName, sourceCharPosition, invoker, duration, forcedStyleAndLayoutDuration })),
      })),
    };
  }

  const PLACEHOLDER = '[aria-busy=true][role=status], .skeleton, .skeletons, .cold-panel, .cold-overlay, .loading, [data-testid$=-loading], [data-testid$=-probing]';
  const seen = (element: Element) => element.checkVisibility({ contentVisibilityAuto: true, opacityProperty: true, visibilityProperty: true });
  const calls: Array<[string, number, number]> = [];
  // The fixture's client reports every question here (`ui-latency.ts`).
  const asked = (method: string) => {
    const call: [string, number, number] = [method, performance.now(), 0];
    calls.push(call);
    return () => { call[2] = performance.now(); };
  };

  type Shift = PerformanceEntry & { value: number; sources: Array<{ node: Node | null; previousRect: DOMRectReadOnly; currentRect: DOMRectReadOnly }> };
  const named = (node: Node | null): string => {
    const element = node instanceof Element ? node : node?.parentElement;
    if (!element) return 'gone';
    const holder = element.closest('[data-testid]');
    return `${holder?.getAttribute('data-testid') ?? ''}${holder === element ? '' : ` ${element.tagName.toLowerCase()}.${[...element.classList].slice(0, 2).join('.')}`}`;
  };
  const box = (rect: DOMRectReadOnly) => `${Math.round(rect.x)},${Math.round(rect.y)} ${Math.round(rect.width)}x${Math.round(rect.height)}`;

  let moveResult: Promise<MoveSample> | undefined;
  /** `type` is the event the gesture ends on: the count starts at its timestamp. */
  function armMove(type: string, ready: () => Element | null | undefined | false, picture: () => string): void {
    const tasks: PerformanceEntry[] = [], shifts: Shift[] = [];
    const taskObserver = new PerformanceObserver(list => tasks.push(...list.getEntries()));
    const shiftObserver = new PerformanceObserver(list => shifts.push(...list.getEntries() as Shift[]));
    taskObserver.observe({ type: 'longtask' });
    shiftObserver.observe({ type: 'layout-shift' });
    calls.length = 0;
    let begun: (time: number) => void;
    const start = new Promise<number>(resolve => { begun = resolve; });
    const listener = (event: Event) => { if (event.isTrusted || type === 'bench-run') begun(event.timeStamp); };
    addEventListener(type, listener, { capture: true, once: true });
    moveResult = start.then(from => walk(from, ready, picture)).then(sample => {
      tasks.push(...taskObserver.takeRecords());
      shifts.push(...shiftObserver.takeRecords() as Shift[]);
      taskObserver.disconnect();
      shiftObserver.disconnect();
      const { from, ...rest } = sample;
      const until = from + rest.whole, after = shifts.filter(entry => entry.startTime > from);
      return {
        ...rest,
        held: Math.max(0, ...tasks.filter(task => task.startTime + task.duration > from && task.startTime < until).map(task => task.duration)),
        shift: after.reduce((sum, entry) => sum + entry.value, 0),
        shifts: after.map((entry): MoveSample['shifts'][number] => [entry.startTime - from, entry.value, entry.sources.map(source => `${named(source.node)} ${box(source.previousRect)} > ${box(source.currentRect)}`)]),
      };
    });
    void moveResult.catch(() => undefined);
  }

  async function walk(from: number, ready: () => Element | null | undefined | false, picture: () => string) {
    let first: number | undefined, view: number | undefined, whole = 0, gap = 0, quiet = 0;
    let changed = false, moved = false, bounds = '', last = performance.now(), loadingSince: number | undefined, loading = 0;
    let root: Element | null = null;
    const pictures: MoveSample['pictures'] = [];
    const observer = new MutationObserver(records => {
      changed = true;
      moved ||= root !== null && records.some(record => root!.contains(record.target));
    });
    observer.observe(document.documentElement, { subtree: true, childList: true, characterData: true, attributes: true });
    try {
      for (;;) {
        await afterPaint();
        const now = performance.now();
        gap = Math.max(gap, now - last);
        last = now;
        if (changed) first ??= now - from;
        const shown = picture();
        if (pictures.at(-1)?.[0] !== shown) pictures.push([shown, now - from]);
        const waits = [...document.querySelectorAll(PLACEHOLDER)].some(seen);
        if (waits) loadingSince ??= now;
        else if (loadingSince !== undefined) {
          loading = Math.max(loading, now - loadingSince);
          loadingSince = undefined;
        }
        const next = ready() || null;
        if (next !== root) { root = next; moved = true; }
        if (root && seen(root)) {
          view ??= now - from;
          const { x, y, width, height } = root.getBoundingClientRect();
          const box = [x, y, width, height].join();
          const plays = root.getAnimations({ subtree: true }).some(animation => animation.playState === 'running'
            && Number.isFinite(animation.effect?.getComputedTiming().endTime) && animation.timeline === document.timeline);
          const answered = calls.every(call => call[1] < from - 500 || call[2] > 0);
          if (moved || plays || box !== bounds) whole = now - from;
          quiet = moved || plays || box !== bounds || !answered ? 0 : quiet + 1;
          bounds = box;
        } else quiet = 0;
        moved = false;
        if (quiet === 4) break;
        if (now - from > (view === undefined ? 4000 : 8000)) throw new Error(view === undefined ? 'What was asked for never came' : 'It never came to rest: '
          + calls.filter(call => call[2] === 0).map(call => call[0]).join() + root?.getAnimations({ subtree: true }).map(animation => (animation as CSSAnimation).animationName).join());
      }
    } finally { observer.disconnect(); }
    const focused = document.activeElement;
    return {
      from, first: first ?? view!, view: view!, whole: Math.max(whole, view!), gap, pictures,
      loading: loadingSince === undefined ? loading : Math.max(loading, last - loadingSince),
      asked: calls.map(([method, sent, answered]) => [method, sent - from, answered - from] as MoveSample['asked'][number]),
      focus: focused?.getAttribute('data-testid') ?? focused?.tagName.toLowerCase() ?? '',
    };
  }

  Object.assign(globalThis, { __latencyAsked: asked, __latency: {
    afterPaint, armClick, click: () => clickResult, armMove, move: () => moveResult, inputMs, frames,
    supported: { longTask: supported.includes('longtask'), longFrame: supported.includes('long-animation-frame') },
  } });
}
