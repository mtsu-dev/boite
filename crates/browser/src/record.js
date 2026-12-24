// Runs in a page of our own that nobody sees: draws the pictures of another page on a canvas, which the browser itself
// encodes. No machine needs an encoder of its own for it.
window.film = (() => {
  const HEAVY = 8 << 20;
  /// How long a first picture may take, in milliseconds.
  const PATIENCE = 10_000;
  let canvas, context, recorder, track, page, next, drawing, timer, video;
  let pieces = [], size = 0, frames = 0, since = 0, last = 0, reason = 'stopped', error;
  let end;
  const over = new Promise(resolve => { end = resolve; });

  const runs = () => recorder?.state === 'recording';
  /// An encoder that ends before its first picture loses all it was given, and the video would be empty.
  async function stop(why) {
    if (why) reason = why;
    for (const until = performance.now() + PATIENCE; !size && runs() && performance.now() < until;) {
      recorder.requestData();
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    if (runs()) recorder.stop();
    return over;
  }

  function paint() {
    const scale = Math.min(canvas.width / page.width, canvas.height / page.height);
    const [width, height] = [page.width * scale, page.height * scale];
    context.fillRect(0, 0, canvas.width, canvas.height);
    context.drawImage(page, (canvas.width - width) / 2, (canvas.height - height) / 2, width, height);
    track.requestFrame();
    last = performance.now();
  }

  /// Only the newest picture waits while one is drawn.
  async function draw() {
    while (next) {
      const text = next;
      next = null;
      const bytes = Uint8Array.fromBase64?.(text) ?? Uint8Array.from(atob(text), letter => letter.charCodeAt(0));
      const picture = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' })).catch(() => null);
      if (!picture) continue;
      page?.close();
      page = picture;
      if (runs()) { paint(); frames += 1; }
    }
    drawing = null;
  }

  async function show(picture) {
    if (recorder && !runs()) return false;
    next = picture;
    await (drawing ??= draw());
    return true;
  }

  function keep(piece, most) {
    if (!piece.size) return;
    if (size + piece.size > most - 4096) { stop('size'); return; }
    pieces.push(piece);
    size += piece.size;
    if (size > most - HEAVY) stop('size');
  }

  return {
    show, stop, over: () => over,
    takes: types => types.map(list => list.find(type => MediaRecorder.isTypeSupported(type)) ?? null),
    async start(first, width, height, type, rate, most) {
      canvas = Object.assign(document.createElement('canvas'), { width, height });
      context = canvas.getContext('2d');
      const stream = canvas.captureStream(0);
      [track] = stream.getVideoTracks();
      await show(first);
      if (!page) throw new Error('could not decode the first frame of the page');
      recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: rate });
      recorder.ondataavailable = event => keep(event.data, most);
      recorder.onerror = () => { error = 'The browser encoder failed'; stop('error'); };
      recorder.onstop = () => {
        clearInterval(timer);
        track.stop();
        video = new Blob(pieces, { type: 'video/mp4' });
        pieces = [];
        const durationMs = Date.now() - since;
        end({ bytes: video.size, durationMs, frames, reason, error, type: recorder.mimeType || type });
      };
      since = Date.now();
      recorder.start(500);
      paint();
      frames = 1;
      // A page that does not move sends no picture. The last one is drawn again, or the video would end with it.
      timer = setInterval(() => { if (runs() && performance.now() - last >= 1000) paint(); }, 250);
    },
    async read(offset, most) {
      const bytes = new Uint8Array(await video.slice(offset, offset + most).arrayBuffer());
      let text = '';
      for (let at = 0; at < bytes.length; at += 8192) text += String.fromCharCode(...bytes.subarray(at, at + 8192));
      return btoa(text);
    },
  };
})(); 0
