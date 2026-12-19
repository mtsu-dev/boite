/*
 * `boite report` and `boite incidents`: an agent's way to the incident
 * register of its thread's project (incidents.ts). The thread is the CLI's
 * own; the core derives the reporter, the machine and the project from it.
 * `--project <id>` names a project granted to the calling mochi instead, the
 * one an Incidents trigger woke it about (agents/triggers.ts).
 */

import { INCIDENT_PRIORITIES, INCIDENT_STATUSES } from '@boite/contracts';
import type { Incident, IncidentPriority, IncidentStatus } from '@boite/contracts';
import { Usage } from './cli-args.ts';
import type { CoreClient } from './client.ts';

export const INCIDENTS_HELP = `boite report <title> [--body <text>] [--priority P0..P3] [--tag <t>]... [--fingerprint <key>]
  Report an incident in this project when Incidents is enabled. Repeating an
  open report's title or fingerprint adds to it.
boite incidents [list] [--status open,in_progress,resolved] [--query <words>] [--tag <t>]
boite incidents show <n>             read !n and its history
boite incidents take|release <n>     take it or let it go
boite incidents resolve <n> --why <text>   explain the fix (at least 10 characters)
boite incidents reopen <n> --why <text>    explain why the issue is back
boite incidents note <n> --why <text>      add a note

A mochi can pass --project <id> to either command for a project granted to it.`;

type Printer = (lines: string[], value: unknown) => void;

interface Options { words: string[]; body?: string; priority?: IncidentPriority; tags: string[]; fingerprint?: string; status?: IncidentStatus[]; query?: string; note?: string }

/** Words and the options the parser left in place (cli-args.ts, INCIDENT_FLAGS). */
export function incidentOptions(args: string[]): Options {
  const out: Options = { words: [], tags: [] };
  for (let index = 0; index < args.length; index += 1) {
    const arg = args[index]!;
    const value = (): string => {
      const next = args[index + 1];
      if (next === undefined) throw new Usage(`${arg} needs a value`);
      index += 1;
      return next;
    };
    if (arg === '--body') out.body = value();
    else if (arg === '--priority') {
      const level = value().toUpperCase();
      if (!INCIDENT_PRIORITIES.includes(level as IncidentPriority)) throw new Usage(`--priority is ${INCIDENT_PRIORITIES.join(', ')}, not ${level}`);
      out.priority = level as IncidentPriority;
    } else if (arg === '--tag') out.tags.push(...value().split(',').map(tag => tag.trim()).filter(Boolean));
    else if (arg === '--fingerprint') out.fingerprint = value();
    else if (arg === '--status') {
      const statuses = value().split(',').map(item => item.trim().replace('-', '_'));
      const bad = statuses.find(item => !INCIDENT_STATUSES.includes(item as IncidentStatus));
      if (bad !== undefined) throw new Usage(`--status is a list of ${INCIDENT_STATUSES.join(', ')}, not ${bad}`);
      out.status = statuses as IncidentStatus[];
    } else if (arg === '--query') out.query = value();
    else if (arg === '--note') out.note = value();
    else out.words.push(arg);
  }
  return out;
}

export function incidentRow(incident: Incident): string {
  const who = incident.assignee ? ` @${incident.assignee.label}` : '';
  const tags = incident.tags.length ? ` [${incident.tags.join(', ')}]` : '';
  return `!${incident.id} ${incident.priority} ${incident.status}${who} ${incident.title}${tags}${incident.reports > 1 ? ` (x${incident.reports})` : ''}`;
}

/** The scope every call carries: the CLI's own thread, and a granted project when `--project` names one. */
function scopeOf(threadId: string, projectId: string | undefined): { threadId: string; projectId?: string } {
  return projectId === undefined || projectId.trim() === '' ? { threadId } : { threadId, projectId: projectId.trim() };
}

function incidentNumber(raw: string | undefined): number {
  const value = Number((raw ?? '').replace(/^!/, ''));
  if (!Number.isInteger(value) || value < 1) throw new Usage(`incidents needs an incident number such as 12 or !12, not ${raw ?? 'nothing'}`);
  return value;
}

export async function reportAction(client: CoreClient, threadId: string, rest: string[], print: Printer, projectId?: string): Promise<void> {
  const options = incidentOptions(rest);
  const title = options.words.join(' ').trim();
  if (title === '') throw new Usage('report needs a title: boite report "<what broke>" [--body <text>] [--priority P0..P3] [--tag <t>]');
  const result = await client.call('incidents.create', {
    ...scopeOf(threadId, projectId),
    title,
    ...(options.body !== undefined ? { body: options.body } : {}),
    ...(options.priority !== undefined ? { priority: options.priority } : {}),
    ...(options.tags.length ? { tags: options.tags } : {}),
    ...(options.fingerprint !== undefined ? { fingerprint: options.fingerprint } : {}),
  });
  print([`${result.duplicate ? 'reported again' : 'reported'}: ${incidentRow(result.incident)}`], result);
}

export async function incidentsAction(client: CoreClient, threadId: string, rest: string[], why: string | undefined, print: Printer, projectId?: string): Promise<void> {
  const options = incidentOptions(rest);
  const scope = scopeOf(threadId, projectId);
  const [action = 'list', target] = options.words;
  const reason = why ?? options.note;
  if (action === 'list') {
    const result = await client.call('incidents.list', { ...scope, ...(options.status ? { status: options.status } : {}), ...(options.query ? { query: options.query } : {}), ...(options.tags.length ? { tags: options.tags } : {}) });
    const head = `incidents: ${result.counts.open} open, ${result.counts.in_progress} in progress, ${result.counts.resolved} resolved`;
    print([head, ...result.incidents.map(incidentRow)], result);
    return;
  }
  const incidentId = incidentNumber(target);
  if (action === 'show') {
    const [incident] = (await client.call('incidents.list', { ...scope, ids: [incidentId] })).incidents;
    if (incident === undefined) throw new Usage(`no incident !${incidentId} in this project`);
    const lines = [incidentRow(incident), `reported by ${incident.reporter.label} on ${incident.machine}`, ...(incident.body ? ['', incident.body] : [])];
    if (incident.resolution) lines.push('', `resolved by ${incident.resolution.by.label}: ${incident.resolution.text}`);
    lines.push('', ...incident.history.map(entry => `${new Date(entry.at).toISOString()} ${entry.actor.label} ${entry.action}${entry.to ? ` ${entry.to}` : ''}${entry.note ? `: ${entry.note.split('\n')[0]}` : ''}`));
    print(lines, incident);
    return;
  }
  const update = (params: Record<string, unknown>) => client.call('incidents.update', { ...scope, incidentId, ...params });
  let incident: Incident;
  if (action === 'take') incident = await update({ assign: 'self' });
  else if (action === 'release') incident = await update({ assign: null });
  else if (action === 'resolve') {
    if (!reason) throw new Usage('incidents resolve needs --why <what was done or found>');
    incident = await update({ status: 'resolved', resolution: reason });
  } else if (action === 'reopen') {
    if (!reason) throw new Usage('incidents reopen needs --why <why it is not resolved>');
    incident = await update({ status: 'open', note: reason });
  } else if (action === 'note') {
    if (!reason) throw new Usage('incidents note needs --why <text>');
    incident = await update({ note: reason });
  } else throw new Usage(`incidents: unknown action ${action}; list, show, take, release, resolve, reopen or note`);
  print([incidentRow(incident)], incident);
}
