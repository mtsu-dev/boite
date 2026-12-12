/*
 * The address a sign-in page comes back to: `http://127.0.0.1:<port>/callback`
 * on the core's machine, open from the start of one sign-in to its end or
 * its deadline. Only that path answers; any other request gets a 404.
 */

/** What the page that came back is told. */
export type CallbackOutcome = 'connected' | 'failed' | 'stray';

export interface CallbackListener { port: number; redirectUri: string; close(): void }

const PAGES: Record<CallbackOutcome, { status: number; title: string; body: string }> = {
  connected: { status: 200, title: 'Connected', body: 'Boite is connected. You can close this tab and go back to Boite.' },
  failed: { status: 400, title: 'Sign-in failed', body: 'The sign-in did not complete. Go back to Boite to see why and try again.' },
  stray: { status: 400, title: 'Sign-in not found', body: 'This page does not belong to a sign-in in progress in Boite. Start again from Boite.' },
};

function page(outcome: CallbackOutcome): Response {
  const { status, title, body } = PAGES[outcome];
  const html = `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Boite · ${title}</title>`
    + '<style>body{font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:15vh auto;padding:0 1.5rem}</style>'
    + `<h1>${title}</h1><p>${body}</p></html>`;
  return new Response(html, {
    status,
    headers: {
      'content-type': 'text/html; charset=utf-8',
      'cache-control': 'no-store',
      'referrer-policy': 'no-referrer',
      'content-security-policy': "default-src 'none'; style-src 'unsafe-inline'",
    },
  });
}

/**
 * Listens on `preferredPort` when it is free, else on a port the system picks;
 * a `pinned` port, which an owner's client names in its redirect address, or
 * not at all (EADDRINUSE).
 * `onCallback` never throws: it says what the page shows.
 */
export function listenForCallback(preferredPort: number | undefined, onCallback: (url: URL) => Promise<CallbackOutcome>, pinned = false): CallbackListener {
  const serve = (port: number) => Bun.serve({
    hostname: '127.0.0.1',
    port,
    development: false,
    fetch: async request => {
      const url = new URL(request.url);
      if (request.method !== 'GET' || url.pathname !== '/callback') return new Response('Not found', { status: 404 });
      return page(await onCallback(url).catch((): CallbackOutcome => 'failed'));
    },
  });
  let server: ReturnType<typeof serve>;
  if (pinned && preferredPort !== undefined) server = serve(preferredPort);
  else try { server = serve(preferredPort ?? 0); } catch { server = serve(0); }
  const port = server.port!;
  // Closing lets the page being answered finish, and takes no new request.
  return { port, redirectUri: `http://127.0.0.1:${port}/callback`, close: () => { void server.stop(); } };
}
