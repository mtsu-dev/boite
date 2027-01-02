import type { RpcMethodName, RpcMethods } from './index.ts';
import { checkSettingsPatch } from './settings-validation.ts';
import { withBoiteInstruction } from './boite-instructions-check.ts';
import { streamChannelsProblem } from './stream-channels.ts';
import { presenceParamsProblem } from './presence.ts';
import { whipRecordProblem, whipStatsProblem } from './whips.ts';
import { markReadProblem } from './announcements.ts';
import { MESSAGE_SEARCH_QUERY_LIMIT, MESSAGE_SEARCH_RESULT_LIMIT } from './message-search.ts';

export type RpcParamsCheck<T = unknown> =
  | { ok: true; params: T }
  | { ok: false; field: string; message: string };

/**
 * The runtime rules of a method's params, one per method, read by the core's
 * router and the in-memory client alike. A method listed here reaches its
 * handler only with params its rule accepted, in the form the rule returned;
 * a method not listed yet checks its own params in its handler.
 */
/** A method that takes `channels`: only that field is checked here, the handler checks the rest. */
function channelsRule<M extends 'threads.subscribe' | 'threads.get'>(params: unknown): RpcParamsCheck<RpcMethods[M]['params']> {
  const problem = streamChannelsProblem((params as { channels?: unknown } | null)?.channels);
  return problem ? { ok: false, field: problem.field, message: `${problem.field} must be ${problem.expected}` } : { ok: true, params: params as RpcMethods[M]['params'] };
}

function checkProjectionFlags(params: unknown, allowFullText: boolean): { field: string; message: string } | null {
  const input = (params ?? null) as { fullText?: unknown; compactThinking?: unknown; omitThinking?: unknown; omitTools?: unknown } | null;
  if (allowFullText && input?.fullText !== undefined && typeof input.fullText !== 'boolean') {
    return { field: 'fullText', message: 'fullText must be a boolean' };
  }
  if (input?.compactThinking !== undefined && typeof input.compactThinking !== 'boolean') {
    return { field: 'compactThinking', message: 'compactThinking must be a boolean' };
  }
  if (input?.omitThinking !== undefined && typeof input.omitThinking !== 'boolean') {
    return { field: 'omitThinking', message: 'omitThinking must be a boolean' };
  }
  if (input?.omitTools !== undefined && typeof input.omitTools !== 'boolean' && input.omitTools !== 'running') {
    return { field: 'omitTools', message: "omitTools must be a boolean or 'running'" };
  }
  return null;
}

const RPC_PARAMS: { readonly [M in RpcMethodName]?: (params: unknown) => RpcParamsCheck<RpcMethods[M]['params']> } = {
  'settings.set': params => {
    const checked = checkSettingsPatch(params);
    return checked.ok ? { ok: true, params: checked.patch } : checked;
  },
  // The id and text alone; the core checks the total on the edits it holds.
  'settings.boiteInstruction': params => {
    const checked = withBoiteInstruction({}, params);
    return checked.ok ? { ok: true, params: params as { id: string; text: string | null } } : checked;
  },
  // Nightly only on the owner's confirmation: a client that skips the dialog, or predates it, cannot move a server there.
  'core.updateChannel': params => {
    const { channel, consent } = (params ?? {}) as Record<string, unknown>;
    if (channel !== 'stable' && channel !== 'nightly') return { ok: false, field: 'channel', message: "core.updateChannel.channel: expected 'stable' or 'nightly'" };
    if (consent !== undefined && typeof consent !== 'boolean') return { ok: false, field: 'consent', message: 'core.updateChannel.consent: expected a boolean' };
    if (channel === 'nightly' && consent !== true) return { ok: false, field: 'consent', message: 'core.updateChannel.consent: expected true, given once the owner confirms Switch to Nightly' };
    return { ok: true, params: { channel, ...(consent === undefined ? {} : { consent }) } };
  },
  'threads.subscribe': channelsRule<'threads.subscribe'>,
  'threads.get': params => {
    const channels = channelsRule<'threads.get'>(params);
    if (!channels.ok) return channels;
    const problem = checkProjectionFlags(params, false);
    return problem ? { ok: false, ...problem } : channels;
  },
  'threads.search': params => {
    const { query, limit, includeArchived, replacePending } = (params ?? {}) as Record<string, unknown>;
    if (typeof query !== 'string' || query.length > MESSAGE_SEARCH_QUERY_LIMIT)
      return { ok: false, field: 'query', message: `threads.search.query: expected text up to ${MESSAGE_SEARCH_QUERY_LIMIT} characters` };
    if (limit !== undefined && (typeof limit !== 'number' || !Number.isSafeInteger(limit) || limit < 1 || limit > MESSAGE_SEARCH_RESULT_LIMIT))
      return { ok: false, field: 'limit', message: `threads.search.limit: expected a whole number from 1 to ${MESSAGE_SEARCH_RESULT_LIMIT}` };
    if (includeArchived !== undefined && typeof includeArchived !== 'boolean')
      return { ok: false, field: 'includeArchived', message: 'threads.search.includeArchived: expected a boolean' };
    if (replacePending !== undefined && typeof replacePending !== 'boolean')
      return { ok: false, field: 'replacePending', message: 'threads.search.replacePending: expected a boolean' };
    return { ok: true, params: params as RpcMethods['threads.search']['params'] };
  },
  'messages.list': params => {
    const problem = checkProjectionFlags(params, true);
    return problem ? { ok: false, ...problem } : { ok: true, params: params as RpcMethods['messages.list']['params'] };
  },
  'messages.find': params => {
    const query = (params as { query?: unknown } | null)?.query;
    if (typeof query !== 'string' || query.length > MESSAGE_SEARCH_QUERY_LIMIT)
      return { ok: false, field: 'query', message: `messages.find.query: expected text up to ${MESSAGE_SEARCH_QUERY_LIMIT} characters` };
    return { ok: true, params: params as RpcMethods['messages.find']['params'] };
  },
  'presence.set': params => {
    const problem = presenceParamsProblem(params);
    return problem ? { ok: false, ...problem } : { ok: true, params: params as RpcMethods['presence.set']['params'] };
  },
  'whips.record': params => {
    const problem = whipRecordProblem(params);
    return problem ? { ok: false, ...problem } : { ok: true, params: params as RpcMethods['whips.record']['params'] };
  },
  'whips.stats': params => {
    const problem = whipStatsProblem(params);
    return problem ? { ok: false, ...problem } : { ok: true, params: params as RpcMethods['whips.stats']['params'] };
  },
  'announcements.translate': params => {
    const value = params as { version?: unknown; locale?: unknown } | null;
    if (typeof value?.version !== 'string' || !value.version || value.version.length > 80) {
      return { ok: false, field: 'version', message: 'announcements.translate: version must name an installed version' };
    }
    if (value.locale !== 'fr') return { ok: false, field: 'locale', message: 'announcements.translate: locale must be fr' };
    return { ok: true, params: { version: value.version, locale: value.locale } };
  },
  'announcements.markRead': params => {
    const problem = markReadProblem(params);
    return problem ? { ok: false, ...problem } : { ok: true, params: params as RpcMethods['announcements.markRead']['params'] };
  },
  'messages.thinking': params => {
    const partIndex = (params as { partIndex?: unknown } | null)?.partIndex;
    if (typeof partIndex !== 'number' || !Number.isSafeInteger(partIndex) || partIndex < 0) {
      return { ok: false, field: 'partIndex', message: 'messages.thinking.partIndex: expected a whole number from 0 up, the index of the part in its message' };
    }
    return { ok: true, params: params as RpcMethods['messages.thinking']['params'] };
  },
  'messages.toolPart': params => {
    const diffsOnly = (params as { diffsOnly?: unknown } | null)?.diffsOnly;
    if (diffsOnly !== undefined && typeof diffsOnly !== 'boolean') {
      return { ok: false, field: 'diffsOnly', message: 'diffsOnly must be a boolean' };
    }
    return { ok: true, params: params as RpcMethods['messages.toolPart']['params'] };
  },
};

/** The params a handler receives, or the field the method's rule refuses. */
export function checkRpcParams(method: string, params: unknown): RpcParamsCheck {
  const rule = Object.hasOwn(RPC_PARAMS, method) ? RPC_PARAMS[method as RpcMethodName] : undefined;
  return rule ? rule(params) : { ok: true, params };
}
