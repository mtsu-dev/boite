import { backgroundToolLabel, toolWorkLabel } from '../background-work.ts';
import type { SessionContext } from '../types.ts';
import { textOf } from './mapping.ts';

function record(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null ? value as Record<string, unknown> : {};
}

/** Pi's tool can return while its extension subagent is still running. */
export class PiBackground {
  readonly #calls = new Map<string, { label: string; detached: boolean }>();
  readonly #agents = new Map<string, string>();

  note(message: Record<string, unknown>): void {
    switch (message['type']) {
      case 'tool_execution_start': {
        const id = textOf(message['toolCallId']);
        if (!id) break;
        const tool = textOf(message['toolName']) || id;
        const input = record(message['args']);
        this.#calls.set(id, { label: toolWorkLabel(tool, input), detached: backgroundToolLabel(tool, input) !== undefined });
        break;
      }
      case 'tool_execution_end': {
        const id = textOf(message['toolCallId']);
        const call = this.#calls.get(id);
        this.#calls.delete(id);
        if (message['isError'] === true) break;
        const details = record(record(message['result'])['details']);
        const agent = textOf(details['agentId']);
        if (!agent) break;
        if (details['status'] === 'background') this.#agents.set(agent, textOf(details['description']) || call?.label || agent);
        else if (['completed', 'error', 'stopped', 'aborted'].includes(textOf(details['status']))) this.#agents.delete(agent);
        break;
      }
      case 'message_start': {
        const entry = record(message['message']);
        if (entry['role'] !== 'custom' || entry['customType'] !== 'subagent-notification') break;
        const details = record(entry['details']);
        this.#agents.delete(textOf(details['id']));
        if (Array.isArray(details['others'])) {
          for (const other of details['others']) this.#agents.delete(textOf(record(other)['id']));
        }
        break;
      }
    }
  }

  clear(): void {
    this.#calls.clear();
    this.#agents.clear();
  }

  /** A Stop of the running turn ended its work on purpose; one of an earlier turn did not. */
  processExited(ctx: SessionContext, stopped: boolean): void {
    const names = [...this.#agents.values(), ...Array.from(this.#calls.values()).filter(call => call.detached).map(call => call.label)];
    this.clear();
    if (names.length > 0 && !stopped) ctx.backgroundLost?.(names);
  }
}
