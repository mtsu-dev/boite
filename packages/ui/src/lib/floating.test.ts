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
});
