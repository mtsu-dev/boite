import { markFeature, VIEW_CONTENT_POLICY, VIEW_SANDBOX, type PanelApp, type ViewTheme } from '@boite/contracts';

markFeature('boite-feature:panel-apps');

export function snapshot(app: PanelApp, theme: ViewTheme) {
  const sources = Object.fromEntries(app.sources.filter(s => s.approved && s.value !== undefined).map(s => [s.id, s.value]));
  return { state: app.state, stateVersion: app.stateVersion, sources, theme };
}

/** Serialized into the opaque document. The port carries snapshots and one versioned save at a time. */
function bootstrap(initial: ReturnType<typeof snapshot>) {
  const channel = new MessageChannel();
  const port = channel.port1;
  let current = initial;
  let pending: { resolve: () => void; reject: (error: Error) => void } | undefined;
  const subscribers = new Set<() => void>();
  function paint() {
    const style = document.documentElement.style;
    style.colorScheme = current.theme.scheme;
    for (const [key, value] of Object.entries(current.theme.vars)) style.setProperty(key, value);
  }
  paint();
  Object.defineProperty(window, 'boiteApp', { value: Object.freeze({
    get state() { return current.state; },
    get sources() { return current.sources; },
    save(state: unknown) {
      if (pending) return Promise.reject(new Error('Await the previous save first'));
      return new Promise<void>((resolve, reject) => {
        port.postMessage({ type: 'save', stateVersion: current.stateVersion, json: JSON.stringify(state) });
        pending = { resolve, reject };
      });
    },
    subscribe(callback: () => void) {
      subscribers.add(callback);
      return () => subscribers.delete(callback);
    },
  }) });
  port.onmessage = ({ data }) => {
    if (data.type === 'error') {
      pending?.reject(new Error('Save refused. Read the latest state before retrying.'));
      pending = undefined;
      return;
    }
    if (data.type === 'saved') {
      pending?.resolve();
      pending = undefined;
    }
    if (data.snapshot.stateVersion < current.stateVersion) return;
    current = data.snapshot;
    paint();
    for (const callback of subscribers) callback();
  };
  parent.postMessage('panel-port', '*', [channel.port2]);
}

/**
 * The outer document's frame-src also applies to navigations of its child.
 * An opaque page alone can otherwise navigate itself despite connect-src.
 * Transfer a port once. Neither document gets a handle to the client's RPC.
 */
export function panelDocument(app: PanelApp, theme: ViewTheme): string {
  const policy = `<meta http-equiv="Content-Security-Policy" content="${VIEW_CONTENT_POLICY}; frame-src 'none'; worker-src 'none'; connect-src 'none'"><meta name="referrer" content="no-referrer">`;
  const json = JSON.stringify(snapshot(app, theme)).replaceAll('<', '\\u003c');
  const page = `<!doctype html>${policy}<style>body{color:var(--color-foreground);font:var(--text-base) var(--font-sans)}</style><script>(${bootstrap.toString()})(${json})</script>${app.html}`;
  const escaped = page.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;');
  return `<!doctype html>${policy}<style>body{margin:0}iframe{display:block;width:100%;height:100vh;border:0}</style>
<script>
function handoff(event) {
  if (event.source !== document.querySelector('iframe')?.contentWindow || event.data !== 'panel-port' || event.ports.length !== 1) return;
  removeEventListener('message', handoff);
  parent.postMessage('panel-port', '*', [event.ports[0]]);
}
addEventListener('message', handoff);
</script><iframe title="App" sandbox="${VIEW_SANDBOX}" referrerpolicy="no-referrer" srcdoc="${escaped}"></iframe>`;
}
