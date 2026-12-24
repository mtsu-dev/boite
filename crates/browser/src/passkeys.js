// Runs in each document before its own scripts, as the extension of a password manager does. A page that asks for a
// passkey waits here for whoever answers it: a browser with no window shows nobody the dialog of one. What it asks and
// what it is answered goes through a channel that only who knows `key` is given.
(key, backstop) => {
  const store = globalThis.navigator?.credentials;
  if (!store || window !== window.top || typeof CredentialsContainer !== 'function') return;
  // A page can replace all of these later.
  const [apply, Refusal, write, parse] = [Reflect.apply, DOMException, JSON.stringify, JSON.parse];
  const [later, never, letter, encode] = [setTimeout, clearTimeout, String.fromCharCode, btoa];
  const [GOES, UNHEARD, ALLOWED] = [15000, 5000, 64];
  const asked = new Map(), queue = [];
  let count = 0, waiter = null;

  const refusal = () => new Refusal('The operation either timed out or was not allowed. See: https://www.w3.org/TR/webauthn-2/#sctn-privacy-considerations-client.', 'NotAllowedError');
  const text = value => String(value ?? '').slice(0, 256);
  const heard = n => { const one = asked.get(n); if (one) { one.heard = true; never(one.unheard); } };

  function tell(message) {
    if (!waiter) {
      if (queue.length < 32) queue.push(write(message));
      return;
    }
    const wakes = waiter;
    waiter = null;
    wakes(write(message));
    if (message.kind) heard(message.n);
  }

  function base64(source) {
    const bytes = ArrayBuffer.isView(source) ? new Uint8Array(source.buffer, source.byteOffset, source.byteLength) : new Uint8Array(source);
    let letters = '';
    for (let at = 0; at < bytes.length && at < 1024; at++) letters += letter(bytes[at]);
    return encode(letters).replace(/[+]/g, '-').replace(/[/]/g, '_').replace(/=+$/, '');
  }

  function forget(n) {
    const one = asked.get(n);
    if (!one) return null;
    asked.delete(n);
    never(one.timer);
    never(one.unheard);
    one.signal?.removeEventListener('abort', one.aborts);
    return one;
  }
  const refuse = (n, why) => { const one = forget(n); one?.reject(why); return !!one; };

  const channel = {
    next() {
      const text = queue.shift();
      if (text !== undefined) {
        const message = parse(text);
        if (message.kind) heard(message.n);
        return Promise.resolve(text);
      }
      waiter?.(null);
      return new Promise(resolve => { waiter = resolve; });
    },
    async answer(n, goes) {
      const one = asked.get(n);
      if (!one || one.goes) return { ok: false, error: 'gone' };
      if (!goes) { refuse(n, refusal()); return { ok: true }; }
      one.goes = new AbortController();
      never(one.timer);
      let late = false;
      const limit = later(() => { late = true; one.goes.abort(); }, GOES);
      try {
        const options = { ...one.options, ...one.narrowed && { publicKey: one.narrowed }, signal: one.goes.signal };
        const credential = await apply(one.target, store, [options]);
        forget(n)?.resolve(credential);
        return { ok: true, id: credential?.id };
      } catch (error) {
        refuse(n, late ? refusal() : error);
        return { ok: false, error: late ? 'TimeoutError' : String(error?.name) };
      } finally {
        never(limit);
      }
    },
  };

  /// What is asked, as the core is told of it, and the options it goes on with.
  function read(kind, publicKey, n) {
    const timeout = Number(publicKey.timeout);
    const told = { n, kind, origin: location.origin, timeoutMs: timeout > 0 ? Math.max(timeout, 10000) : 0 };
    if (kind === 'get') {
      told.rpId = text(publicKey.rpId || location.hostname);
      told.allowed = Array.from(publicKey.allowCredentials ?? [], one => base64(one.id)).slice(0, ALLOWED);
      return { told };
    }
    const { rp = {}, user = {} } = publicKey;
    Object.assign(told, {
      rpId: text(rp.id || location.hostname), rpName: text(rp.name),
      user: { name: text(user.name), displayName: text(user.displayName) },
    });
    // A password manager keeps ES256 keys: one is made where the site takes it.
    const kept = Array.from(publicKey.pubKeyCredParams ?? []).filter(one => one?.alg === -7);
    return { told, narrowed: kept.length ? { ...publicKey, pubKeyCredParams: kept } : undefined };
  }

  function ask(kind, target, options) {
    const n = ++count, { signal } = options;
    const { told, narrowed } = read(kind, options.publicKey, n);
    return new Promise((resolve, reject) => {
      const one = { target, options, narrowed, resolve, reject, signal };
      one.aborts = () => {
        if (one.goes) one.goes.abort(signal.reason);
        else if (refuse(n, signal.reason)) tell({ n, gone: true });
      };
      signal?.addEventListener('abort', one.aborts);
      const most = Math.min(told.timeoutMs || backstop, backstop);
      one.timer = later(() => { if (!one.goes && refuse(n, refusal())) tell({ n, gone: true }); }, most);
      // A core that never took the channel leaves it to Chrome, which refuses it at once.
      one.unheard = later(() => {
        if (one.heard || !forget(n)) return;
        const at = queue.findIndex(text => parse(text).n === n);
        if (at >= 0) queue.splice(at, 1);
        apply(target, store, [options]).then(resolve, reject);
      }, UNHEARD);
      asked.set(n, one);
      tell(told);
    });
  }

  for (const kind of ['get', 'create']) {
    CredentialsContainer.prototype[kind] = new Proxy(CredentialsContainer.prototype[kind], {
      apply(target, self, args) {
        const [options, word] = args;
        if (kind === 'get' && options === undefined && word === key) return channel;
        const waits = self === store && typeof options?.publicKey === 'object' && options.publicKey
          && options.mediation !== 'conditional' && !options.signal?.aborted;
        if (!waits) return apply(target, self, args);
        if (asked.size) return Promise.reject(new Refusal('A request is already pending.', 'NotAllowedError'));
        try { return ask(kind, target, options); } catch { return apply(target, self, args); }
      },
    });
  }
}
