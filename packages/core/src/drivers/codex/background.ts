import type { CodexItem } from './protocol.ts';

/** Codex reports child lifecycle and resumable exec handles separately from turn status. */
export class CodexBackground {
  readonly #children = new Map<string, string>();
  readonly #commands = new Map<string, string>();
  readonly #handles = new Map<string, string>();

  note(item: CodexItem, completed: boolean): void {
    if (item.type === 'subAgentActivity' && item.agentThreadId) {
      const id = item.agentThreadId;
      if (item.kind === 'started' && !this.#children.has(id)) this.#children.set(id, item.agentPath || id);
      else if (item.kind === 'completed' || item.kind === 'interrupted') this.#children.delete(id);
    } else if (item.type === 'collabAgentToolCall') {
      for (const [id, state] of Object.entries(item.agentsStates ?? {})) {
        if (state?.status === 'running' || state?.status === 'pendingInit') {
          this.#children.set(id, (item.tool === 'spawnAgent' && item.prompt) || this.#children.get(id) || id);
        } else if (state && ['completed', 'errored', 'shutdown', 'interrupted', 'notFound'].includes(state.status)) this.#children.delete(id);
      }
    } else if (item.type === 'commandExecution' && (item.source === 'unifiedExecStartup' || item.source === 'unifiedExecInteraction')) {
      if (item.processId) this.#handles.set(item.id, item.processId);
      const handle = this.#handles.get(item.id);
      if (!handle) return;
      if (completed) this.#handles.delete(item.id);
      if (completed && (item.exitCode != null || item.status === 'failed' || item.status === 'declined' || item.status === 'interrupted')) this.#commands.delete(handle);
      else if (item.source === 'unifiedExecStartup' && item.command) this.#commands.set(handle, item.command);
    }
  }

  take(): string[] {
    const work = [...this.#commands.values(), ...Array.from(this.#children.values(), label => `subagent: ${label}`)];
    this.#commands.clear();
    this.#children.clear();
    this.#handles.clear();
    return work;
  }
}
