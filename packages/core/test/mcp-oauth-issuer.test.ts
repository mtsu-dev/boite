import { afterEach, expect, test } from 'bun:test';
import { discover } from '../src/mcp/oauth-protocol.ts';
import { rejection } from './settle.ts';

/*
 * The issuer check of the discovery. An issuer with no path is one URL with or
 * without its trailing slash: a protected resource may name
 * `https://accounts.google.com/` while the server's own metadata say
 * `https://accounts.google.com`. A path issuer still has to match exactly.
 */
let stop: (() => void) | null = null;
afterEach(() => { stop?.(); stop = null; });

function serve(named: (origin: string) => { resource: string; metadata: string; at: string }): string {
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch: request => {
      const url = new URL(request.url);
      const names = named(url.origin);
      if (request.method === 'POST' && url.pathname === '/mcp') {
        return new Response(null, { status: 401, headers: { 'www-authenticate': `Bearer resource_metadata="${url.origin}/.well-known/oauth-protected-resource/mcp"` } });
      }
      if (url.pathname === '/.well-known/oauth-protected-resource/mcp') {
        return Response.json({ resource: `${url.origin}/mcp`, authorization_servers: [names.resource] });
      }
      if (url.pathname === names.at) {
        return Response.json({
          issuer: names.metadata,
          authorization_endpoint: `${url.origin}/authorize`,
          token_endpoint: `${url.origin}/token`,
          code_challenge_methods_supported: ['S256'],
          authorization_response_iss_parameter_supported: true,
        });
      }
      return new Response(null, { status: 404 });
    },
  });
  stop = () => void server.stop(true);
  return `http://127.0.0.1:${server.port}/mcp`;
}

test('an origin issuer named with a trailing slash matches its metadata without one, and keeps the metadata\'s name', async () => {
  const mcpUrl = serve(origin => ({ resource: `${origin}/`, metadata: origin, at: '/.well-known/oauth-authorization-server' }));
  const found = await discover(mcpUrl, new AbortController().signal);
  // The name the server gives itself is the one its `iss` parameter carries.
  expect(found.authServer.issuer).toBe(new URL(mcpUrl).origin);
  expect(found.authServer.authorizationEndpoint).toBe(`${new URL(mcpUrl).origin}/authorize`);
});

test('an origin issuer named without a slash matches its metadata with one', async () => {
  const mcpUrl = serve(origin => ({ resource: origin, metadata: `${origin}/`, at: '/.well-known/oauth-authorization-server' }));
  const found = await discover(mcpUrl, new AbortController().signal);
  expect(found.authServer.issuer).toBe(`${new URL(mcpUrl).origin}/`);
});

test('a path issuer must match exactly, and another origin is refused', async () => {
  const pathMismatch = serve(origin => ({ resource: `${origin}/as`, metadata: `${origin}/as/`, at: '/.well-known/oauth-authorization-server/as' }));
  expect(String((await rejection(discover(pathMismatch, new AbortController().signal))).reason)).toContain('another issuer');
  stop?.();
  const elsewhere = serve(origin => ({ resource: `${origin}/`, metadata: 'http://127.0.0.2', at: '/.well-known/oauth-authorization-server' }));
  expect(String((await rejection(discover(elsewhere, new AbortController().signal))).reason)).toContain('another issuer');
});
