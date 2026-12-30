import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { GMAIL_MCP_URL, type ClientLink, type McpServer } from '@boite/contracts';
import { FakeClient } from '../lib/fake-client';
import { setLocaleSetting } from '../lib/i18n.svelte';
import { Store } from '../lib/store.svelte';
import McpConnect from './McpConnect.svelte';

let cleanup: (() => void) | null = null;
afterEach(() => { cleanup?.(); cleanup = null; document.body.innerHTML = ''; vi.restoreAllMocks(); });
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const text = (selector: string) => document.querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim() ?? null;
const type = (selector: string, value: string) => {
  const input = document.querySelector<HTMLInputElement>(selector)!;
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
};

async function gmail(endpointUrl?: string, link: ClientLink | null = 'encrypted', listed?: ClientLink): Promise<{ client: FakeClient; store: Store; server: McpServer }> {
  const client = new FakeClient({ delayMs: 0, link });
  const store = new Store();
  store.attach(client);
  await store.connect();
  if (endpointUrl) { store.localCore = false; store.endpointUrl = endpointUrl; }
  const server = await client.call('mcp.save', { name: 'Gmail', transport: 'http', url: GMAIL_MCP_URL, enabled: true, scope: 'global', projectIds: [], oauth: {} });
  // Google registers no client: the first Connect asks for the owner's.
  await client.call('mcp.oauth.start', { id: server.id });
  const view = mount(McpConnect, { target: document.body, props: { store, server, ...(listed ? { link: listed } : {}) } });
  cleanup = () => unmount(view);
  await vi.waitFor(() => expect(document.querySelector('[data-testid=mcp-sign-in-client-id]')).not.toBeNull());
  return { client, store, server };
}

test('a server that takes no client without its secret asks for it: no Optional, and Connect waits for it', async () => {
  await gmail();
  expect(text('label[for$="-secret"]')).toBe('Client secret');
  type('[data-testid=mcp-sign-in-client-id]', 'owner.apps.googleusercontent.com');
  expect(document.querySelector<HTMLButtonElement>('[data-testid=mcp-sign-in-connect]')!.disabled).toBe(true);
  type('[data-testid=mcp-sign-in-client-secret]', 'secret');
  expect(document.querySelector<HTMLButtonElement>('[data-testid=mcp-sign-in-connect]')!.disabled).toBe(false);
  await settle();
});

test.each([
  ['private', undefined, 'someone on your network', false], ['plain', undefined, 'encrypted connection', true], [null, 'plain', 'encrypted connection', true],
] as const)('over a link said %s by the hello and %s by the list, the client form says who could read the secret, and sends none from outside', async (link, listed, says, stays) => {
  await gmail(undefined, link, listed);
  expect(text('[data-testid=link-note]')).toContain(says);
  type('[data-testid=mcp-sign-in-client-id]', 'owner.apps.googleusercontent.com');
  type('[data-testid=mcp-sign-in-client-secret]', 'secret');
  expect(document.querySelector<HTMLButtonElement>('[data-testid=mcp-sign-in-connect]')!.disabled).toBe(stays);
});

test('the client form links its walkthrough, a refusal reads in the app\'s language, and a sign-in started elsewhere clears it', async () => {
  const { client, server } = await gmail();
  expect(document.querySelector<HTMLAnchorElement>('[data-testid=mcp-sign-in-guide]')!.href).toMatch(/docs\/mail-trigger\.md#create-your-own-google-client$/);
  await setLocaleSetting('fr');
  try {
    // A client without its secret, as an older form or another device may send it.
    const refused = await client.call('mcp.oauth.start', { id: server.id, client: { id: 'owner.apps.googleusercontent.com' } }).catch((cause: unknown) => cause);
    expect(String(refused)).toContain('needs a client secret');
    type('[data-testid=mcp-sign-in-client-id]', 'owner.apps.googleusercontent.com');
    vi.spyOn(client, 'call').mockImplementationOnce(() => Promise.reject(refused));
    document.querySelector<HTMLFormElement>('form.client')!.requestSubmit();
    await vi.waitFor(() => expect(text('[data-testid=mcp-sign-in-error]')).toBe('Gmail demande aussi le secret client : saisissez-le, puis choisissez Connecter.'));
    // The same sign-in, started from a Mail trigger's form, moves the row to pending: the old refusal goes.
    await client.call('mcp.oauth.start', { id: server.id, client: { id: 'owner.apps.googleusercontent.com', secret: 'secret' } });
    await vi.waitFor(() => expect(document.querySelector<HTMLElement>('[data-testid=mcp-sign-in]')!.dataset.state).toBe('pending'));
    await settle();
    expect(document.querySelector('[data-testid=mcp-sign-in-error]')).toBeNull();
  } finally { await setLocaleSetting('en'); }
});

test('a pending sign-in names its paste field above it, and a device away from the core says to paste the address back', async () => {
  const { client, server } = await gmail('wss://boite.example.ts.net/');
  await client.call('mcp.oauth.start', { id: server.id, client: { id: 'owner.apps.googleusercontent.com', secret: 'secret' } });
  await vi.waitFor(() => expect(document.querySelector('[data-testid=mcp-sign-in-paste]')).not.toBeNull());
  expect(text('label[for$="-paste"]')).toBe('On another device? Paste the localhost address the sign-in page ends on');
  expect(document.querySelector('[data-testid=mcp-sign-in-paste]')!.getAttribute('placeholder')).toBeNull();
  expect(text('[data-testid=mcp-sign-in-elsewhere]')).toContain('This is not the computer that runs Boite');
});

test('beside the core, the pending sign-in says nothing about another device', async () => {
  const { client, server } = await gmail();
  await client.call('mcp.oauth.start', { id: server.id, client: { id: 'owner.apps.googleusercontent.com', secret: 'secret' } });
  await vi.waitFor(() => expect(document.querySelector('[data-testid=mcp-sign-in-paste]')).not.toBeNull());
  expect(document.querySelector('[data-testid=mcp-sign-in-elsewhere]')).toBeNull();
});
