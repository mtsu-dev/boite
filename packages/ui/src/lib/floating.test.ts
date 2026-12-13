import { afterEach, describe, expect, it, vi } from 'vitest';
import { floating } from './floating';
import { mobileOverlay } from './mobile-history';

vi.mock('./mobile-history', () => ({ mobileOverlay: vi.fn() }));

describe('floating', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    document.body.innerHTML = '';
  });

  it('ignores a scrolling menu and follows its moving anchor once per frame', async () => {
    const scroller = document.createElement('div');
    const anchor = document.createElement('button');
    const node = document.createElement('div');
    const list = document.createElement('div');
    node.append(list);
    scroller.append(anchor, node);
    document.body.append(scroller);
    const read = vi.spyOn(anchor, 'getBoundingClientRect');
    const handle = floating(node, { anchor: () => anchor });
    const frame = () => new Promise(resolve => requestAnimationFrame(resolve));
    try {
      read.mockClear();
      list.dispatchEvent(new Event('scroll'));
      await frame();
      expect(read).not.toHaveBeenCalled();
      scroller.dispatchEvent(new Event('scroll'));
      scroller.dispatchEvent(new Event('scroll'));
      await frame();
      expect(read).toHaveBeenCalledTimes(1);
    } finally { handle.destroy(); }
  });

  // A phone sheet once landed 28 px low under reduced motion: its padding came
  // in through a 0.01ms transition, the first measure read the desktop box, and
  // no observer fired when the padding alone grew.
  it('never animates its placement and re-places when the border box changes', () => {
    const boxes: (ResizeObserverOptions | undefined)[] = [];
    vi.stubGlobal('ResizeObserver', class {
      observe(_target: Element, options?: ResizeObserverOptions) { boxes.push(options); }
      unobserve() {}
      disconnect() {}
    });
    const anchor = document.createElement('button');
    const node = document.createElement('div');
    document.body.append(anchor, node);
    const handle = floating(node, { anchor: () => anchor });
    expect(node.style.transitionProperty).toBe('none');
    expect(boxes[0]).toEqual({ box: 'border-box' });
    handle.destroy();
  });

  // After a window resize the + menu stood 400 px over its button: the message box under it changed height, and
  // that moved the chip without resizing it.
  it('re-places a menu over the message box when the box changes size', () => {
    const watched: Element[] = [];
    vi.stubGlobal('ResizeObserver', class {
      observe(target: Element) { watched.push(target); }
      unobserve() {}
      disconnect() {}
    });
    const card = document.createElement('div');
    card.dataset.testid = 'composer';
    const anchor = card.appendChild(document.createElement('button'));
    const node = document.createElement('div');
    document.body.append(card, node);
    const handle = floating(node, { anchor: () => anchor, placement: 'top' });
    expect(watched).toContain(card);
    handle.destroy();
  });

  // The rail's machines card opens on its button: a control then arriving beside it in the sidebar's foot, which keeps
  // its size, slid the button left and left the card behind where the button had been.
  it('follows a trigger that a control arriving in its foot slides along', async () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }));
    const foot = document.createElement('div');
    const anchor = document.createElement('button');
    const node = document.createElement('div');
    foot.append(anchor);
    document.body.append(foot, node);
    let left = 212;
    anchor.getBoundingClientRect = () => new DOMRect(left, 700, 30, 30);
    const handle = floating(node, { anchor: () => anchor, layoutAnchor: () => foot, placement: 'top', align: 'start' });
    expect(node.style.left).toBe('212px');
    left = 178;
    foot.prepend(document.createElement('button'));
    await new Promise(resolve => setTimeout(resolve));
    expect(node.style.left).toBe('178px');
    handle.destroy();
  });

  // A phone picked the agent browser from the panel switcher's sheet, then pressed Back: the sheet, still playing its
  // exit, held the history entry, so that Back closed it again instead of the panel under it.
  it('gives Back to what lies under a phone sheet as soon as its exit starts', async () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width'), media: query, addEventListener() {}, removeEventListener() {} }));
    const releases = [vi.fn(), vi.fn()];
    vi.mocked(mobileOverlay).mockReset().mockReturnValueOnce(releases[0]!).mockReturnValueOnce(releases[1]!);
    const anchor = document.createElement('button');
    const node = document.createElement('div');
    document.body.append(anchor, node);
    const dismiss = vi.fn();
    const handle = floating(node, { anchor: () => anchor, dismiss });
    expect(mobileOverlay).toHaveBeenCalledTimes(1);
    const settle = () => new Promise(resolve => setTimeout(resolve));

    node.classList.add('closing');
    await settle();
    expect(releases[0]).toHaveBeenCalledTimes(1);
    // Opened again inside its exit, it takes an entry of its own again.
    node.classList.remove('closing');
    await settle();
    expect(mobileOverlay).toHaveBeenCalledTimes(2);
    handle.destroy();
    expect(releases[0]).toHaveBeenCalledTimes(1);
    expect(releases[1]).toHaveBeenCalledTimes(1);
  });

  // A phone sheet docks its whole border box to the bottom edge: a box measured without its padding
  // and hairline would stop that far short of it, and a fractional height must not be rounded.
  it('docks a sheet by its full fractional height, padding and border included in either box model', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width'), media: query, addEventListener() {}, removeEventListener() {} }));
    vi.stubGlobal('innerHeight', 900);
    vi.mocked(mobileOverlay).mockReset().mockReturnValue(() => {});
    const anchor = document.createElement('button');
    document.body.append(anchor);
    const tops = (['border-box', 'content-box'] as const).map((sizing) => {
      const node = document.createElement('div');
      node.style.cssText = `box-sizing: ${sizing}; height: ${sizing === 'border-box' ? 403.5 : 371.5}px; padding: 15px 0; border-top: 1px solid; border-bottom: 1px solid`;
      document.body.append(node);
      const handle = floating(node, { anchor: () => anchor });
      const top = node.style.top;
      handle.destroy();
      return top;
    });
    expect(tops).toEqual(['496.5px', '496.5px']);
  });

  // The + menu and the effort slider opened upward from their chip, over the text box above it, and hid the draft.
  it('opens a message box chip upward above the whole card, not over its text', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }));
    vi.stubGlobal('innerHeight', 900);
    const rect = (top: number, bottom: number) => ({ top, bottom, left: 480, right: 1280, width: 800, height: bottom - top, x: 480, y: top, toJSON() {} }) as DOMRect;
    const card = document.createElement('div');
    card.dataset.testid = 'composer';
    card.getBoundingClientRect = () => rect(700, 880);
    const chip = document.createElement('button');
    chip.getBoundingClientRect = () => rect(836, 864);
    card.append(chip);
    const node = document.createElement('div');
    node.style.cssText = 'box-sizing: border-box; height: 120px';
    document.body.append(card, node);
    const handle = floating(node, { anchor: () => chip, placement: 'top' });
    expect(node.style.top).toBe(`${700 - 6 - 120}px`);
    handle.destroy();
    // Outside the message box, a chip keeps its own edge.
    const loose = document.createElement('button');
    loose.getBoundingClientRect = () => rect(836, 864);
    document.body.append(loose);
    const other = floating(node, { anchor: () => loose, placement: 'top' });
    expect(node.style.top).toBe(`${836 - 6 - 120}px`);
    other.destroy();
  });

  // In a 560 px window the Context popover, held over a tall message box, got a 100 px sliver: Compact context
  // and the prompt cache only showed after scrolling inside it.
  it('opens from the chip itself when the room over the whole card is too short', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }));
    vi.stubGlobal('innerHeight', 560);
    const rect = (top: number, bottom: number) => ({ top, bottom, left: 480, right: 1280, width: 800, height: bottom - top, x: 480, y: top, toJSON() {} }) as DOMRect;
    const card = document.createElement('div');
    card.dataset.testid = 'composer';
    card.getBoundingClientRect = () => rect(210, 540);
    const chip = document.createElement('button');
    chip.getBoundingClientRect = () => rect(500, 528);
    card.append(chip);
    const node = document.createElement('div');
    node.style.cssText = 'box-sizing: border-box; height: 300px';
    Object.defineProperty(node, 'scrollHeight', { configurable: true, get: () => 300 });
    document.body.append(card, node);
    const handle = floating(node, { anchor: () => chip, placement: 'top', cap: Infinity });
    expect(node.style.maxHeight).toBe(`${500 - 6 - 12}px`);
    expect(node.style.top).toBe(`${500 - 6 - 300}px`);
    handle.destroy();
  });

  // The dictation panel opened under the composer and covered the terminal drawer's tabs, the drawer sitting in
  // the window's room below the composer's card. A floor keeps the room below inside that card.
  it('opens upward when the room below its floor is too short, though the window has room', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: false, media: query, addEventListener() {}, removeEventListener() {} }));
    vi.stubGlobal('innerHeight', 900);
    const rect = (top: number, bottom: number) => ({ top, bottom, left: 0, right: 400, width: 400, height: bottom - top, x: 0, y: top, toJSON() {} }) as DOMRect;
    const anchor = document.createElement('div');
    anchor.getBoundingClientRect = () => rect(450, 590);
    const card = document.createElement('div');
    card.getBoundingClientRect = () => rect(60, 600);
    document.body.append(card, anchor);
    const place = (floor?: () => HTMLElement | null) => {
      const node = document.createElement('div');
      node.style.cssText = 'box-sizing: border-box; height: 40px';
      Object.defineProperty(node, 'scrollHeight', { value: 40 });
      document.body.append(node);
      const handle = floating(node, { anchor: () => anchor, placement: 'bottom', sheet: false, ...(floor ? { floor } : {}) });
      const direction = node.dataset.direction;
      handle.destroy();
      return direction;
    };
    expect(place()).toBe('down');
    expect(place(() => card)).toBe('up');
  });

  // A wheel or a swipe over an open phone sheet scrolled the page behind it.
  it('keeps the page under a phone sheet from scrolling, and lets the sheet scroll its own rows', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width'), media: query, addEventListener() {}, removeEventListener() {} }));
    vi.mocked(mobileOverlay).mockReset().mockReturnValue(() => {});
    const anchor = document.createElement('button');
    const node = document.createElement('div');
    node.style.overflowY = 'auto';
    const row = document.createElement('button');
    node.append(row);
    document.body.append(anchor, node);
    const handle = floating(node, { anchor: () => anchor, dismiss: vi.fn() });
    const scrim = document.querySelector<HTMLElement>('.mobile-sheet-backdrop')!;
    const wheel = (target: Element, deltaY: number) => !target.dispatchEvent(new WheelEvent('wheel', { deltaY, bubbles: true, cancelable: true }));
    const swipe = (target: Element, from: number, to: number) => {
      const touch = (clientY: number) => ({ clientY } as Touch);
      target.dispatchEvent(Object.assign(new Event('touchstart', { bubbles: true }), { touches: [touch(from)] }));
      return !target.dispatchEvent(Object.assign(new Event('touchmove', { bubbles: true, cancelable: true }), { touches: [touch(to)] }));
    };

    // The scrim and a sheet whose rows all show take nothing: the page behind does not move.
    expect(wheel(scrim, 40)).toBe(true);
    expect(wheel(row, 40)).toBe(true);
    expect(swipe(scrim, 300, 200)).toBe(true);
    expect(swipe(row, 300, 200)).toBe(true);
    // A sheet taller than the screen scrolls its rows, and stops at its ends.
    Object.defineProperty(node, 'scrollHeight', { configurable: true, value: 900 });
    Object.defineProperty(node, 'clientHeight', { configurable: true, value: 400 });
    expect(wheel(row, 40)).toBe(false);
    expect(swipe(row, 300, 200)).toBe(false);
    expect(wheel(row, -40)).toBe(true);
    node.scrollTop = 500;
    expect(wheel(row, 40)).toBe(true);
    expect(wheel(row, -40)).toBe(false);
    handle.destroy();
    // Back on a desktop, or gone, the page scrolls again.
    expect(wheel(row, 40)).toBe(false);
  });

  // The phone sheet drew a grabber that did nothing: only a press on the scrim closed it.
  it('closes a phone sheet pulled down by its grabber, and lets a short pull or a pull lower in the sheet go back', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width'), media: query, addEventListener() {}, removeEventListener() {} }));
    vi.mocked(mobileOverlay).mockReset().mockReturnValue(() => {});
    const anchor = document.createElement('button');
    const node = document.createElement('div');
    document.body.append(anchor, node);
    const dismiss = vi.fn();
    const handle = floating(node, { anchor: () => anchor, dismiss });
    const press = (type: string, clientY: number) => node.dispatchEvent(new PointerEvent(type, { pointerId: 1, button: 0, clientY, bubbles: true }));

    // A short pull follows the finger, then goes back.
    press('pointerdown', 10); press('pointermove', 40);
    expect(node.style.translate).toBe('0px 30px');
    press('pointerup', 40);
    expect([node.style.translate, dismiss.mock.calls.length]).toEqual(['', 0]);
    // Below the grabber's band the sheet's rows keep the finger: no pull.
    press('pointerdown', 200); press('pointermove', 400); press('pointerup', 400);
    expect([node.style.translate, dismiss.mock.calls.length]).toEqual(['', 0]);
    // Pulled past the mark, it closes.
    press('pointerdown', 10); press('pointermove', 120); press('pointerup', 120);
    expect(dismiss).toHaveBeenCalledTimes(1);
    handle.destroy();
    expect(node.style.translate).toBe('');
    // Back on a desktop, or gone, the grabber takes nothing.
    press('pointerdown', 10); press('pointermove', 120); press('pointerup', 120);
    expect(dismiss).toHaveBeenCalledTimes(1);
  });
  // Tapping above a project's sheet closed it and opened the conversation under the finger: the menu closed on the
  // press, the scrim left with it, and the click that ended the tap reached the row.
  it('keeps the click of a press on the scrim from reaching what lies under it', () => {
    vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} });
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('max-width'), media: query, addEventListener() {}, removeEventListener() {} }));
    vi.mocked(mobileOverlay).mockReset().mockReturnValue(() => {});
    const row = document.createElement('button');
    const node = document.createElement('div');
    document.body.append(row, node);
    const opened = vi.fn();
    row.addEventListener('click', opened);
    // As Menu does: any press outside the sheet closes it.
    let handle: { destroy(): void } | null = null;
    const outside = () => { handle?.destroy(); handle = null; };
    window.addEventListener('pointerdown', outside);
    try {
      const dismiss = vi.fn();
      handle = floating(node, { anchor: () => row, dismiss });
      const scrim = document.querySelector<HTMLElement>('.mobile-sheet-backdrop')!;
      scrim.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      expect(document.querySelector('.mobile-sheet-backdrop')).toBeNull();
      // The press ends over the row the scrim covered.
      row.click();
      expect(opened).not.toHaveBeenCalled();
      // The next tap on the row is the user's own.
      row.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      row.click();
      expect(opened).toHaveBeenCalledTimes(1);
      // A sheet still open closes on its scrim's click.
      handle = floating(node, { anchor: () => row, dismiss });
      window.removeEventListener('pointerdown', outside);
      const again = document.querySelector<HTMLElement>('.mobile-sheet-backdrop')!;
      again.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      again.click();
      expect(dismiss).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener('pointerdown', outside);
      (handle as { destroy(): void } | null)?.destroy();
    }
  });
});

