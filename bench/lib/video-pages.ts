/**
 * The two pages `bench/server-browser-video.ts` serves besides the made-up
 * sites: the encoder, a tab of the server's own Chromium that turns the page
 * into encoded video with WebCodecs, and the viewer, a tab of another hidden
 * Chrome that decodes and draws it. Each talks to the bench on a websocket of
 * its own (`/enc`, `/view`); the bench carries the chunks from one to the
 * other as the core would.
 *
 * Wire formats, little-endian float64 headers:
 *   bench -> encoder   [srcAt, seq] + JPEG                          (screencast feed)
 *   encoder -> bench   [timestamp, srcAt, inputAt, encodedAt, key] + chunk
 *   bench -> viewer    [kind, timestamp, srcAt, inputAt, encodedAt, relayAt] + payload
 *                      kind: 0 JPEG, 1 key chunk, 2 delta chunk
 */

/** The title the page under test takes, which `--auto-select-tab-capture-source-by-title` picks for a tab capture. */
export const SOURCE_TITLE = 'boite-video-source';

/** Scrolls the page by two CSS pixels a frame, from the top again at the end. */
export const SCROLL = `(() => { const step = () => { scrollBy(0, 2); if (scrollY + innerHeight >= document.documentElement.scrollHeight - 1) scrollTo(0, 0); requestAnimationFrame(step); }; requestAnimationFrame(step); return true; })()`;

/** A dark theme laid over a light page (`--theme dark`): light text on a dark ground is where chroma subsampling shows. */
export const DARK = 'html,body{background:#15171c!important;color:#c8ccd4!important}h1,h2,h3,th{color:#e6e9ef!important;background:transparent!important}td,li{border-color:#2a2e36!important}';

export const ENCODER_HTML = `<!doctype html><meta charset=utf-8><title>encoder</title><style>html{background:#111;color:#ccc;font:14px system-ui}</style><p>encoder</p><script>
const fresh = () => ({ frames: 0, dropped: 0, scaled: 0, read: 0, skipped: 0, gaps: [], chunks: 0, bytes: 0, keys: 0, keyBytes: 0, encodeMs: [], errors: [], configured: null, capture: null });
const E = window.__enc = { ws: null, encoder: null, scaler: null, pending: null, keyMs: 4000, lastKey: -Infinity, meta: new Map(), t0: performance.now(), stats: fresh(), track: null, reader: null };
const fail = e => { if (E.stats.errors.length < 20) E.stats.errors.push(String(e && e.message || e)); };
E.open = () => new Promise((resolve, reject) => {
  const ws = new WebSocket('ws://' + location.host + '/enc'); ws.binaryType = 'arraybuffer';
  ws.onopen = () => resolve(true); ws.onerror = () => reject(new Error('the encoder socket failed'));
  ws.onmessage = e => { if (typeof e.data !== 'string') void E.jpeg(e.data); };
  E.ws = ws;
});
/** Each config with \`supported\`, and which members Chromium read back (an unknown one is dropped). */
E.supported = async configs => {
  const out = [];
  for (const config of configs) {
    try { const r = await VideoEncoder.isConfigSupported(config); out.push({ codec: config.codec, hw: config.hardwareAcceleration, supported: !!r.supported, read: Object.keys(r.config || {}) }); }
    catch (e) { out.push({ codec: config.codec, hw: config.hardwareAcceleration, supported: false, error: String(e && e.message || e) }); }
  }
  return out;
};
function output(chunk) {
  const m = E.meta.get(chunk.timestamp) || { srcAt: 0, inputAt: 0 }; E.meta.delete(chunk.timestamp);
  const now = Date.now(), buf = new ArrayBuffer(40 + chunk.byteLength), h = new Float64Array(buf, 0, 5);
  h[0] = chunk.timestamp; h[1] = m.srcAt; h[2] = m.inputAt; h[3] = now; h[4] = chunk.type === 'key' ? 1 : 0;
  chunk.copyTo(new Uint8Array(buf, 40));
  const s = E.stats; s.chunks++; s.bytes += chunk.byteLength; if (m.inputAt && s.encodeMs.length < 5000) s.encodeMs.push(now - m.inputAt);
  if (chunk.type === 'key') { s.keys++; s.keyBytes += chunk.byteLength; }
  if (E.ws && E.ws.readyState === 1) E.ws.send(buf);
}
function configure() {
  const config = E.pending;
  E.encoder = new VideoEncoder({ output, error: fail });
  E.encoder.configure(config);
  E.stats.configured = { codec: config.codec, width: config.width, height: config.height, bitrate: config.bitrate, hw: config.hardwareAcceleration };
}
/** Encodes a frame unless the encoder already holds more than two: a realtime stream drops rather than queues. */
E.encode = (frame, srcAt) => {
  if (!E.pending) { frame.close(); return; }
  if (!E.encoder) { try { configure(); } catch (e) { fail(e); E.pending = null; frame.close(); return; } }
  const encoder = E.encoder; E.stats.frames++;
  if (encoder.state !== 'configured' || encoder.encodeQueueSize > 2) { E.stats.dropped++; frame.close(); return; }
  // A frame of another size (the page before its size took, a still) is drawn to the configured one.
  const { width, height } = E.pending;
  if (frame.displayWidth !== width || frame.displayHeight !== height) {
    if (!E.scaler || E.scaler.canvas.width !== width || E.scaler.canvas.height !== height) E.scaler = new OffscreenCanvas(width, height).getContext('2d');
    E.scaler.drawImage(frame, 0, 0, width, height);
    const sized = new VideoFrame(E.scaler.canvas, { timestamp: frame.timestamp }); frame.close(); frame = sized; E.stats.scaled++;
  }
  const now = Date.now(), key = now - E.lastKey >= E.keyMs;
  if (key) E.lastKey = now;
  E.meta.set(frame.timestamp, { srcAt, inputAt: now });
  if (E.meta.size > 300) E.meta.delete(E.meta.keys().next().value);
  try { encoder.encode(frame, { keyFrame: key }); } catch (e) { fail(e); }
  frame.close();
};
E.start = (config, keyMs) => { E.stop(); E.stats = fresh(); E.pending = config; E.keyMs = keyMs; E.lastKey = -Infinity; E.meta.clear(); return true; };
/** The screencast feed: a JPEG the bench forwards, decoded, at the configured size, into a frame. */
E.jpeg = async data => {
  const srcAt = new Float64Array(data, 0, 1)[0];
  try {
    const bitmap = await createImageBitmap(new Blob([new Uint8Array(data, 16)], { type: 'image/jpeg' }));
    const frame = new VideoFrame(bitmap, { timestamp: Math.round((performance.now() - E.t0) * 1000) });
    bitmap.close();
    E.encode(frame, srcAt);
  } catch (e) { fail(e); }
  if (E.ws && E.ws.readyState === 1) E.ws.send('ack');
};
/** The tab feed: the page's tab captured without any JPEG, frame by frame from its track. */
E.capture = async (width, height, fps) => {
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: { width: { max: width }, height: { max: height }, frameRate: { max: fps } }, audio: false, preferCurrentTab: false, selfBrowserSurface: 'exclude', surfaceSwitching: 'exclude' });
  const track = stream.getVideoTracks()[0]; E.track = track;
  if (typeof MediaStreamTrackProcessor !== 'function') { track.stop(); throw new Error('this browser has no MediaStreamTrackProcessor in a page'); }
  const reader = new MediaStreamTrackProcessor({ track }).readable.getReader(); E.reader = reader;
  let last = -Infinity; E.lastRead = 0;
  void (async () => { try { for (;;) { const { value, done } = await reader.read(); if (done) return;
    // The track's frame rate is a ceiling Chromium does not always keep: frames closer than the rate allows are dropped here.
    E.stats.read++; const now = performance.now(); if (E.lastRead && now - E.lastRead > 150 && E.stats.gaps.length < 20) E.stats.gaps.push([Math.round(Date.now() - (now - E.lastRead)), Math.round(now - E.lastRead)]); E.lastRead = now; if (now - last < 1000 / fps - 4) { E.stats.skipped++; value.close(); continue; } last = now;
    E.encode(value, Date.now()); } } catch (e) { if (E.reader === reader) fail(e); } })();
  const s = track.getSettings();
  E.stats.capture = { width: s.width, height: s.height, frameRate: s.frameRate, surface: s.displaySurface };
  return E.stats.capture;
};
/** Ends the capture and the encoder; answers what this run did. */
E.stop = () => {
  const reader = E.reader, track = E.track; E.reader = null; E.track = null;
  try { if (reader) void reader.cancel().catch(() => {}); } catch {}
  try { if (track) track.stop(); } catch {}
  try { if (E.encoder && E.encoder.state !== 'closed') E.encoder.close(); } catch {}
  E.encoder = null; E.pending = null;
  return E.stats;
};
</script>`;

export const VIEWER_HTML = `<!doctype html><meta charset=utf-8><title>viewer</title><style>html,body{margin:0;background:#15171c;color:#c8ccd4;font:13px system-ui}canvas{display:block;margin:8px}</style><canvas id=c width=2 height=2></canvas><script>
const PALETTE = [[0,0,0],[255,255,255],[255,0,0],[0,192,0],[0,0,255],[255,255,0],[0,255,255],[255,0,255],[255,128,0],[128,0,255],[128,128,128],[0,96,96]];
const canvas = document.getElementById('c'), ctx = canvas.getContext('2d', { alpha: false });
const probe = new OffscreenCanvas(4, 4).getContext('2d', { willReadFrequently: true });
const V = window.__view = { ws: null, mode: null, decoder: null, meta: new Map(), rows: [], arrivals: [], waiting: null, busy: false, errors: [] };
const fail = e => { if (V.errors.length < 20) V.errors.push(String(e && e.message || e)); };
/** The palette index of a square of the page's witness (\`server-browser-pages.ts\`), read from a 4x4 sample. */
const colour = (image, x, y, r) => {
  probe.clearRect(0, 0, 4, 4); probe.drawImage(image, x - r, y - r, 2 * r, 2 * r, 0, 0, 4, 4);
  const d = probe.getImageData(1, 1, 2, 2).data; let red = 0, green = 0, blue = 0;
  for (let i = 0; i < 16; i += 4) { red += d[i]; green += d[i + 1]; blue += d[i + 2]; }
  red /= 4; green /= 4; blue /= 4; let best = 0, bestD = Infinity;
  PALETTE.forEach(([pr, pg, pb], i) => { const dist = (pr - red) ** 2 + (pg - green) ** 2 + (pb - blue) ** 2; if (dist < bestD) { bestD = dist; best = i; } });
  return best;
};
function show(image, width, height, m) {
  const decodedAt = Date.now();
  if (canvas.width !== width || canvas.height !== height) { canvas.width = width; canvas.height = height; }
  ctx.drawImage(image, 0, 0);
  const r = Math.max(1, Math.round(width * 0.008)), w = colour(image, width * 0.035, width * 0.035, r) * 12 + colour(image, width * 0.09, width * 0.035, r);
  V.rows.push(Object.assign({}, m, { decodedAt, w, width, height }));
  if (V.rows.length > 20000) V.rows.splice(0, 10000);
}
V.open = () => new Promise((resolve, reject) => {
  const ws = new WebSocket('ws://' + location.host + '/view'); ws.binaryType = 'arraybuffer';
  ws.onopen = () => resolve(true); ws.onerror = () => reject(new Error('the viewer socket failed'));
  ws.onmessage = e => { if (typeof e.data !== 'string') V.frame(e.data); };
  V.ws = ws;
});
V.reset = () => {
  try { if (V.decoder && V.decoder.state !== 'closed') V.decoder.close(); } catch {}
  V.decoder = null; V.mode = null; V.meta.clear(); V.rows = []; V.arrivals = []; V.waiting = null; V.errors = [];
  return true;
};
V.configure = config => {
  V.reset(); V.mode = config.mode;
  if (config.mode !== 'video') return true;
  V.decoder = new VideoDecoder({ output: frame => { const m = V.meta.get(frame.timestamp) || {}; V.meta.delete(frame.timestamp); show(frame, frame.displayWidth, frame.displayHeight, m); frame.close(); }, error: fail });
  V.decoder.configure({ codec: config.codec, optimizeForLatency: true, hardwareAcceleration: config.hw });
  return true;
};
V.supported = async configs => {
  const out = [];
  for (const config of configs) { try { const r = await VideoDecoder.isConfigSupported(config); out.push({ codec: config.codec, hw: config.hardwareAcceleration, supported: !!r.supported }); } catch (e) { out.push({ codec: config.codec, hw: config.hardwareAcceleration, supported: false, error: String(e && e.message || e) }); } }
  return out;
};
/** JPEG as the UI does it: acknowledged on arrival, one decode at a time, only the newest waiting. A chunk goes to the decoder in order. */
V.frame = buf => {
  const h = new Float64Array(buf, 0, 6), arrivedAt = Date.now(), payload = new Uint8Array(buf, 48);
  const m = { kind: h[0], ts: h[1], srcAt: h[2], inputAt: h[3], encodedAt: h[4], relayAt: h[5], arrivedAt, bytes: payload.byteLength };
  V.arrivals.push({ at: arrivedAt, bytes: payload.byteLength, kind: h[0] }); if (V.arrivals.length > 20000) V.arrivals.splice(0, 10000);
  if (V.mode === 'jpeg') { V.ws.send('{"type":"ack"}'); V.waiting = { payload, m }; if (!V.busy) void V.next(); return; }
  if (!V.decoder || V.decoder.state !== 'configured') return;
  V.meta.set(m.ts, m); if (V.meta.size > 300) V.meta.delete(V.meta.keys().next().value);
  try { V.decoder.decode(new EncodedVideoChunk({ type: m.kind === 1 ? 'key' : 'delta', timestamp: m.ts, data: payload })); } catch (e) { fail(e); }
};
V.next = async () => {
  V.busy = true;
  while (V.waiting) {
    const { payload, m } = V.waiting; V.waiting = null;
    try { const bitmap = await createImageBitmap(new Blob([payload], { type: 'image/jpeg' })); show(bitmap, bitmap.width, bitmap.height, m); bitmap.close(); } catch (e) { fail(e); }
  }
  V.busy = false;
};
V.collect = (t0, t1) => ({ rows: V.rows.filter(r => r.decodedAt >= t0 && r.decodedAt <= t1), arrivals: V.arrivals.filter(a => a.at >= t0 && a.at <= t1), errors: V.errors, queue: V.decoder ? V.decoder.decodeQueueSize : 0 });
V.png = () => canvas.toDataURL('image/png');
</script>`;
