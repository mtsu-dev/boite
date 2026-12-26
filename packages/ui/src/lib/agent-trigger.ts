import { parseGroupRelayUrl, type AgentMailbox, type Group } from '@boite/contracts';
import { parseUrl } from './parse-url';
import { fill, strings } from './strings';

export function triggerPatterns(input: string): string[] {
  const paths: string[] = [];
  let braces = 0;
  let inClass = false;
  let start = 0;
  for (let index = 0; index < input.length; index++) {
    const char = input[index];
    if (char === '\n' || (char === ',' && braces === 0 && !inClass)) {
      paths.push(input.slice(start, index));
      start = index + 1;
      braces = 0;
      inClass = false;
    } else if (char === '[') inClass = true;
    else if (char === ']') inClass = false;
    else if (!inClass && char === '{') braces++;
    else if (!inClass && char === '}' && braces > 0) braces--;
  }
  paths.push(input.slice(start));
  return paths.map(path => path.trim()).filter(Boolean);
}

/** Webhook callers use the owning core directly, without this client's group relay. */
export function triggerWebhookUrl(path: string, endpoint: string | null, publicUrl: string | null, group: Group | null, pageOrigin: string): string | null {
  const direct = endpoint?.replace(/^ws(s?):/, 'http$1:') ?? null;
  const relay = direct && parseGroupRelayUrl(direct);
  const addresses = relay ? group?.cores.find(core => core.coreId === relay.coreId)?.addresses ?? [] : [direct ?? pageOrigin];
  for (const address of [publicUrl, ...addresses]) {
    const base = address ? parseUrl(address) : null;
    if (base && (base.protocol === 'http:' || base.protocol === 'https:')) return new URL(path, base).href;
  }
  return null;
}

/**
 * How a Mail trigger names its mailbox. Only a mailbox Boite reads is
 * "read-only": one whose sign-in never finished, was disconnected or lost
 * its access says so, even when it already has a connector.
 */
export function mailboxLabel(box: Pick<AgentMailbox, 'connector' | 'status'>): string {
  const t = strings.agents.triggers;
  if (!box.connector) return t.mailboxNone;
  if (box.status === 'connected') return fill(t.mailboxConnector, { connector: box.connector });
  return fill(box.status === 'lost' ? t.mailboxConnectorLost : t.mailboxConnectorWaiting, { connector: box.connector });
}
