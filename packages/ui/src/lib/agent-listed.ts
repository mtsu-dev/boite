import type { Protocol } from '@boite/contracts';

/**
 * The protocols whose agent owns its model list: `providers.probe` reads it
 * and the core accepts only a model it read there, so a pick waits for that
 * read. DeepSeek Harness is answered with the gateway's DeepSeek models.
 */
const AGENT_LISTED: readonly Protocol[] = ['claude-sdk', 'acp', 'codex-appserver', 'muse', 'pi', 'dsh'];

export function agentListsModels(protocol: string | null | undefined): boolean {
  return (AGENT_LISTED as readonly string[]).includes(protocol ?? '');
}
