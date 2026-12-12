import { expect, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { test } from '../test/fake-client';
import { strings } from '../lib/strings';
import ProofOutput from './ProofOutput.svelte';

test('a proof names a failed command before fetching the original output, and a missing source stays readable', async ({ seeded }) => {
  const { store, client } = seeded;
  const call = vi.spyOn(client, 'call');
  for (const toolId of ['tool-seed-1', 'no-longer-available']) {
    const source = { messageId: 'm-2', toolId, status: 'error' as const, exitCode: 2 };
    const component = mount(ProofOutput, { target: document.body, props: { store, threadId: 't-trace', source } });
    try {
      flushSync();
      const details = document.querySelector('details')!;
      expect(details.textContent).toContain(strings.chat.proofError);
      expect(details.textContent).toContain('Exit code 2');
      expect(call.mock.calls.filter(([name]) => name === 'messages.toolOutput')).toHaveLength(0);
      details.open = true;
      details.dispatchEvent(new Event('toggle'));
      await vi.waitFor(() => expect(details.textContent).toContain(toolId === 'tool-seed-1' ? 'src/procs.ts:88' : strings.chat.proofUnavailable));
      expect(call).toHaveBeenCalledWith('messages.toolOutput', { threadId: 't-trace', messageId: 'm-2', toolId });
    } finally {
      await unmount(component);
      call.mockClear();
    }
  }
});
