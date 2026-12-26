import { seedDesigns } from '../../lib/fake-client/design';
import { buildFrameSrcdoc, frameHasScripts, restoreDesignAssets } from '../../lib/design/frame-doc';
import { DesignEditQueue, designPinsToReferences } from '../../lib/design/io';
import { setExperiment } from '../../lib/experiments';
import { DESIGN_PIN_REFERENCES_PER_TURN, previewReferencesError } from '@boite/contracts';
import { expect, test, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { FakeClient } from '../../lib/fake-client';
import { RightPanelStore } from '../../lib/right-panel.svelte';
import { Store } from '../../lib/store.svelte';
import { localeSetting, setLocaleSetting } from '../../lib/i18n.svelte';
import { Camera } from '../../lib/design/camera.svelte';
import DesignMinimap from './DesignMinimap.svelte';
import DesignImportDialog from './DesignImportDialog.svelte';
import DesignSurface from './DesignSurface.svelte';

async function setup(width = 1200) {
  setExperiment('design', true);
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  await store.open('t-trace');
  const panelStore = new RightPanelStore();
  const panel = panelStore.for('t-trace');
  const surface = panel.openDesign()!;

  const prevInnerWidth = window.innerWidth;
  Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: width });

  // Provide predictable container width to ResizeObserver in jsdom
  let resizeCanvas = () => {};
  const OriginalRO = globalThis.ResizeObserver;
  globalThis.ResizeObserver = class MockRO {
    private cb: ResizeObserverCallback;
    constructor(cb: ResizeObserverCallback) {
      this.cb = cb;
    }
    observe(target: Element) {
      if (target.matches('[data-testid=design-canvas]')) {
        resizeCanvas = () => {
          target.getBoundingClientRect = () => new DOMRect(0, 0, 1030, 670);
          this.cb([], this as unknown as ResizeObserver);
        };
      }
      this.cb(
        [{ target, contentRect: { width, height: 760 } as DOMRectReadOnly } as ResizeObserverEntry],
        this as unknown as ResizeObserver,
      );
    }
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;

  const component = mount(DesignSurface, { target: document.body, props: { store, surface, panel } });
  flushSync();
  return {
    client,
    store,
    panel,
    surface,
    component,
    resizeCanvas: () => resizeCanvas(),
    async cleanup() {
      await unmount(component);
      store.detach();
      client.close();
      localStorage.clear();
      globalThis.ResizeObserver = OriginalRO;
      Object.defineProperty(window, 'innerWidth', { configurable: true, writable: true, value: prevInnerWidth });
      document.body.innerHTML = '';
    },
  };
}

test('desktop canvas loads seeded design with sandboxed iframes, minimap, tweaks and sends pins to composer', async () => {
  const ctx = await setup(1200);
  try {
    await vi.waitFor(() => {
      expect(document.querySelectorAll('[data-testid=design-artboard]')).toHaveLength(2);
    });
    expect(document.querySelector('[data-testid=design-canvas]')).not.toBeNull();
    expect(document.querySelector('[data-testid=design-carousel]')).toBeNull();
    expect(document.querySelector('[data-testid=design-minimap]')).not.toBeNull();

    // Every artboard iframe is strictly sandbox="allow-scripts" (no allow-same-origin)
    const iframes = [...document.querySelectorAll<HTMLIFrameElement>('[data-testid=design-artboard] iframe')];
    expect(iframes).toHaveLength(2);
    for (const iframe of iframes) {
      expect(iframe.getAttribute('sandbox')).toBe('allow-scripts');
      expect(iframe.getAttribute('srcdoc')).toContain('boite-design-bridge');
    }

    // Switch to Pins tab and send open pins to the thread composer
    const tabs = [...document.querySelectorAll<HTMLButtonElement>('[data-testid=design-inspector] [role=tab]')];
    const pinsTab = tabs.find((t) => /pin/i.test(t.textContent ?? ''));
    expect(pinsTab).toBeDefined();
    pinsTab!.click();
    flushSync();

    const sendBtn = document.querySelector<HTMLButtonElement>('[data-testid=design-send-pins]');
    expect(sendBtn).not.toBeNull();
    sendBtn!.click();
    sendBtn!.click();
    flushSync();

    const composerState = ctx.store.composerStates['t-trace'];
    expect(composerState?.text ?? '').toBe('');
    const pins = composerState?.previewReferences ?? [];
    expect(pins.length).toBeGreaterThanOrEqual(1);
    expect(pins.every((p) => p.design?.slug === 'onboarding-flow' && typeof p.design?.pinId === 'string')).toBe(true);
    // Clicking send-pins twice deduplicates by slug/pinId instead of duplicating entries
    expect(new Set(pins.map((p) => p.id)).size).toBe(pins.length);

    // Text undo must neither resurrect a removed card nor discard a newly attached one.
    ctx.store.editComposerText('t-trace', 'review');
    ctx.store.removePreviewReference('t-trace', pins[0]!.id);
    ctx.store.editComposerText('t-trace', '', true);
    expect(composerState?.previewReferences).toEqual(pins.slice(1));
    sendBtn!.click();
    const refreshed = composerState!.previewReferences!;
    ctx.store.editComposerText('t-trace', 'review', true);
    expect(composerState?.previewReferences).toEqual(refreshed);

    // A full message must explain why another design's pins were not attached.
    ctx.store.removePreviewReference('t-trace', refreshed[0]!.id);
    const other = seedDesigns().get('onboarding-flow')!.document;
    other.slug = 'other';
    other.annotations = Array.from({ length: DESIGN_PIN_REFERENCES_PER_TURN }, (_, i) => ({ ...other.annotations[0]!, id: 'pin_' + i }));
    ctx.store.attachDesignPins('t-trace', other.slug, designPinsToReferences(other));
    sendBtn!.click();
    flushSync();
    expect(document.querySelector('[role=status].toast')?.textContent).toContain('0 of 1');
    expect(composerState?.previewReferences?.every(ref => ref.design?.slug === 'other')).toBe(true);
  } finally {
    await ctx.cleanup();
  }
});

test('narrow phone width automatically switches to artboard carousel', async () => {
  const ctx = await setup(390);
  try {
    await vi.waitFor(() => {
      expect(document.querySelector('[data-testid=design-carousel]')).not.toBeNull();
    });
    expect(document.querySelector('[data-testid=design-canvas]')).toBeNull();
    expect(document.querySelector('[data-testid=design-minimap]')).toBeNull();
  } finally {
    await ctx.cleanup();
  }
});

test('picked postMessage requires matching nonce AND iframe source window', async () => {
  const ctx = await setup(1200);
  try {
    await vi.waitFor(() => {
      expect(document.querySelectorAll('[data-testid=design-artboard] iframe')).toHaveLength(2);
    });
    const iframe = document.querySelector<HTMLIFrameElement>('[data-testid=design-artboard] iframe')!;
    const srcdoc = iframe.getAttribute('srcdoc') ?? '';
    const match = /"nonce":"([^"]+)"/.exec(srcdoc);
    expect(match?.[1]).toBeTruthy();
    const nonce = match![1]!;

    // Wrong nonce must be ignored
    window.dispatchEvent(new MessageEvent('message', {
      source: iframe.contentWindow,
      data: {
        channel: 'boite-design-bridge',
        nonce: 'wrong-nonce',
        frameId: 'desktop',
        type: 'picked',
        selector: 'h1',
        text: 'Ignored',
        bounds: { x: 0, y: 0, width: 100, height: 30 },
      },
    }));
    flushSync();
    expect(ctx.store.composerStates['t-trace']?.previewReferences ?? []).toHaveLength(0);

    // Matching nonce from spoofed/null source must also be ignored
    window.dispatchEvent(new MessageEvent('message', {
      source: null,
      data: {
        channel: 'boite-design-bridge',
        nonce,
        frameId: 'desktop',
        type: 'picked',
        selector: 'h1',
        text: 'Spoofed',
        bounds: { x: 0, y: 0, width: 100, height: 30 },
      },
    }));
    flushSync();
    expect(ctx.store.composerStates['t-trace']?.previewReferences ?? []).toHaveLength(0);

    // Valid nonce from the matching iframe contentWindow attaches reference
    window.dispatchEvent(new MessageEvent('message', {
      source: iframe.contentWindow,
      data: {
        channel: 'boite-design-bridge',
        nonce,
        frameId: 'desktop',
        type: 'picked',
        selector: 'button.cta',
        text: 'Get started',
        bounds: { x: 10, y: 20, width: 140, height: 42 },
      },
    }));
    flushSync();
    const refs = ctx.store.composerStates['t-trace']?.previewReferences ?? [];
    expect(refs).toHaveLength(1);
    expect(refs[0]?.design).toEqual({ slug: 'onboarding-flow', frameId: 'desktop' });
    expect(refs[0]?.selector).toBe('button.cta');
  } finally {
    await ctx.cleanup();
  }
});

test('tweak drag updates live without reloading srcdoc and commit persists cleanly without DataCloneError', async () => {
  const ctx = await setup(1200);
  try {
    await vi.waitFor(() => {
      expect(document.querySelectorAll('[data-testid=design-artboard] iframe')).toHaveLength(2);
    });
    const iframe = document.querySelector<HTMLIFrameElement>('[data-testid=design-artboard] iframe')!;
    const beforeSrcdoc = iframe.getAttribute('srcdoc');
    const slider = document.querySelector<HTMLInputElement>('[data-testid=design-inspector] input[type=range]');
    expect(slider).not.toBeNull();

    // Dragging (input) must NOT rewrite srcdoc
    slider!.value = '20';
    slider!.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();
    expect(iframe.getAttribute('srcdoc')).toBe(beforeSrcdoc);

    // Committing (change) persists cleanly without DataCloneError or reloading srcdoc
    slider!.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(async () => {
      const bundle = await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' });
      expect(bundle.document.tweaks.some((t) => t.value === '20px')).toBe(true);
    });
    for (const value of ['21', '22']) {
      slider!.value = value;
      slider!.dispatchEvent(new Event('change', { bubbles: true }));
    }
    await vi.waitFor(async () => {
      const result = await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' });
      expect(result.document.tweaks.some(t => t.value === '22px')).toBe(true);
    });
    expect(iframe.getAttribute('srcdoc')).toBe(beforeSrcdoc);
    expect(document.querySelector('.toast.error')).toBeNull();
  } finally {
    await ctx.cleanup();
  }
});

test('a slow save keeps the next edit and still observes a peer update immediately afterward', async () => {
  const ctx = await setup();
  const target = { threadId: 't-trace', slug: 'onboarding-flow' };
  const now = Date.now;
  const clock = vi.spyOn(Date, 'now');
  try {
    await vi.waitFor(() => expect(document.querySelector('.range-row input')).not.toBeNull());
    const slider = document.querySelector<HTMLInputElement>('.range-row input')!;
    const change = (value: string) => {
      slider.value = value;
      slider.dispatchEvent(new Event('change', { bubbles: true }));
    };
    change('17');
    await Promise.resolve(); // The first save has dispatched and is awaiting the response.
    change('24');
    clock.mockImplementation(() => now() + 2000);
    await vi.waitFor(async () => {
      const current = await ctx.client.call('design.get', target);
      expect(current.document.tweaks.find(t => t.kind === 'range')?.value).toBe('24px');
    });
    const { document: saved } = await ctx.client.call('design.get', target);
    await ctx.client.call('design.save', { ...target, document: { ...saved, tweaks: [] } });
    await vi.waitFor(() => expect(document.querySelector('.range-row')).toBeNull());
  } finally { clock.mockRestore(); await ctx.cleanup(); }
});

test('a late save failure and its queued edit stay off the next design', async () => {
  const ctx = await setup();
  try {
    await vi.waitFor(() => expect(document.querySelector('.range-row input')).not.toBeNull());
    const slider = document.querySelector<HTMLInputElement>('.range-row input')!;
    let fail!: (cause: Error) => void;
    const save = new Promise<never>((_, reject) => { fail = reject; });
    const calls = vi.spyOn(ctx.client, 'call').mockReturnValueOnce(save);
    for (const value of ['17', '24']) {
      slider.value = value;
      slider.dispatchEvent(new Event('change', { bubbles: true }));
    }
    await vi.waitFor(() => expect(calls).toHaveBeenCalledWith('design.save', expect.anything()));
    document.querySelector<HTMLButtonElement>('[data-testid=design-new-btn]')!.click();
    flushSync();
    const title = document.querySelector<HTMLInputElement>('form.bar input[type=text]')!;
    title.value = 'Checkout';
    title.dispatchEvent(new Event('input', { bubbles: true }));
    title.form!.requestSubmit();
    await vi.waitFor(() => expect(document.querySelector('.design-name')?.textContent).toBe('Checkout'));
    fail(new Error('Previous design failed'));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(document.querySelector('[role=alert]')).toBeNull();
    expect(calls.mock.calls.filter(([method]) => method === 'design.save')).toHaveLength(1);
    calls.mockRejectedValueOnce(new Error('Current design failed'));
    document.querySelector<HTMLInputElement>('.range-row input')!.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() => expect(document.querySelector('[role=alert]')?.textContent).toContain('Current design failed'));
  } finally { await ctx.cleanup(); }
});

test.each([false, true])('a save lost to removal names the missing design (fallback: %s)', async fallback => {
  const ctx = await setup();
  try {
    await vi.waitFor(() => expect(document.querySelector('.range-row input')).not.toBeNull());
    const threadId = 't-trace';
    if (fallback) await ctx.client.call('design.create', { threadId, title: 'Checkout' });
    const call = ctx.client.call.bind(ctx.client);
    vi.spyOn(ctx.client, 'call').mockImplementationOnce(async () => {
      await call('design.delete', { threadId, slug: 'onboarding-flow' });
      throw new Error('Design not found');
    });
    document.querySelector<HTMLInputElement>('.range-row input')!.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() => {
      if (fallback) expect(document.querySelector('.design-name')?.textContent).toBe('Checkout');
      else expect(document.querySelector('[data-testid=design-empty]')).not.toBeNull();
    });
    expect(ctx.store.error).toContain('Onboarding Flow');
    expect(document.querySelector('.design-root [role=alert]')).toBeNull();
  } finally { await ctx.cleanup(); }
});

test('extraction announces the exact saved revision even when the clock stands still', async () => {
  const ctx = await setup();
  const target = { threadId: 't-trace', slug: 'onboarding-flow' };
  let at: number | undefined;
  const off = ctx.client.on('design.updated', ev => { at = ev.at; });
  try {
    await ctx.client.call('design.extractSystem', target);
    await ctx.client.call('design.extractSystem', target);
    const saved = await ctx.client.call('design.get', target);
    expect(at).toBe(saved.document.updatedAt);
  } finally { off(); await ctx.cleanup(); }
});

test('a toggle authored as true switches off on the first click', async () => {
  const ctx = await setup();
  const target = { threadId: 't-trace', slug: 'onboarding-flow' };
  try {
    const { document: doc } = await ctx.client.call('design.get', target);
    doc.tweaks = [{ id: 'visible', label: 'Visible', kind: 'toggle', value: 'true', variable: '--visible' }];
    await ctx.client.call('design.save', { ...target, document: doc });
    await vi.waitFor(() => expect(document.querySelector('.choice.active')).not.toBeNull());
    document.querySelector<HTMLButtonElement>('.choice.active')!.click();
    await vi.waitFor(async () => {
      const saved = await ctx.client.call('design.get', target);
      expect(saved.document.tweaks[0]?.value).toBe('0');
    });
    expect(document.querySelector('.choice.active')).toBeNull();
  } finally { await ctx.cleanup(); }
});

test.each([
  ['rgba(0, 0, 0, 0)', null],
  ['rgba(0, 0, 0, 0.5)', null],
  ['rgb(20, 20, 20)', 'Faible'],
  ['rgba(255, 255, 255, 1)', 'AA'],
])('the French inspector only rates opaque backgrounds (%s)', async (backgroundColor, rating) => {
  const ctx = await setup();
  const locale = localeSetting();
  try {
    await setLocaleSetting('fr');
    await vi.waitFor(() => expect(document.querySelector('.ab-stage iframe')).not.toBeNull());
    const iframe = document.querySelector<HTMLIFrameElement>('.ab-stage iframe')!;
    const nonce = /"nonce":"([^"]+)"/.exec(iframe.srcdoc)![1]!;
    window.dispatchEvent(new MessageEvent('message', {
      source: iframe.contentWindow, data: {
        channel: 'boite-design-bridge', nonce, frameId: 'desktop', type: 'selected', selector: 'h1',
        styles: { color: 'rgb(25, 25, 25)', backgroundColor }, bounds: { x: 0, y: 0, width: 10, height: 10 },
      },
    }));
    flushSync();
    expect(document.querySelector('.el-sel')?.textContent).toBe('h1');
    const pill = document.querySelector('.contrast-pill');
    if (rating) expect(pill?.textContent).toContain(rating);
    else {
      expect(pill).toBeNull();
      expect(document.querySelector<HTMLElement>('.two-col label:last-child .swatch')?.style.backgroundColor).toBe(backgroundColor);
    }
  } finally { await setLocaleSetting(locale); await ctx.cleanup(); }
});

test('live iframe edit persists without reload, then undo and redo restore the saved HTML', async () => {
  const ctx = await setup(1200);
  try {
    await vi.waitFor(() => {
      expect(document.querySelectorAll('[data-testid=design-artboard] iframe')).toHaveLength(2);
    });
    const iframe = document.querySelector<HTMLIFrameElement>('[data-testid=design-artboard] iframe')!;
    const beforeSrcdoc = iframe.getAttribute('srcdoc') ?? '';
    const nonce = /"nonce":"([^"]+)"/.exec(beforeSrcdoc)![1]!;

    // Live edit emitted by bridge persists via RPC without rewriting srcdoc
    const editedHtml = '<!doctype html><html><body><h1>Edited Live</h1></body></html>';
    const edit = () => window.dispatchEvent(new MessageEvent('message', {
      source: iframe.contentWindow,
      data: {
        channel: 'boite-design-bridge',
        nonce,
        frameId: 'desktop',
        type: 'edited',
        html: editedHtml,
      },
    }));
    edit();
    await new Promise(resolve => setTimeout(resolve, 10));
    expect((await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' })).frames.desktop).not.toBe(editedHtml);
    document.querySelector<HTMLButtonElement>('[data-testid=design-tool-edit]')!.click();
    flushSync();
    edit();
    await vi.waitFor(async () => {
      const bundle = await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' });
      expect(bundle.frames.desktop).toBe(editedHtml);
    });
    expect(iframe.getAttribute('srcdoc')).toBe(beforeSrcdoc);

    // Undo (Ctrl+Z) restores the previous HTML in both persistence and iframe srcdoc
    // Under Settings, which a narrow window opens over the design, the same key is not for it.
    ctx.store.page = 'settings';
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 10));
    expect((await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' })).frames.desktop).toBe(editedHtml);
    ctx.store.page = 'chat';

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true }));
    await vi.waitFor(async () => {
      const bundle = await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' });
      expect(bundle.frames.desktop).not.toBe(editedHtml);
    });
    expect(iframe.getAttribute('srcdoc')).not.toContain('Edited Live');

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, shiftKey: true, bubbles: true }));
    await vi.waitFor(async () => {
      const bundle = await ctx.client.call('design.get', { threadId: 't-trace', slug: 'onboarding-flow' });
      expect(bundle.frames.desktop).toBe(editedHtml);
      expect(iframe.getAttribute('srcdoc')).toContain('Edited Live');
    });
  } finally {
    await ctx.cleanup();
  }
});

test('narrow phone width opens inspector as an overlay sheet with close control', async () => {
  const ctx = await setup(390);
  try {
    await vi.waitFor(() => {
      expect(document.querySelector('[data-testid=design-carousel]')).not.toBeNull();
    });
    // Inspector starts closed on narrow screens
    expect(document.querySelector('[data-testid=design-inspector]')).toBeNull();

    // Open inspector via toolbar button
    const toggle = document.querySelector<HTMLButtonElement>('[data-testid=design-inspector-toggle]');
    expect(toggle).not.toBeNull();
    toggle!.click();
    flushSync();

    const inspector = document.querySelector('[data-testid=design-inspector]');
    expect(inspector).not.toBeNull();
    expect(inspector!.classList.contains('overlay')).toBe(true);

    const closeBtn = inspector!.querySelector<HTMLButtonElement>('[data-testid=design-inspector-close]');
    expect(closeBtn).not.toBeNull();
    closeBtn!.click();
    flushSync();
    expect(document.querySelector('[data-testid=design-inspector]')).toBeNull();
  } finally {
    await ctx.cleanup();
  }
});

test('a press released outside the shield cannot turn a hover into a drag', async () => {
  const ctx = await setup();
  try {
    await vi.waitFor(() => expect(document.querySelector('.shield')).not.toBeNull());
    const viewport = document.querySelector<HTMLElement>('[data-testid=design-canvas]')!;
    viewport.setPointerCapture = vi.fn();
    const shield = document.querySelector('.shield')!;
    shield.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerId: 1, buttons: 1 }));
    shield.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerId: 1, buttons: 0, clientX: 20 }));
    expect(viewport.setPointerCapture).not.toHaveBeenCalled();
  } finally { await ctx.cleanup(); }
});

test('removing the targeted frame closes its unfinished pin', async () => {
  const ctx = await setup();
  try {
    await vi.waitFor(() => expect(document.querySelector('.shield')).not.toBeNull());
    document.querySelector<HTMLButtonElement>('[data-testid=design-tool-pin]')!.click();
    flushSync();
    document.querySelector('.shield')!.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    flushSync();
    expect(document.querySelector('[data-testid=design-pin-form]')).not.toBeNull();
    document.querySelector<HTMLButtonElement>('.ab-actions .danger')!.click();
    await vi.waitFor(() => expect(document.querySelectorAll('.ab-title')).toHaveLength(1));
    expect(document.querySelector('[data-testid=design-pin-form]')).toBeNull();
  } finally { await ctx.cleanup(); }
});

test('duplicating an artboard uses the current locale in the saved title', async () => {
  const ctx = await setup();
  const locale = localeSetting();
  try {
    await setLocaleSetting('fr');
    await vi.waitFor(() => expect(document.querySelector('.ab-title')).not.toBeNull());
    const name = document.querySelector('.ab-title')!.textContent;
    document.querySelector<HTMLButtonElement>('.ab-actions [title="Dupliquer l\'écran"]')!.click();
    await vi.waitFor(() => expect(document.querySelectorAll('.ab-title')).toHaveLength(3));
    expect(document.querySelectorAll('.ab-title')[2]!.textContent).toBe(name + ' copie');
  } finally { await setLocaleSetting(locale); await ctx.cleanup(); }
});

test.each(['zoom', 'minimap'])('resizing after a %s gesture does not auto-fit', async action => {
  const ctx = await setup();
  const fit = vi.spyOn(Camera.prototype, 'frame');
  try {
    await vi.waitFor(() => expect(fit).toHaveBeenCalled());
    fit.mockClear();
    if (action === 'zoom') {
      document.querySelector<HTMLButtonElement>('.zoom-bar .zpct + button')!.click();
    } else {
      const map = document.querySelector<SVGSVGElement>('[data-testid=design-minimap] svg')!;
      map.setPointerCapture = vi.fn();
      map.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerId: 1 }));
    }
    ctx.resizeCanvas();
    expect(fit).not.toHaveBeenCalled();
  } finally { fit.mockRestore(); await ctx.cleanup(); }
});

test('a zoom interrupting a pending pan does not swallow the next pan', () => {
  vi.useFakeTimers();
  const cam = new Camera();
  try {
    cam.panTo({ ...cam.view, x: 80 });
    cam.zoomAt(50, 50, 1.5);
    vi.advanceTimersByTime(900);
    expect(cam.view.k).toBeCloseTo(1.125);
    cam.panTo({ ...cam.view, x: 180 });
    vi.advanceTimersByTime(32);
    expect(cam.view.x).toBe(180);
  } finally {
    cam.destroy();
    vi.useRealTimers();
  }
});

test.each(['pointercancel', 'lostpointercapture'])('minimap releases the camera on %s', async (event) => {
  vi.useFakeTimers();
  const cam = new Camera();
  const map = mount(DesignMinimap, {
    target: document.body,
    props: { frames: [], annotations: [], selectedFrameId: null, cam, onfit() {} },
  });
  try {
    await tick(); // Svelte attaches pointercancel in a microtask.
    const svg = document.querySelector<SVGSVGElement>('[data-testid=design-minimap] svg')!;
    svg.setPointerCapture = vi.fn();
    svg.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerId: 1 }));
    expect(cam.busy).toBe(true);
    svg.dispatchEvent(new PointerEvent(event, { bubbles: true, pointerId: 1 }));
    vi.advanceTimersByTime(250);
    expect(cam.busy).toBe(false);
  } finally {
    await unmount(map);
    cam.destroy();
    vi.useRealTimers();
  }
});

test('import cannot be dismissed or submitted twice during file reading or the request', async () => {
  const close = vi.fn();
  const onimport = vi.fn();
  let finish!: (html: string) => void;
  const text = vi.fn(() => new Promise<string>(resolve => { finish = resolve; }));
  const props = { onclose: close, onimport };
  const dialog = mount(DesignImportDialog, { target: document.body, props });
  function tryClosing() {
    const modal = document.querySelector<HTMLElement>('[data-testid=design-import-dialog]')!;
    modal.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    modal.parentElement!.click();
    modal.querySelector<HTMLButtonElement>('.close-btn')!.click();
    modal.querySelector<HTMLButtonElement>('.ghost')!.click();
    expect(close).not.toHaveBeenCalled();
  }
  try {
    const input = document.querySelector<HTMLInputElement>('.dropzone input')!;
    Object.defineProperty(input, 'files', { value: [{ name: 'home.html', size: 12, text }] });
    input.dispatchEvent(new Event('change', { bubbles: true }));
    flushSync();
    const submit = document.querySelector<HTMLButtonElement>('[data-testid=design-import-submit]')!;
    submit.click();
    flushSync();
    tryClosing();
    submit.click();
    expect(text).toHaveBeenCalledTimes(1);
    finish('<h1>Home</h1>');
    await vi.waitFor(() => expect(onimport).toHaveBeenCalledTimes(1));
  } finally {
    await unmount(dialog);
  }
  const busy = mount(DesignImportDialog, { target: document.body, props: { ...props, busy: true } });
  try { tryClosing(); } finally { await unmount(busy); }
});

test('import dialog imports pasted HTML into a new design', async () => {
  const ctx = await setup(1200);
  try {
    await vi.waitFor(() => {
      expect(document.querySelector('[data-testid=design-import-btn]')).not.toBeNull();
    });
    document.querySelector<HTMLButtonElement>('[data-testid=design-import-btn]')!.click();
    flushSync();
    const dialog = document.querySelector('[data-testid=design-import-dialog]');
    expect(dialog).not.toBeNull();

    // Switch to HTML tab (3rd tab) inside import dialog
    const modeBtns = [...dialog!.querySelectorAll<HTMLButtonElement>('.tab-bar [role=tab]')];
    expect(modeBtns).toHaveLength(3);
    modeBtns[2]!.click();
    flushSync();

    const textarea = dialog!.querySelector<HTMLTextAreaElement>('textarea');
    expect(textarea).not.toBeNull();
    textarea!.value = '<main><h1>Imported Hero</h1></main>';
    textarea!.dispatchEvent(new Event('input', { bubbles: true }));
    flushSync();

    const submit = dialog!.querySelector<HTMLButtonElement>('[data-testid=design-import-submit]')!;
    expect(submit.disabled).toBe(false);
    submit.click();

    await vi.waitFor(() => {
      expect(document.querySelector('[data-testid=design-import-dialog]')).toBeNull();
    });
    const list = await ctx.client.call('design.list', { threadId: 't-trace' });
    expect(list.length).toBeGreaterThanOrEqual(2);
  } finally {
    await ctx.cleanup();
  }
});

test('long comments and pins with a common prefix reach the composer intact', () => {
  const { document } = seedDesigns().get('onboarding-flow')!;
  const text = 'x'.repeat(2000);
  document.annotations = ['1', '2'].map(n => ({ ...document.annotations[0]!, id: 'a'.repeat(45) + n, text }));
  const pins = designPinsToReferences(document);
  expect(previewReferencesError(pins)).toBeNull();
  expect(pins[0]?.text).toBe(text);
});

test('a local-only artboard can round-trip imported images without saving temporary file URLs', () => {
  const assetUrls = { 'assets/logo.svg': '/file/preview' };
  const httpOrigin = 'https://core.example';
  const html = '<img src="../assets/logo.svg" srcset="../assets/logo.svg 2x">';
  const rendered = buildFrameSrcdoc({ frameId: 'home', nonce: 'frame', html, tokensCss: '', tweaks: [], assetUrls, httpOrigin, localOnly: true });
  expect(rendered.indexOf('Content-Security-Policy')).toBeGreaterThanOrEqual(0);
  expect(rendered.indexOf('Content-Security-Policy')).toBeLessThan(rendered.indexOf('<img'));
  expect(rendered).toContain('src="https://core.example/file/preview"');
  expect(restoreDesignAssets(rendered, assetUrls, httpOrigin)).toContain(html);
});

test('scripted frames are detected and tokens.css stylesheet links survive srcdoc wrapping', () => {
  expect(frameHasScripts('<main><h1>Static</h1></main>')).toBe(false);
  expect(frameHasScripts('<main><script>window.x = 1</script></main>')).toBe(true);
  expect(frameHasScripts('<main><SCRIPT type="module" src="./app.js"></SCRIPT></main>')).toBe(true);

  const html = '<!doctype html><html><head><link rel="stylesheet" href="../tokens.css"></head><body><h1>Title</h1><script>window.x = 1;</script></body></html>';
  const rendered = buildFrameSrcdoc({ frameId: 'home', nonce: 'n1', html, tokensCss: ':root{--a:#fff}', tweaks: [], assetUrls: {} });
  expect(rendered).not.toContain('<link');
  expect(rendered).toContain('data-boite-tokens-href="../tokens.css"');
  expect(rendered).toContain('"editable":false');
});

test('DesignEditQueue holds disk reload notifications until queued saves settle', async () => {
  let finishSave!: (rev: number) => void;
  const savePromise = new Promise<number>((resolve) => { finishSave = resolve; });
  let refreshed = 0;
  const queue = new DesignEditQueue();

  const pending = queue.run(() => savePromise, () => { refreshed++; });
  expect(queue.busy).toBe(true);
  expect(queue.defer(101, true)).toBe(true);
  expect(refreshed).toBe(0);

  finishSave(100);
  await pending;
  expect(queue.busy).toBe(false);
  expect(refreshed).toBe(1);
});
