/** The public address of one explicitly selected host thread. Never parse it to establish authority. */
export function memberThreadId(memberId: string, threadId: string): string { return `${threadId}~${memberId.slice(0, 16)}`; }
/** The host thread id an alias of `memberId` names, or null: a guess the member still checks against its own grants, never authority. */
export function memberLocalThreadId(memberId: string, alias: string): string | null {
  const suffix = memberThreadId(memberId, '');
  return alias.endsWith(suffix) && alias.length > suffix.length ? alias.slice(0, -suffix.length) : null;
}
