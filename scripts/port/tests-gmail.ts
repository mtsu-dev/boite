/**
 * Google, as a mail test plays it on this machine. The core of `tests-harness.ts` knows only the true one: what it asks
 * there goes to the played one under its own names, and what comes back has the true names again.
 */

type Names = [string, string][];
const SIGN_IN = 'https://accounts.google.com';
const DOOR = '/google';
let there: Names = [];
let shown: Names = [];

/** The core that starts next has its mailboxes at `address`. The page of a sign-in is behind a door of `web`. */
export function playGmail(address: string, web: string): void {
  const { origin } = new URL(address);
  there = [
    [`${SIGN_IN}/.well-known/oauth-authorization-server`, `${origin}/.well-known/oauth-authorization-server/as`],
    ['https://gmailmcp.googleapis.com/mcp/v1', `${origin}/mcp`],
    [SIGN_IN, `${origin}/as`],
    ['https://gmailmcp.googleapis.com', origin],
  ];
  shown = [[SIGN_IN, `${web}${DOOR}`], ...there.slice(1, 2)];
}

/** Each name as it is and as it stands in an address. */
const swap = (text: string, names: Names): string => names
  .flatMap(([from, to]) => [[from, to], [encodeURIComponent(from), encodeURIComponent(to)]] as Names)
  .reduce((now, [from, to]) => now.replaceAll(from, to), text);

const back = (text: string): string => swap(text, there.map(([name, played]) => [played, name]));

/** An answer of the core as a test reads it: it goes to the page of a sign-in, which must not be Google's own. */
export function asPlayed<T>(answer: T): T {
  return shown.length === 0 || answer === undefined ? answer : JSON.parse(swap(JSON.stringify(answer), shown)) as T;
}

/** What the played Google says to a request of the core, or of the browser of a person, if that is for it. */
export async function askGmail(request: Request, fetchOf: typeof fetch): Promise<Response | undefined> {
  const { pathname, search } = new URL(request.url);
  const isPage = pathname.startsWith(`${DOOR}/`);
  const asked = isPage ? `${SIGN_IN}${pathname.slice(DOOR.length)}${search}` : request.url.replace(/^http:/, 'https:');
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
