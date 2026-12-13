import { afterEach, describe, expect, test, vi } from 'vitest';
import { ATTACHMENT_MAX_BYTES, ATTACHMENTS_PER_TURN, type Attachment } from '@boite/contracts';
import { RpcFailure } from './rpc-error';
import { receiveFiles } from './composer-attachments';
import * as nativeDrop from './native-drop';
import type { Store } from './store.svelte';
import { WORKER_IDLE_MS } from './worker-idle';
import {
  IMAGE_MAX_EDGE,
  IMAGE_SOURCE_MAX_BYTES,
  fitWithin,
  isHeic,
  isReducible,
  prepareImage,
  renamed,
  type Decoded,
  type ImageCodec
} from './image-prepare';

function file(name: string, type: string, size: number): File {
  return new File([new Uint8Array(size)], name, { type });
}

/** A decoder that knows the sizes and says what each encoding would weigh. */
function codec(image: { width: number; height: number; alpha?: boolean } | null, weigh: Partial<Record<'image/jpeg' | 'image/png', number>> = {}) {
  const encoded: { width: number; height: number; mimeType: string; quality?: number }[] = [];
  let closed = 0;
  const codec: ImageCodec = {
    async decode() {
      if (image === null) return null;
      const decoded: Decoded = {
        width: image.width,
        height: image.height,
        hasAlpha: () => image.alpha === true,
        async encode(width, height, mimeType, quality) {
          encoded.push({ width, height, mimeType, quality });
          const size = weigh[mimeType];
          return size === undefined ? null : new Blob([new Uint8Array(size)], { type: mimeType });
        },
        close: () => { closed += 1; }
      };
      return decoded;
    }
  };
  return { codec, encoded, closed: () => closed };
}

describe('the decisions', () => {
  test('HEIC is an image by type or, typeless, by name', () => {
    expect(isHeic({ type: 'image/heic', name: 'a' })).toBe(true);
    expect(isHeic({ type: 'image/HEIF', name: 'a' })).toBe(true);
    expect(isHeic({ type: '', name: 'IMG_0042.HEIC' })).toBe(true);
    expect(isHeic({ type: 'application/octet-stream', name: 'x.heif' })).toBe(true);
    expect(isHeic({ type: 'image/jpeg', name: 'x.heic' })).toBe(false);
    expect(isReducible({ type: '', name: 'IMG_0042.HEIC' })).toBe(true);
  });

  test('a GIF keeps its frames and an SVG is text: neither is redrawn', () => {
    expect(isReducible({ type: 'image/gif', name: 'a.gif' })).toBe(false);
    expect(isReducible({ type: 'image/svg+xml', name: 'a.svg' })).toBe(false);
    expect(isReducible({ type: 'application/pdf', name: 'a.pdf' })).toBe(false);
    expect(isReducible({ type: 'image/avif', name: 'a.avif' })).toBe(true);
  });

  test('the long edge comes to 2000 and the ratio stays', () => {
    expect(IMAGE_MAX_EDGE).toBe(2000);
    expect(fitWithin(1179, 2556)).toEqual({ width: 923, height: IMAGE_MAX_EDGE });
    expect(fitWithin(4032, 3024)).toEqual({ width: IMAGE_MAX_EDGE, height: 1500 });
    // Claude refuses a side over 2000 px once a request holds more than 20 images.
    expect(fitWithin(2048, 1536)).toEqual({ width: 2000, height: 1500 });
    expect(fitWithin(800, 600)).toEqual({ width: 800, height: 600 });
  });

  test('the name follows the format it became', () => {
    expect(renamed('IMG_0042.HEIC', 'image/jpeg')).toBe('IMG_0042.jpg');
    expect(renamed('Screenshot 2026-10-03.png', 'image/jpeg')).toBe('Screenshot 2026-10-03.jpg');
    expect(renamed('image', 'image/png')).toBe('image.png');
    expect(renamed('', 'image/jpeg')).toBe('image.jpg');
  });
});

describe('prepareImage', () => {
  test('an iPhone screenshot comes to 2000 px as the lighter of JPEG and PNG', async () => {
    const shot = file('IMG_0001.PNG', 'image/png', 3_200_000);
    const fake = codec({ width: 1179, height: 2556 }, { 'image/jpeg': 420_000, 'image/png': 1_900_000 });
    const prepared = await prepareImage(shot, fake.codec);
    expect(prepared.kind).toBe('reduced');
    expect(prepared.file.type).toBe('image/jpeg');
    expect(prepared.file.name).toBe('IMG_0001.jpg');
    expect(prepared.file.size).toBe(420_000);
    expect(fake.encoded).toEqual([
      { width: 923, height: 2000, mimeType: 'image/png', quality: undefined },
      { width: 923, height: 2000, mimeType: 'image/jpeg', quality: 0.85 }
    ]);
    expect(fake.closed()).toBe(1);
  });

  test('a flat screenshot that is lighter as PNG stays PNG', async () => {
    const shot = file('chart.png', 'image/png', 3_000_000);
    const fake = codec({ width: 3000, height: 1000 }, { 'image/jpeg': 700_000, 'image/png': 300_000 });
    const prepared = await prepareImage(shot, fake.codec);
    expect(prepared.file.type).toBe('image/png');
    expect(prepared.file.name).toBe('chart.png');
  });

  test('transparency keeps PNG, unless that PNG is over the cap', async () => {
    const logo = file('logo.png', 'image/png', 9_000_000);
    const kept = await prepareImage(logo, codec({ width: 4000, height: 4000, alpha: true }, { 'image/png': 2_000_000, 'image/jpeg': 400_000 }).codec);
    expect(kept.file.type).toBe('image/png');
    const heavy = await prepareImage(logo, codec({ width: 4000, height: 4000, alpha: true }, { 'image/png': ATTACHMENT_MAX_BYTES + 1, 'image/jpeg': 400_000 }).codec);
    expect(heavy.file.type).toBe('image/jpeg');
  });

  test('a HEIC photo becomes JPEG where the browser decodes it', async () => {
    const photo = file('IMG_0042.HEIC', 'image/heic', 2_500_000);
    const fake = codec({ width: 4032, height: 3024 }, { 'image/jpeg': 900_000 });
    const prepared = await prepareImage(photo, fake.codec);
    expect(prepared).toMatchObject({ kind: 'reduced' });
    expect(prepared.file.type).toBe('image/jpeg');
    expect(prepared.file.name).toBe('IMG_0042.jpg');
    // A JPEG source cannot be transparent: no PNG is tried.
    expect(fake.encoded.map((one) => one.mimeType)).toEqual(['image/jpeg']);
  });

  test('a HEIC the browser cannot decode goes as a file', async () => {
    const photo = file('IMG_0042.HEIC', '', 2_500_000);
    const prepared = await prepareImage(photo, codec(null).codec);
    expect(prepared).toEqual({ kind: 'undecodable', file: photo });
  });

  test('a small image already within 2000 px goes untouched', async () => {
    const small = file('pixel.png', 'image/png', 40_000);
    const fake = codec({ width: 600, height: 400 }, { 'image/jpeg': 10, 'image/png': 10 });
    expect(await prepareImage(small, fake.codec)).toEqual({ kind: 'kept', file: small });
    expect(fake.encoded).toEqual([]);
  });

  test('an image within 2000 px that no encoding beats is sent as it is', async () => {
    const photo = file('photo.jpg', 'image/jpeg', 800_000);
    const prepared = await prepareImage(photo, codec({ width: 2000, height: 1500 }, { 'image/jpeg': 950_000 }).codec);
    expect(prepared).toEqual({ kind: 'kept', file: photo });
  });

  test('a source over 50 MB is refused before decoding', async () => {
    const huge = file('pano.jpg', 'image/jpeg', IMAGE_SOURCE_MAX_BYTES + 1);
    const fake = codec({ width: 20000, height: 4000 }, { 'image/jpeg': 1 });
    expect((await prepareImage(huge, fake.codec)).kind).toBe('tooLarge');
    expect(fake.encoded).toEqual([]);
  });

  test('a supported image the browser fails to decode still goes as it is', async () => {
    const photo = file('photo.jpg', 'image/jpeg', 2_000_000);
    expect(await prepareImage(photo, codec(null).codec)).toEqual({ kind: 'kept', file: photo });
  });
});

describe('receiveFiles', () => {
  /** A store and a composer input whose tiles settle in place, or go when refused. */
  function inbox() {
    const store = { error: null } as unknown as Store;
    const box = { input: {}, attachments: [] as Attachment[], placed() {}, replace() {}, settle(placeholder: Attachment, ready: Attachment | null) {
      box.attachments = ready ? box.attachments.map(item => item === placeholder ? ready : item) : box.attachments.filter(item => item !== placeholder);
    } };
    return { store, box };
  }
  const noImages = 'Antigravity takes no images: send the prompt without them.';

  test('an empty file stays inline even if marked for native range reads', async () => {
    const { store, box } = inbox();
    const call = vi.fn();
    Object.assign(store, { client: { call }, core: { features: { chunkedUploads: true } } });
    const native = vi.spyOn(nativeDrop, 'isNativeFile').mockReturnValue(true);
    try {
      await receiveFiles(store, [file('empty.txt', 'text/plain', 0)], box, null);
      expect(call).not.toHaveBeenCalled();
      expect(box.attachments).toEqual([{ name: 'empty.txt', mimeType: 'text/plain', kind: 'file', data: '' }]);
    } finally { native.mockRestore(); }
  });

  test('incognito drafts refuse large files before any bytes can reach disk', async () => {
    const { store, box } = inbox();
    const call = vi.fn();
    Object.assign(store, { client: { call }, core: { features: { chunkedUploads: true } }, draft: { incognito: true } });
    await receiveFiles(store, [file('archive.zip', 'application/zip', ATTACHMENT_MAX_BYTES + 1)], box, null);
    expect(call).not.toHaveBeenCalled();
    expect(store.error).toMatch(/incognito.*5.*10/i);
    expect(box.attachments).toEqual([]);
  });

  test('shared jobs name the inline limits and send no file bytes', async () => {
    const { store, box } = inbox();
    const call = vi.fn().mockRejectedValue(new RpcFailure({ code: -32000, message: 'refused', data: { inlineOnly: 'shared' } }));
    Object.assign(store, { client: { call }, core: { features: { chunkedUploads: true } }, openThread: { id: 'worker' } });
    await receiveFiles(store, [file('archive.zip', 'application/zip', ATTACHMENT_MAX_BYTES + 1)], box, null);
    expect(call).toHaveBeenCalledExactlyOnceWith('attachments.begin', expect.objectContaining({ threadId: 'worker' }));
    expect(store.error).toMatch(/shared job.*5.*10/i);
    expect(box.attachments).toEqual([]);
  });

  test('a full turn of reduced screenshots goes in, the next one is refused by name', async () => {
    const fake = codec({ width: 1179, height: 2556 }, { 'image/jpeg': 150_000, 'image/png': 1_500_000 });
    const shots = Array.from({ length: ATTACHMENTS_PER_TURN + 1 }, (_, at) => file(`IMG_${at}.PNG`, 'image/png', 3_000_000));
    const { store, box } = inbox();
    await receiveFiles(store, shots, box, null, fake.codec);
    expect(box.attachments).toHaveLength(ATTACHMENTS_PER_TURN);
    expect(box.attachments.every((one) => one.kind === 'image' && one.mimeType === 'image/jpeg')).toBe(true);
    expect(store.error).toBe(`A turn carries at most ${ATTACHMENTS_PER_TURN} files, so IMG_${ATTACHMENTS_PER_TURN}.PNG was left out.`);
  });

  test('a provider without images refuses them before any decoding, a PDF still goes', async () => {
    const fake = codec({ width: 100, height: 100 }, { 'image/jpeg': 10 });
    const { store, box } = inbox();
    await receiveFiles(store, [file('a.png', 'image/png', 10), file('notes.pdf', 'application/pdf', 10)], box, noImages, fake.codec);
    expect(store.error).toBe(noImages);
    expect(box.attachments.map((one) => one.name)).toEqual(['notes.pdf']);
    expect(fake.encoded).toEqual([]);
  });

  test('a provider without images still takes HEIC, BMP and TIFF as plain files', async () => {
    const fake = codec({ width: 100, height: 100 }, { 'image/jpeg': 10 });
    const { store, box } = inbox();
    await receiveFiles(store, [file('IMG_0042.HEIC', 'image/heic', 10), file('scan.bmp', 'image/bmp', 10), file('scan.tiff', 'image/tiff', 10)], box, noImages, fake.codec);
    expect(store.error).toBeNull();
    expect(box.attachments).toMatchObject([{ kind: 'file', name: 'IMG_0042.HEIC' }, { kind: 'file', name: 'scan.bmp' }, { kind: 'file', name: 'scan.tiff' }]);
    expect(fake.encoded).toEqual([]);
  });

  test('a source over 50 MB says so, with its weight', async () => {
    const { store, box } = inbox();
    await receiveFiles(store, [file('pano.jpg', 'image/jpeg', IMAGE_SOURCE_MAX_BYTES + 1)], box, null);
    expect(store.error).toContain('pano.jpg weighs');
    expect(box.attachments).toEqual([]);
  });

  test('an undecodable HEIC is attached as a file', async () => {
    const { store, box } = inbox();
    await receiveFiles(store, [file('IMG_0042.HEIC', 'image/heic', 1000)], box, null, codec(null).codec);
    expect(box.attachments).toMatchObject([{ kind: 'file', mimeType: 'image/heic', name: 'IMG_0042.HEIC' }]);
  });

  test('a file refused once read leaves its slot to the next one past the cap, from this intake or a later one', async () => {
    const { store, box } = inbox();
    const notes = Array.from({ length: ATTACHMENTS_PER_TURN }, (_, at) => file(`note-${at}.txt`, 'text/plain', 10));
    // The heavy ones show as tiles like the rest: only their reads say they are too big.
    const heavy = (name: string) => file(name, 'application/octet-stream', ATTACHMENT_MAX_BYTES + 1);
    const first = receiveFiles(store, [heavy('heavy-a.bin'), heavy('heavy-b.bin'), ...notes.slice(0, -1)], box, null);
    expect(box.attachments).toHaveLength(ATTACHMENTS_PER_TURN);
    // Dropped while the box is full of tiles still being read, it waits for the slot the second heavy one leaves.
    const second = receiveFiles(store, notes.slice(-1), box, null);
    await Promise.all([first, second]);
    expect(box.attachments.map(one => one.name)).toEqual(notes.map(one => one.name));
    expect(store.error).toContain('heavy-a.bin');
  });
});

describe('prepareImageAway', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.resetModules();
  });

  async function fakeImageWorker(fails = false) {
    vi.resetModules();
    const sent: { id: number; file: File }[] = [];
    const created = vi.fn();
    const terminated = vi.fn();
    class FakeWorker {
      onmessage: ((event: MessageEvent) => void) | null = null;
      onerror: ((event: Event) => void) | null = null;
      constructor() { created(); }
      postMessage(job: { id: number; file: File }) {
        sent.push(job);
        if (fails) { queueMicrotask(() => this.onerror?.(new Event('error', { cancelable: true }))); return; }
        queueMicrotask(() => this.onmessage?.({ data: { id: job.id, prepared: { kind: 'kept', file: job.file } } } as MessageEvent));
      }
      terminate() { terminated(); }
    }
    vi.stubGlobal('Worker', FakeWorker);
    vi.stubGlobal('OffscreenCanvas', class {});
    return { sent, created, terminated, module: await import('./image-prepare') };
  }

  test('terminates the idle image worker and spawns a fresh one on the next image', async () => {
    vi.useFakeTimers();
    const { sent, created, terminated, module } = await fakeImageWorker();
    const first = file('shot-1.png', 'image/png', 100);
    expect(await module.prepareImageAway(first)).toEqual({ kind: 'kept', file: first });
    expect(sent).toHaveLength(1);
    expect(created).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(WORKER_IDLE_MS);
    expect(terminated).toHaveBeenCalledOnce();
    const second = file('shot-2.png', 'image/png', 100);
    expect(await module.prepareImageAway(second)).toEqual({ kind: 'kept', file: second });
    expect(created).toHaveBeenCalledTimes(2);
    expect(sent).toHaveLength(2);
  });

  test('a worker that fails falls back to the page for that image and the next ones', async () => {
    const { sent, terminated, module } = await fakeImageWorker(true);
    const first = file('shot-1.png', 'image/png', 100);
    expect(await module.prepareImageAway(first)).toEqual({ kind: 'kept', file: first });
    expect(sent).toHaveLength(1);
    expect(terminated).toHaveBeenCalledOnce();
    const second = file('shot-2.png', 'image/png', 100);
    expect(await module.prepareImageAway(second)).toEqual({ kind: 'kept', file: second });
    expect(sent).toHaveLength(1);
  });
});
