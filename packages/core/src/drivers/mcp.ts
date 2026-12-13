import type { McpRegistration, StdioServer } from '../mcp/lazy.ts';
import type { SessionContext } from './types.ts';

/**
 * The thread's MCP servers for a session the driver starts. An agent whose
 * descriptor says it searches its tools by itself (`capabilities.toolSearch`)
 * gets every server; any other gets them behind Boite's tool search, two
 * tools in place of the catalog (`mcp/search.ts`).
 */
export function sessionMcp(
  ctx: SessionContext, env: Record<string, string | undefined> = {}, legacy = new Map<string, StdioServer>(),
): McpRegistration | null {
  if (ctx.protectedExecution || ctx.thread.contextMode?.mcp === false) return null;
  return ctx.lazyMcp?.(env, legacy, { search: ctx.provider.capabilities.toolSearch !== true }) ?? null;
}
