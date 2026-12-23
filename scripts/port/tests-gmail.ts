/**
 * Google, as a mail test plays it on this machine. The core of `tests-harness.ts` knows only the true one: what it asks
 * there goes to the played one under its own names, and what comes back has the true names again.
 */

type Names = [string, string][];
let there: Names = [];

/** The core that starts next has its mailboxes at `address`. */
export function playGmail(address: string): void {
  const { origin } = new URL(address);
  there = [
    ['https://accounts.google.com/.well-known/oauth-authorization-server', `${origin}/.well-known/oauth-authorization-server/as`],
    ['https://gmailmcp.googleapis.com/mcp/v1', `${origin}/mcp`],
    ['https://accounts.google.com', `${origin}/as`],
    ['https://gmailmcp.googleapis.com', origin],
  ];
}

/** Each name as it is and as it stands in an address. */
const swap = (text: string, names: Names): string => names
  .flatMap(([from, to]) => [[from, to], [encodeURIComponent(from), encodeURIComponent(to)]] as Names)
  .reduce((now, [from, to]) => now.replaceAll(from, to), text);

const back = (text: string): string => swap(text, there.map(([name, played]) => [played, name]));

/** An answer of the core as a test reads it: it goes to the page of a sign-in, which must not be Google's own. */
export function asPlayed<T>(answer: T): T {
  return there.length === 0 || answer === undefined ? answer : JSON.parse(swap(JSON.stringify(answer), there)) as T;
}

/** What the played Google says to a request of the core, if that is for it. */
export async function askGmail(request: Request, fetchOf: typeof fetch): Promise<Response | undefined> {
  const asked = request.url.replace(/^http:/, 'https:');
  const to = swap(asked, there);
  if (to === asked) return undefined;
  const headers = new Headers(request.headers);
  headers.delete('host');
  headers.delete('content-length');
  const body = request.body === null ? undefined : swap(await request.text(), there);
  const said = await fetchOf(to, { method: request.method, headers, body, redirect: 'manual' });
  const kept = new Headers([...said.headers].map(([name, value]) => [name, back(value)]));
  kept.delete('content-length');
  kept.delete('content-encoding');
  return new Response([202, 204].includes(said.status) ? null : back(await said.text()), { status: said.status, headers: kept });
}
