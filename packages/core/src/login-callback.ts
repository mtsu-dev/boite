/** The loopback address a sign-in comes back to, read from the agent's link or the pasted redirect. */

const LOOPBACK_HOSTS = new Set(['127.0.0.1', 'localhost', '[::1]', '::1']);

/** A loopback callback a phone or a remote client pasted back into Boite. Also an MCP server's sign-in (mcp/oauth.ts). */
export function loopbackCallback(text: string): URL | null {
  let parsed: URL;
  try {
    parsed = new URL(text.trim());
  } catch {
    return null;
  }
  if (parsed.protocol !== 'http:') return null;
  if (!LOOPBACK_HOSTS.has(parsed.hostname)) return null;
  return parsed;
}

/**
 * The loopback address the agent asked the sign-in page to come back to, read
 * out of the `redirect_uri` of the link the agent itself printed. Boite fetches
 * that address on the machine the core runs on, so it is the agent that decides
 * what gets fetched, never the pasted text.
 */
export function announcedCallback(loginUrl: string | null): URL | null {
  if (loginUrl === null) return null;
  let parsed: URL;
  try {
    parsed = new URL(loginUrl);
  } catch {
    return null;
  }
  const redirect = parsed.searchParams.get('redirect_uri') ?? parsed.searchParams.get('redirect_url');
  return redirect === null ? null : loopbackCallback(redirect);
}
