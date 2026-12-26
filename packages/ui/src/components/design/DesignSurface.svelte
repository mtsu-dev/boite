<script lang="ts">
  import { untrack } from 'svelte';
  import {
    DESIGN_PIN_REFERENCES_PER_TURN, DESIGN_ROOT, markFeature,
    type DesignRpcMethods, type DesignBundle, type DesignDocument, type DesignFrame,
    type DesignImportSource, type DesignStrokePoint, type DesignSummary, type DesignTweak, type PreviewReference
  } from '@boite/contracts';
  import { Camera } from '../../lib/design/camera.svelte';
  import {
    buildFrameSrcdoc, frameHasScripts, restoreDesignAssets,
    type DesignBridgeMessage, type DesignBridgeMode, type SelectedElementInfo
  } from '../../lib/design/frame-doc';
  import { buildPresetFrame, DesignEditQueue, designPinsToReferences, fileToImportSource, nextDuplicateFrameId } from '../../lib/design/io';
  import { framesBounds } from '../../lib/design/view';
  import { previewReferenceLabel } from '../../lib/preview-comments';
  import type { BoundPanel, Surface } from '../../lib/right-panel.svelte';
  import type { Store } from '../../lib/store.svelte';
  import { fill, strings } from '../../lib/strings';
  import DesignArtboard, { type DesignTool } from './DesignArtboard.svelte';
  import DesignBanners from './DesignBanners.svelte';
  import DesignCarousel from './DesignCarousel.svelte';
  import DesignEdges from './DesignEdges.svelte';
  import DesignEmptyState from './DesignEmptyState.svelte';
  import DesignImportDialog from './DesignImportDialog.svelte';
  import DesignInspector, { type InspectorTab } from './DesignInspector.svelte';
  import DesignMinimap from './DesignMinimap.svelte';
  import DesignToolbar from './DesignToolbar.svelte';
  import DesignZoom from './DesignZoom.svelte';

  markFeature('boite-feature:design');

  let { store, surface, panel }: { store: Store; surface: Surface; panel: BoundPanel } = $props();

  const cam = new Camera();
  const iframes = new Map<string, HTMLIFrameElement>();
  const iframeListeners = new Map<string, { el: HTMLIFrameElement; fn: () => void }>();
  const frameNonces = new Map<string, string>();
  let edits = new DesignEditQueue();
  let loadSeq = 0;
  let queueKey = '';

  function nonceFor(frameId: string): string {
    let n = frameNonces.get(frameId);
    if (!n) {
      n = crypto.randomUUID();
      frameNonces.set(frameId, n);
    }
    return n;
  }

  let rootEl = $state<HTMLDivElement | undefined>(undefined);
  let viewportEl = $state<HTMLDivElement | undefined>(undefined);
  let accentColor = $state<string>('');
  let narrow = $state(false);
  let compactPanel = $state(false);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);

  let summaries = $state<DesignSummary[]>([]);
  let bundle = $state<DesignBundle | null>(null);
  let srcdocHtml = $state<Record<string, string>>({});
  let srcdocTweaks = $state<DesignTweak[]>([]);
  let selectedFrameId = $state<string | null>(null);
  let carouselIndex = $state(0);

  let tool = $state<DesignTool>('select');
  let spaceHeld = $state(false);
  let inspectorOpen = $state(true);
  let inspectorTab = $state<InspectorTab>('tweaks');
  let bezelFrames = $state<Record<string, boolean>>({});
  let tweakPreview = $state<Record<string, string>>({});

  let importOpen = $state(false);
  let importBusy = $state(false);
  let importError = $state<string | null>(null);
  let createOpen = $state(false);
  let deleteConfirmOpen = $state(false);

  let pendingPin = $state<{ frameId: string; x: number; y: number; stroke?: DesignStrokePoint[] } | null>(null);
  let activeStroke = $state<{ frameId: string; points: DesignStrokePoint[] } | null>(null);

  let selectedElement = $state<SelectedElementInfo | null>(null);
  let htmlUndo = $state<Array<{ slug: string; frameId: string; html: string }>>([]);
  let htmlRedo = $state<Array<{ slug: string; frameId: string; html: string }>>([]);

  let dragMode = $state<'none' | 'pan' | 'frame' | 'resize'>('none');
  let dragStart = { x: 0, y: 0, origX: 0, origY: 0, origW: 0, origH: 0, frameId: '' };

  let threadId = $derived(store.openThread?.id ?? null);
  let doc = $derived(bundle?.document ?? null);
  let effectiveTool = $derived<DesignTool>(spaceHeld ? 'hand' : tool);
  let shielded = $derived(
    cam.busy || dragMode !== 'none' || effectiveTool === 'select' || effectiveTool === 'hand' || effectiveTool === 'pin' || effectiveTool === 'draw'
  );
  let openPinCount = $derived(doc ? doc.annotations.filter((a) => !a.resolved).length : 0);
  let invK = $derived(Math.min(4.5, Math.max(0.75, 1 / Math.max(0.15, cam.view.k))));
  let directEditDisabled = $derived.by(() => {
    const fid = selectedElement?.frameId ?? selectedFrameId;
    return Boolean(bundle && fid && frameHasScripts(bundle.frames[fid] ?? ''));
  });

  let httpOrigin = $derived(store.endpointUrl ?? '');

  let srcdocs = $derived.by(() => {
    if (!bundle) return {} as Record<string, string>;
    const out: Record<string, string> = {};
    for (const f of bundle.document.frames) {
      out[f.id] = buildFrameSrcdoc({
        frameId: f.id,
        nonce: nonceFor(f.id),
        html: srcdocHtml[f.id] ?? bundle.frames[f.id] ?? '',
        tokensCss: bundle.tokensCss,
        tweaks: srcdocTweaks,
        assetUrls: bundle.assetUrls,
        httpOrigin,
        localOnly: store.policy?.values.previews?.remoteResources === false,
        accentColor
      });
    }
    return out;
  });

  function showNotice(msg: string): void {
    notice = msg;
    setTimeout(() => { if (notice === msg) notice = null; }, 3200);
  }

  function showError(err: unknown): void {
    const reason = err instanceof Error ? err.message : String(err);
    const msg = fill(strings.design.actionFailed, { reason });
    error = msg;
    setTimeout(() => { if (error === msg) error = null; }, 6000);
  }

  function postToIframe(frameId: string, payload: Record<string, unknown>): void {
    iframes.get(frameId)?.contentWindow?.postMessage(
      { channel: 'boite-design-host', nonce: nonceFor(frameId), frameId, ...payload },
      '*'
    );
  }

  function applyLiveTweaksToFrame(frameId: string): void {
    const activeDoc = untrack(() => bundle?.document);
    const preview = untrack(() => tweakPreview);
    if (!activeDoc) return;
    const vars: Record<string, string> = {};
    for (const t of activeDoc.tweaks) vars[t.variable] = preview[t.id] ?? t.value;
    if (Object.keys(vars).length > 0) postToIframe(frameId, { type: 'tweaks', vars });
  }

  function syncBridgeModes(): void {
    const mode: DesignBridgeMode = effectiveTool === 'pick' ? 'pick' : effectiveTool === 'edit' ? 'edit' : 'idle';
    for (const fid of iframes.keys()) postToIframe(fid, { type: 'mode', mode });
  }

  function registerIframe(frameId: string, el: HTMLIFrameElement | null): void {
    const prev = iframeListeners.get(frameId);
    if (prev) {
      prev.el.removeEventListener('load', prev.fn);
      iframeListeners.delete(frameId);
    }
    if (el) {
      iframes.set(frameId, el);
      const fn = () => {
        syncBridgeModes();
        applyLiveTweaksToFrame(frameId);
      };
      iframeListeners.set(frameId, { el, fn });
      el.addEventListener('load', fn);
    } else {
      iframes.delete(frameId);
    }
  }

  $effect(() => {
    void effectiveTool;
    syncBridgeModes();
  });

  $effect(() => {
    const node = rootEl;
    if (!node) return;
    accentColor = getComputedStyle(node).getPropertyValue('--color-accent').trim();
    let wasCompact: boolean | null = null;
    const update = (measuredWidth?: number) => {
      const vw = typeof window !== 'undefined' ? window.innerWidth : 1024;
      const w = measuredWidth || node.clientWidth || vw;
      const isNarrow = vw < 720;
      const isCompact = w < 625;
      narrow = isNarrow;
      compactPanel = isCompact;
      const nextCompact = isNarrow || isCompact;
      if (wasCompact !== nextCompact) inspectorOpen = !nextCompact;
      if (isNarrow && !['select', 'pick', 'pin'].includes(untrack(() => tool))) tool = 'select';
      wasCompact = nextCompact;
    };
    update();
    const onResize = () => update();
    if (typeof window !== 'undefined') window.addEventListener('resize', onResize);
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver((entries) => update(entries[0]?.contentRect.width));
      ro.observe(node);
    }
    return () => {
      ro?.disconnect();
      if (typeof window !== 'undefined') window.removeEventListener('resize', onResize);
    };
  });

  $effect(() => {
    const node = viewportEl;
    if (!node) return;
    let prevW = 0;
    let prevH = 0;
    const measure = () => {
      const r = node.getBoundingClientRect();
      const nextW = r.width || 800;
      const nextH = r.height || 560;
      const resized = Math.abs(nextW - prevW) > 8 || Math.abs(nextH - prevH) > 8;
      const prevMeasured = prevW > 0;
      prevW = nextW;
      prevH = nextH;
      cam.w = nextW;
      cam.h = nextH;
      cam.left = r.left;
      cam.top = r.top;
      if (resized && cam.userMoved && !prevMeasured && surface.frameId) focusFrame(surface.frameId, true);
      if (resized && !cam.userMoved && untrack(() => bundle?.document.frames.length ?? 0) > 0) fitAll(true);
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(node);
    return () => ro.disconnect();
  });

  $effect(() => () => cam.destroy());

  function fitAll(instant = false): void {
    if (!doc) return;
    const box = framesBounds(doc.frames);
    if (box) cam.flyTo(cam.frame(box, 1.0), instant);
  }

  function focusFrame(frameId: string, instant = false): void {
    if (!doc) return;
    const idx = doc.frames.findIndex((f) => f.id === frameId);
    if (idx < 0) return;
    selectedFrameId = frameId;
    carouselIndex = idx;
    cam.flyTo(cam.frame(doc.frames[idx]!, 1.0), instant);
  }

  async function loadListAndOpen(preferSlug?: string, preferFrameId?: string, editError?: unknown): Promise<void> {
    const client = store.client;
    const tid = threadId;
    if (!client || !tid) { loading = false; return; }
    const seq = ++loadSeq;
    const nextKey = `${tid}:${preferSlug ?? surface.slug ?? ''}`;
    if (nextKey !== queueKey || editError !== undefined || !edits.busy) {
      edits = new DesignEditQueue();
      queueKey = nextKey;
    }
    const stale = () => seq !== loadSeq || client !== store.client || tid !== threadId;
    loading = !bundle;
    error = null;
    try {
      const list = await client.call('design.list', { threadId: tid });
      if (stale()) return;
      summaries = list;
      const slug = preferSlug ?? surface.slug ?? list[0]?.slug;
      if (!slug || !list.some((s) => s.slug === slug)) {
        if (editError !== undefined && bundle) {
          store.reportError(fill(strings.design.editMissing, { title: bundle.document.title }), 'minor');
        }
        const fallback = list[0]?.slug;
        if (!fallback) {
          pendingPin = null; activeStroke = null;
          bundle = null; srcdocHtml = {}; srcdocTweaks = [];
          selectedFrameId = null; selectedElement = null;
          htmlUndo = []; htmlRedo = []; tweakPreview = {};
          if (surface.slug) panel.update(surface.id, { slug: undefined });
          return;
        }
        return await loadListAndOpen(fallback, undefined);
      }
      const next = await client.call('design.get', { threadId: tid, slug });
      if (stale()) return;
      if (editError !== undefined) showError(editError);
      const switched = bundle?.document.slug !== next.document.slug;
      bundle = next;
      queueKey = `${tid}:${next.document.slug}`;
      srcdocHtml = { ...next.frames };
      srcdocTweaks = [...next.document.tweaks];
      if (surface.slug !== slug) panel.update(surface.id, { slug });
      if (switched) {
        htmlUndo = []; htmlRedo = []; tweakPreview = {};
        selectedElement = null; deleteConfirmOpen = false; cam.userMoved = false;
      }
      const validIds = new Set(next.document.frames.map((f) => f.id));
      if (switched || (pendingPin && !validIds.has(pendingPin.frameId))) pendingPin = null;
      if (switched || (activeStroke && !validIds.has(activeStroke.frameId))) activeStroke = null;
      if (selectedElement && !validIds.has(selectedElement.frameId)) selectedElement = null;
      if (selectedFrameId && !validIds.has(selectedFrameId)) selectedFrameId = next.document.frames[0]?.id ?? null;
      if (carouselIndex >= next.document.frames.length) carouselIndex = Math.max(0, next.document.frames.length - 1);
      if (preferFrameId && validIds.has(preferFrameId)) {
        cam.userMoved = true;
        focusFrame(preferFrameId, true);
      } else if (switched) {
        selectedFrameId = next.document.frames[0]?.id ?? null;
        carouselIndex = 0;
        setTimeout(() => { if (!cam.userMoved && !stale()) fitAll(true); }, 0);
      }
      for (const f of next.document.frames) applyLiveTweaksToFrame(f.id);
    } catch (err) {
      if (!stale()) showError(err);
    } finally {
      if (!stale()) loading = false;
    }
  }

  $effect(() => {
    const tid = threadId;
    const client = store.client;
    const slug = surface.slug;
    const fid = surface.frameId;
    if (tid && client) untrack(() => void loadListAndOpen(slug, fid));
  });

  $effect(() => {
    const client = store.client;
    const tid = threadId;
    if (!client || !tid) return;
    return client.on('design.updated', (ev) => {
      if (ev.threadId !== tid) return;
      const activeSlug = untrack(() => bundle?.document.slug);
      if (activeSlug === ev.slug && edits.defer(ev.at, Boolean(ev.disk))) return;
      if (!activeSlug || activeSlug === ev.slug) void loadListAndOpen(ev.slug);
      else void client.call('design.list', { threadId: tid }).then((l) => (summaries = l)).catch(() => undefined);
    });
  });

  $effect(() => {
    const onMessage = (e: MessageEvent) => {
      const msg = e.data as Partial<DesignBridgeMessage> | null;
      if (!msg || msg.channel !== 'boite-design-bridge' || !msg.frameId) return;
      const expectedNonce = frameNonces.get(msg.frameId);
      const sourceIframe = iframes.get(msg.frameId);
      if (!expectedNonce || msg.nonce !== expectedNonce) return;
      if (!sourceIframe || e.source !== sourceIframe.contentWindow) return;
      const activeDoc = untrack(() => bundle?.document);
      const tid = untrack(() => threadId);
      if (!activeDoc || !tid || !activeDoc.frames.some(frame => frame.id === msg.frameId)) return;
      if (msg.type === 'wheel') {
        const rect = sourceIframe.getBoundingClientRect();
        cam.wheel({
          preventDefault() {},
          clientX: rect.left + (msg.clientX ?? 0) * cam.view.k,
          clientY: rect.top + (msg.clientY ?? 0) * cam.view.k,
          deltaX: msg.deltaX ?? 0,
          deltaY: msg.deltaY ?? 0,
          deltaMode: msg.deltaMode ?? 0,
          ctrlKey: Boolean(msg.ctrlKey),
          metaKey: Boolean(msg.metaKey),
          shiftKey: Boolean(msg.shiftKey)
        } as WheelEvent);
      } else if (msg.type === 'picked' && msg.selector && msg.bounds) {
        const ref: PreviewReference = {
          id: crypto.randomUUID(), url: 'about:srcdoc', selector: msg.selector,
          text: msg.text ?? '', bounds: msg.bounds, surfaceId: surface.id,
          design: { slug: activeDoc.slug, frameId: msg.frameId }
        };
        store.addPreviewReference(tid, ref);
        showNotice(fill(strings.design.pickedAdded, { label: previewReferenceLabel(ref) }));
        tool = 'select';
      } else if (msg.type === 'selected' && msg.selector && msg.styles && msg.bounds) {
        const changedTarget = selectedElement?.frameId !== msg.frameId || selectedElement?.selector !== msg.selector;
        selectedFrameId = msg.frameId;
        selectedElement = {
          frameId: msg.frameId, selector: msg.selector, tag: msg.tag ?? 'div',
          text: msg.text ?? '', styles: msg.styles, bounds: msg.bounds
        };
        if (changedTarget) { inspectorOpen = true; inspectorTab = 'edit'; }
      } else if (msg.type === 'edited' && effectiveTool === 'edit' && store.owner && typeof msg.html === 'string') {
        if (bundle && !frameHasScripts(bundle.frames[msg.frameId] ?? '')) {
          void commitFrameHtml(msg.frameId, restoreDesignAssets(msg.html, bundle.assetUrls, httpOrigin), true, false);
        }
      }
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  });

  function queueEdit(write: (current: DesignDocument) => Promise<DesignDocument>, onSaved?: () => void): Promise<void> {
    const queue = edits;
    const tid = threadId;
    const client = store.client;
    const slug = bundle?.document.slug;
    const active = () => queue === edits && tid === threadId && client === store.client && slug === bundle?.document.slug;
    return queue.run(async () => {
      if (!active() || !bundle) return;
      const before = bundle.document;
      try {
        const saved = await write(before);
        if (!active() || !bundle) return;
        if (bundle.document.updatedAt !== before.updatedAt) return showError(strings.design.editInterrupted);
        const { frames, tweaks } = bundle.document;
        bundle.document = { ...saved, ...(frames !== before.frames && { frames }), ...(tweaks !== before.tweaks && { tweaks }) };
        onSaved?.();
        return saved.updatedAt;
      } catch (err) {
        if (active()) await loadListAndOpen(before.slug, undefined, err);
      }
    }, () => { if (active()) void loadListAndOpen(bundle?.document.slug); });
  }

  async function saveDocument(nextDoc: DesignDocument): Promise<void> {
    const client = store.client;
    const tid = threadId;
    if (!client || !tid || !bundle) return;
    bundle = { ...bundle, document: nextDoc };
    await queueEdit(document => client.call('design.save', { threadId: tid, slug: document.slug, document }));
  }

  async function commitFrameHtml(frameId: string, html: string, pushUndo: boolean, reloadIframe: boolean): Promise<void> {
    if (!store.client || !threadId || !bundle) return;
    const frame = bundle.document.frames.find((f) => f.id === frameId);
    if (!frame) return;
    const slug = bundle.document.slug;
    if (pushUndo) {
      htmlUndo = [...htmlUndo.slice(-24), { slug, frameId, html: bundle.frames[frameId] ?? '' }];
      htmlRedo = [];
    }
    const client = store.client;
    const tid = threadId;
    bundle = { ...bundle, frames: { ...bundle.frames, [frameId]: html } };
    if (reloadIframe) srcdocHtml = { ...srcdocHtml, [frameId]: html };
    await queueEdit(current => client.call('design.frame.write', {
      threadId: tid, slug, frame: current.frames.find(f => f.id === frameId) ?? frame, html
    }));
  }

  async function stepHistory(redo: boolean): Promise<void> {
    const source = redo ? htmlRedo : htmlUndo;
    const target = redo ? htmlUndo : htmlRedo;
    const entry = source.pop();
    if (!bundle || !entry || entry.slug !== bundle.document.slug) return;
    if (!bundle.document.frames.some(frame => frame.id === entry.frameId)) return;
    target.push({ ...entry, html: bundle.frames[entry.frameId] ?? '' });
    await commitFrameHtml(entry.frameId, entry.html, false, true);
  }

  function handleTweak(tweak: DesignTweak, value: string, commit: boolean): void {
    if (!bundle) return;
    for (const f of bundle.document.frames) postToIframe(f.id, { type: 'tweaks', vars: { [tweak.variable]: value } });
    if (!commit) {
      tweakPreview = { ...tweakPreview, [tweak.id]: value };
      return;
    }
    const { [tweak.id]: _cleared, ...restPreview } = tweakPreview;
    tweakPreview = restPreview;
    const nextTweaks = bundle.document.tweaks.map((t) => (t.id === tweak.id ? { ...t, value } : t));
    void saveDocument({ ...bundle.document, tweaks: nextTweaks });
  }

  async function handleCreate(title: string, fromProjectTokens: boolean): Promise<void> {
    if (!store.client || !threadId || !title.trim()) return;
    try {
      const created = await store.client.call('design.create', {
        threadId,
        title: title.trim(),
        fromProjectTokens
      });
      createOpen = false;
      await loadListAndOpen(created.slug);
    } catch (err) {
      showError(err);
    }
  }

  async function handleDeleteDesign(): Promise<void> {
    if (!store.client || !threadId || !doc) return;
    const slug = doc.slug;
    deleteConfirmOpen = false;
    try {
      await store.client.call('design.delete', { threadId, slug });
      const nextSlug = summaries.find((s) => s.slug !== slug)?.slug;
      await loadListAndOpen(nextSlug);
    } catch (err) {
      showError(err);
    }
  }

  async function handleImport(source: DesignImportSource, title?: string): Promise<void> {
    if (!store.client || !threadId) return;
    importBusy = true;
    importError = null;
    try {
      const res = await store.client.call('design.import', { threadId, source, ...(title ? { title } : {}) });
      importOpen = false;
      await loadListAndOpen(res.document.slug);
      if (res.warnings.length > 0) showNotice(res.warnings[0]!);
    } catch (err) {
      importError = (err as Error).message;
    } finally {
      importBusy = false;
    }
  }

  async function handleExtractSystem(): Promise<void> {
    if (!store.client || !threadId || !doc) return;
    try {
      const res = await store.client.call('design.extractSystem', { threadId, slug: doc.slug });
      await loadListAndOpen(doc.slug);
      showNotice(fill(strings.design.extractDone, { count: String(res.tokenCount) }));
    } catch (err) {
      showError(err);
    }
  }

  async function addFramePreset(preset: 'desktop' | 'tablet' | 'mobile'): Promise<void> {
    if (!store.client || !threadId || !doc) return;
    const existingIds = new Set(doc.frames.map((f) => f.id));
    const { frame, html } = buildPresetFrame(preset, existingIds);
    try {
      await store.client.call('design.frame.write', { threadId, slug: doc.slug, frame, html });
      await loadListAndOpen(doc.slug, frame.id);
    } catch (err) {
      showError(err);
    }
  }

  async function duplicateFrame(frame: DesignFrame): Promise<void> {
    if (!store.client || !threadId || !bundle) return;
    const existingIds = new Set(bundle.document.frames.map((f) => f.id));
    const id = nextDuplicateFrameId(frame.id, existingIds);
    const suffix = strings.design.frameCopySuffix;
    const copy: DesignFrame = {
      ...frame,
      id,
      title: `${frame.title.slice(0, 119 - suffix.length)} ${suffix}`,
      file: `frames/${id}.html`,
      x: frame.x + frame.width + 64,
      y: frame.y
    };
    try {
      await store.client.call('design.frame.write', {
        threadId,
        slug: bundle.document.slug,
        frame: copy,
        html: bundle.frames[frame.id] ?? ''
      });
      await loadListAndOpen(bundle.document.slug, id);
    } catch (err) {
      showError(err);
    }
  }

  async function removeFrame(frameId: string): Promise<void> {
    if (!store.client || !threadId || !doc) return;
    try {
      await store.client.call('design.frame.remove', { threadId, slug: doc.slug, frameId });
      htmlUndo = htmlUndo.filter((u) => u.frameId !== frameId);
      htmlRedo = htmlRedo.filter((u) => u.frameId !== frameId);
      if (pendingPin?.frameId === frameId) pendingPin = null;
      if (activeStroke?.frameId === frameId) activeStroke = null;
      if (selectedElement?.frameId === frameId) selectedElement = null;
      if (selectedFrameId === frameId) selectedFrameId = null;
      await loadListAndOpen(doc.slug);
    } catch (err) {
      showError(err);
    }
  }

  async function annotate(change: Omit<DesignRpcMethods['design.annotate']['params'], 'threadId' | 'slug'>): Promise<void> {
    const client = store.client;
    const tid = threadId;
    if (!client || !tid || !doc) return;
    await queueEdit(({ slug }) => client.call('design.annotate', { threadId: tid, slug, ...change }), () => {
      if (change.annotation) {
        pendingPin = null;
        inspectorOpen = true;
        inspectorTab = 'pins';
      }
    });
  }

  function submitPendingPin(text: string): void {
    if (pendingPin && text.trim()) void annotate({ annotation: { ...pendingPin, text: text.trim() } });
  }

  function sendPinsToAgent(): void {
    if (!doc || !threadId) return;
    const pins = designPinsToReferences(doc);
    if (!pins.length) return;
    const count = store.attachDesignPins(threadId, doc.slug, pins);
    const message = count < openPinCount ? strings.design.pinsLimited : count === 1 ? strings.design.pinAttached : strings.design.pinsSent;
    showNotice(fill(message, { count: String(count), total: String(openPinCount), limit: String(DESIGN_PIN_REFERENCES_PER_TURN) }));
  }

  function onCanvasPointerDown(e: PointerEvent): void {
    if (e.button === 1 || (e.button === 0 && (effectiveTool === 'hand' || e.target === viewportEl || (e.target as HTMLElement)?.classList?.contains('canvas-world')))) {
      cam.userMoved = true;
      dragMode = 'pan';
      cam.hold(true);
      cam.track(e.clientX, e.clientY, true);
      dragStart = { x: e.clientX, y: e.clientY, origX: cam.view.x, origY: cam.view.y, origW: 0, origH: 0, frameId: '' };
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    }
  }

  function startFrameGesture(mode: 'frame' | 'resize', frame: DesignFrame, e: PointerEvent): void {
    if (e.button !== 0) return;
    e.stopPropagation();
    dragMode = mode;
    cam.hold(true);
    dragStart = { x: e.clientX, y: e.clientY, origX: frame.x, origY: frame.y, origW: frame.width, origH: frame.height, frameId: frame.id };
    viewportEl?.setPointerCapture(e.pointerId);
  }

  function onCanvasPointerMove(e: PointerEvent): void {
    if (dragMode === 'none') return;
    if (dragMode === 'pan') {
      cam.track(e.clientX, e.clientY);
      cam.panTo({ k: cam.view.k, x: dragStart.origX + (e.clientX - dragStart.x), y: dragStart.origY + (e.clientY - dragStart.y) });
      return;
    }
    if (!bundle) return;
    const dx = (e.clientX - dragStart.x) / cam.view.k;
    const dy = (e.clientY - dragStart.y) / cam.view.k;
    const frames = bundle.document.frames.map((f) => {
      if (f.id !== dragStart.frameId) return f;
      return dragMode === 'frame'
        ? { ...f, x: Math.round(dragStart.origX + dx), y: Math.round(dragStart.origY + dy) }
        : {
            ...f,
            width: Math.max(120, Math.min(8000, Math.round(dragStart.origW + dx))),
            height: Math.max(80, Math.min(12000, Math.round(dragStart.origH + dy)))
          };
    });
    bundle = { ...bundle, document: { ...bundle.document, frames } };
  }

  function onCanvasPointerUp(e: PointerEvent): void {
    if (dragMode === 'none') return;
    const mode = dragMode;
    cancelCanvasGesture(e);
    if (mode === 'pan') cam.fling();
    else if (bundle) void saveDocument(bundle.document);
  }

  function cancelCanvasGesture(e: PointerEvent): void {
    if (dragMode === 'none') return;
    dragMode = 'none';
    cam.hold(false);
    try { viewportEl?.releasePointerCapture(e.pointerId); } catch { /* lost capture */ }
  }

  function isTyping(target: EventTarget | null): boolean {
    return target instanceof HTMLElement && (target.isContentEditable || target.tagName === 'INPUT' || target.tagName === 'TEXTAREA');
  }

  function onDropFile(e: DragEvent): void {
    e.preventDefault();
    if (!store.owner) return;
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    void fileToImportSource(file).then((src) => { if (src) void handleImport(src); }).catch(showError);
  }

  function onPaste(e: ClipboardEvent): void {
    if (!store.owner || store.page === 'settings') return;
    if (isTyping(e.target)) return;
    const html = e.clipboardData?.getData('text/html') ?? '';
    if (html.includes('<!--(figma)') || html.includes('data-buffer=') || html.includes('<svg')) {
      e.preventDefault();
      void handleImport({ kind: 'figma-clipboard', html });
    }
  }

  function onKeyDown(e: KeyboardEvent): void {
    // A narrow window keeps the design under Settings: its keys are not for it.
    if (isTyping(e.target) || store.page === 'settings') return;
    if (e.code === 'Space') {
      if (!e.target || e.target === document.body || (e.target instanceof Node && rootEl?.contains(e.target))) e.preventDefault();
      spaceHeld = true;
      return;
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const key = e.key.toLowerCase();
      if (store.owner && key === 'z' && !e.shiftKey && htmlUndo.length > 0) {
        e.preventDefault();
        void stepHistory(false);
      } else if (store.owner && ((key === 'z' && e.shiftKey) || key === 'y') && htmlRedo.length > 0) {
        e.preventDefault();
        void stepHistory(true);
      }
      return;
    }
    if (e.altKey) return;
    const k = e.key.toLowerCase();
    if (k === 'v') tool = 'select';
    else if (k === 'h') tool = 'hand';
    else if (k === 'c') tool = 'pick';
    else if (k === 'p') tool = 'pin';
    else if (k === 'd') tool = 'draw';
    else if (k === 'e' && store.owner) tool = 'edit';
    else if (k === '1') { cam.userMoved = false; fitAll(); }
    else if (k === '0') { cam.userMoved = true; cam.flyTo({ ...cam.view, k: 1 }); }
    else if (k === '=' || k === '+') { cam.zoomAt(cam.w / 2, cam.h / 2, 1.25); }
    else if (k === '-') { cam.zoomAt(cam.w / 2, cam.h / 2, 1 / 1.25); }
  }
</script>

<svelte:window onkeydown={onKeyDown} onkeyup={(e) => { if (e.code === 'Space') spaceHeld = false; }} onpaste={onPaste} />

<div
  class="design-root"
  role="region"
  aria-label={strings.design.heading}
  bind:this={rootEl}
  data-testid="design-surface"
  ondragover={(e) => e.preventDefault()}
  ondrop={onDropFile}
>
  <DesignToolbar
    {summaries}
    {doc}
    owner={store.owner}
    {narrow}
    {tool}
    {effectiveTool}
    {openPinCount}
    {inspectorOpen}
    onpickdesign={(slug) => void loadListAndOpen(slug)}
    ontogglecreate={() => (createOpen = !createOpen)}
    onopenimport={() => { importError = null; importOpen = true; }}
    onaddframe={(preset) => void addFramePreset(preset)}
    ondeletedesign={() => (deleteConfirmOpen = !deleteConfirmOpen)}
    onpicktool={(next) => (tool = next)}
    onsendpins={sendPinsToAgent}
    ontoggleinspector={() => (inspectorOpen = !inspectorOpen)}
  />

  <DesignBanners
    {createOpen}
    deleteConfirmTitle={deleteConfirmOpen && doc ? doc.title : null}
    {notice}
    {error}
    pendingPinOpen={pendingPin !== null}
    oncreate={(title, fromProject) => void handleCreate(title, fromProject)}
    onclosecreate={() => (createOpen = false)}
    onconfirmdelete={() => void handleDeleteDesign()}
    oncancendelete={() => (deleteConfirmOpen = false)}
    ondismisserror={() => (error = null)}
    onsubmitpin={submitPendingPin}
    oncancelpin={() => (pendingPin = null)}
  />

  <div class="main">
    {#if loading && !doc}
      <DesignEmptyState mode="loading" owner={store.owner} />
    {:else if !doc}
      <DesignEmptyState mode="empty" owner={store.owner} oncreate={() => (createOpen = true)} onimport={() => (importOpen = true)} />
    {:else if narrow}
      <DesignCarousel
        frames={doc.frames}
        bind:activeIndex={carouselIndex}
        {srcdocs}
        annotations={doc.annotations}
        pinMode={tool === 'pin'}
        pickMode={tool === 'pick'}
        owner={store.owner}
        onpinclick={(frameId, x, y) => { pendingPin = { frameId, x, y }; }}
        onaddframe={(preset) => void addFramePreset(preset)}
        onopensource={(frame) => panel.openFile(`${DESIGN_ROOT}/${doc.slug}/${frame.file}`)}
        onduplicate={(frame) => void duplicateFrame(frame)}
        ondelete={(frameId) => void removeFrame(frameId)}
        onregisteriframe={registerIframe}
      />
    {:else}
      <div
        class="canvas-viewport"
        class:hand={effectiveTool === 'hand'}
        bind:this={viewportEl}
        role="application"
        aria-label={doc.title}
        data-testid="design-canvas"
        style="--dot-x: {cam.view.x}px; --dot-y: {cam.view.y}px; --dot-step: {Math.max(12, 24 * cam.view.k)}px;"
        onwheel={(e) => cam.wheel(e)}
        onpointerdown={onCanvasPointerDown}
        onpointermove={onCanvasPointerMove}
        onpointerup={onCanvasPointerUp}
        onpointercancel={cancelCanvasGesture}
        onlostpointercapture={cancelCanvasGesture}
      >
        {#if doc.frames.length === 0}
          <DesignEmptyState mode="no-frames" owner={store.owner} onaddframe={() => void addFramePreset('desktop')} />
        {:else}
          <div class="canvas-world" style="--inv-k: {invK}; transform: translate3d({cam.view.x}px, {cam.view.y}px, 0) scale({cam.view.k});">
            <DesignEdges frames={doc.frames} edges={doc.edges} k={cam.view.k} />
            {#each doc.frames as frame (frame.id)}
              <DesignArtboard
                {frame}
                srcdoc={srcdocs[frame.id] ?? ''}
                selected={selectedFrameId === frame.id}
                owner={store.owner}
                tool={effectiveTool}
                {shielded}
                bezel={Boolean(bezelFrames[frame.id])}
                annotations={doc.annotations.filter((a) => a.frameId === frame.id)}
                allAnnotations={doc.annotations}
                activeStroke={activeStroke?.frameId === frame.id ? activeStroke.points : null}
                pendingPin={pendingPin?.frameId === frame.id ? pendingPin : null}
                onselect={() => (selectedFrameId = frame.id)}
                onenteredit={() => { tool = 'edit'; inspectorOpen = true; inspectorTab = 'edit'; }}
                ondragstart={(e) => startFrameGesture('frame', frame, e)}
                onresizestart={(e) => startFrameGesture('resize', frame, e)}
                onpinclick={(x, y) => { pendingPin = { frameId: frame.id, x, y }; }}
                onstrokestart={(x, y) => (activeStroke = { frameId: frame.id, points: [{ x, y }] })}
                onstrokemove={(x, y) => {
                  if (activeStroke && activeStroke.frameId === frame.id && activeStroke.points.length < 360) {
                    activeStroke = { frameId: frame.id, points: [...activeStroke.points, { x, y }] };
                  }
                }}
                onstrokeend={() => {
                  if (activeStroke && activeStroke.points.length > 1) {
                    const first = activeStroke.points[0]!;
                    pendingPin = { frameId: activeStroke.frameId, x: first.x, y: first.y, stroke: activeStroke.points };
                  }
                  activeStroke = null;
                }}
                onopensource={() => panel.openFile(`${DESIGN_ROOT}/${doc.slug}/${frame.file}`)}
                onduplicate={() => void duplicateFrame(frame)}
                ondelete={() => void removeFrame(frame.id)}
                ontogglebezel={() => (bezelFrames = { ...bezelFrames, [frame.id]: !bezelFrames[frame.id] })}
                onregisteriframe={(el) => registerIframe(frame.id, el)}
              />
            {/each}
          </div>

          <DesignZoom {cam} onfit={() => { cam.userMoved = false; fitAll(); }} onreset={() => { cam.userMoved = true; cam.flyTo({ ...cam.view, k: 1 }); }} />
          <DesignMinimap frames={doc.frames} annotations={doc.annotations} {selectedFrameId} {cam} onfit={() => { cam.userMoved = false; fitAll(); }} />
        {/if}
      </div>
    {/if}

    {#if doc && inspectorOpen}
      <DesignInspector
        {doc}
        bind:tab={inspectorTab}
        owner={store.owner}
        narrow={narrow || compactPanel}
        {tweakPreview}
        {selectedElement}
        {directEditDisabled}
        canUndo={htmlUndo.length > 0}
        canRedo={htmlRedo.length > 0}
        ontweak={handleTweak}
        onextract={() => void handleExtractSystem()}
        onpatchstyle={(prop, value, commit) => { if (selectedElement) postToIframe(selectedElement.frameId, { type: 'patch-style', prop, value, commit }); }}
        onpatchtext={(text) => { if (selectedElement) postToIframe(selectedElement.frameId, { type: 'patch-text', text }); }}
        onduplicateel={() => { if (selectedElement) postToIframe(selectedElement.frameId, { type: 'duplicate' }); }}
        ondeleteel={() => { if (selectedElement) { postToIframe(selectedElement.frameId, { type: 'delete' }); selectedElement = null; } }}
        onundo={() => void stepHistory(false)}
        onredo={() => void stepHistory(true)}
        onjumppin={(pin) => {
          cam.userMoved = true;
          focusFrame(pin.frameId);
          if (narrow || compactPanel) inspectorOpen = false;
          if (pin.selector) postToIframe(pin.frameId, { type: 'highlight', selector: pin.selector });
        }}
        onresolvepin={(pin) => void annotate({ resolveId: pin.id, resolved: !pin.resolved })}
        ondeletepin={(pin) => void annotate({ removeId: pin.id })}
        onsendpins={sendPinsToAgent}
        onclose={() => (inspectorOpen = false)}
      />
    {/if}
  </div>

  {#if importOpen}
    <DesignImportDialog busy={importBusy} error={importError} onclose={() => (importOpen = false)} onimport={(src, t) => void handleImport(src, t)} />
  {/if}
</div>

<style>
  .design-root { container-type: inline-size; position: relative; flex: 1; min-height: 0; min-width: 0; display: flex; flex-direction: column; background: var(--color-background); overflow: hidden; }
  .main { flex: 1; min-height: 0; min-width: 0; display: flex; position: relative; }
  .canvas-viewport { position: relative; flex: 1; min-width: 0; min-height: 0; overflow: hidden; touch-action: none; background-color: var(--color-background); background-image: radial-gradient(circle, var(--color-border) 1px, transparent 1px); background-size: var(--dot-step) var(--dot-step); background-position: var(--dot-x) var(--dot-y); }
  .canvas-viewport.hand { cursor: grab; }
  .canvas-world { position: absolute; left: 0; top: 0; transform-origin: 0 0; will-change: transform; }
</style>
