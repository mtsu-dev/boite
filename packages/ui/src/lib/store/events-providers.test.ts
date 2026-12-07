import { expect, test } from 'vitest';
import type { Client } from '../client';
import { listen } from './events';
import type { StoreContext } from './context';

test('agents a core without catalog drops sends drop its lists before the plain models cache is read back', () => {
  const handlers: Record<string, (payload: unknown) => void> = {};
  const client = { on: (event: string, handler: (payload: unknown) => void) => { handlers[event] = handler; return () => undefined; } };
  const order: string[] = [];
  const ctx = {
    store: { core: { features: {} }, providers: [], probedModels: {}, installStates: {} },
    accounts: { takeProviders: () => order.push('take') },
    models: { dropProviderProbes: () => order.push('drop'), flushModels: () => order.push('flush') },
    connection: { agents: { updatedFirst: () => order.push('first'), listIn: (list: string) => order.push(`in ${list}`), droppedLive: (list: string) => order.push(`live ${list}`) } },
    metadataRevision: { providers: 0 },
    off: [],
    clientGeneration: 0,
    currentClient: () => true
  } as unknown as StoreContext;
  listen(ctx, client as unknown as Client);
  handlers['providers.updated']!({ loaded: [{ id: 'opencode' }], rejected: [] });
  expect(order).toEqual(['flush', 'first', 'take', 'drop', 'live providers', 'in providers']);
});
