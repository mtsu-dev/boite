import {
  RpcErrorCode,
  subscriptionProxyOf,
  resolveModelSelection,
  answerAttachmentError,
  type Account,
  type Attachment,
  type ModelInfo,
  type ProviderSummary,
  type QuestionRequest,
  subscriptionProxyOnly,
} from '@boite/contracts';
import { agentListsModels } from '../agent-listed';
import { RpcFailure } from '../client';
import type { FakeContext } from './context';
import { FAKE_DRAFTS_PATH } from './shared';

/*
 * The core's refusals, one function per rule, for the in-memory client. Each
 * answers with the core's code, message and data keys, so a screen tested on
 * the fake meets the refusal the core would send. The shared contract
 * scenarios in `tests/contract/` run against both and catch a rule that drifts.
 */

function refused(message: string, data?: Record<string, unknown>): RpcFailure {
  return new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data === undefined ? {} : { data }) });
}

/** The core's `answerQuestion` checks, in its order; the question stays pending when one refuses. */
export function checkAnswer(
  request: QuestionRequest,
  params: { threadId: string; optionIds: string[]; text?: string; attachments?: Attachment[] },
): void {
  if (request.threadId !== params.threadId) {
    throw refused('the question belongs to another thread', {
      questionId: request.id,
      threadId: params.threadId,
      expected: request.threadId,
    });
  }
  const known = new Set(request.options.map((option) => option.id));
  const unknown = params.optionIds.filter((id) => !known.has(id));
  if (unknown.length > 0) {
    throw refused('the question does not offer these options', { questionId: request.id, unknown, expected: [...known] });
  }
  if (!request.multiple && params.optionIds.length > 1) {
    throw refused('the question takes one option', { questionId: request.id, optionIds: params.optionIds });
  }
  const text = params.text ?? '';
  if (text.length > 0 && !request.allowText) throw refused('the question takes no free text', { questionId: request.id });
  const files = params.attachments ?? [];
  if (files.length > 0 && !request.allowText) throw refused('the question takes no files', { questionId: request.id });
  const badFiles = answerAttachmentError(files);
  if (badFiles !== null) throw refused(badFiles.message, { questionId: request.id, ...badFiles.data });
  if (params.optionIds.length === 0 && text.length === 0 && files.length === 0) {
    throw refused('an answer needs an option or some text', { questionId: request.id });
  }
}

/** The core's `askAsync` checks: the trimmed text and labels it keeps, and whether the card takes several options. */
export function checkAsk(params: { text: unknown; options?: unknown; multiple?: unknown }): {
  text: string;
  labels: string[];
  multiple: boolean;
} {
  const text = typeof params.text === 'string' ? params.text.trim() : '';
  if (text.length === 0 || text.length > 2000) throw refused('text must hold 1 to 2000 characters', { field: 'text' });
  const labels = params.options ?? [];
  if (!Array.isArray(labels) || labels.length > 12
    || labels.some((label) => typeof label !== 'string' || label.trim().length === 0 || label.length > 200)) {
    throw refused('options must be at most 12 labels of 1 to 200 characters', { field: 'options' });
  }
  if (params.multiple !== undefined && typeof params.multiple !== 'boolean') {
    throw refused('multiple must be a boolean', { field: 'multiple' });
  }
  const trimmed = (labels as string[]).map((label) => label.trim());
  return { text, labels: trimmed, multiple: params.multiple === true && trimmed.length > 1 };
}

/** The core's `checkModel`: null is the provider's default, anything else must be listed. */
export function checkModel(provider: ProviderSummary, accountId: string, models: ModelInfo[], model: string | null, catalogRead = false): string | null {
  if (model === null) return null;
  const selected = resolveModelSelection(models, model);
  if (selected) return selected.model.id;
  throw refused(
    agentListsModels(provider.protocol) && !catalogRead
      ? 'the agent has not listed this model: open the model picker so Boite reads its models first'
      : 'the provider does not offer this model',
    { providerId: provider.id, accountId, model, expected: models.map((entry) => entry.id) },
  );
}

/** The core's `checkEffort`: null is the model's default, anything else must be one of its levels. */
export function checkEffort(provider: ProviderSummary, models: ModelInfo[], model: string | null, effort: string | null): string | null {
  if (effort === null) return null;
  const levels = resolveModelSelection(models, model)?.model.effort?.levels ?? [];
  if (levels.some((level) => level.id === effort)) return effort;
  throw refused('the model does not offer this reasoning effort', {
    providerId: provider.id,
    model,
    effort,
    expected: levels.length === 0 ? 'null: this model has no effort levels' : levels.map((level) => level.id),
  });
}

/** The core's default model: the one marked default, else the first listed. */
export function defaultModel(provider: ProviderSummary): string | null {
  return provider.models.find((model) => model.default === true)?.id ?? provider.models[0]?.id ?? null;
}

/** The core's `mochiRefusal`: why no mochi works in a project, or in a folder that is none yet. The demo removes a project at once. */
export function mochiRefusal(project: { path: string; name?: string; archived?: boolean }): string | null {
  if (pathKey(project.path) === pathKey(FAKE_DRAFTS_PATH)) return `${project.path} is the Drafts folder: a mochi starts no thread there`;
  return project.archived ? `the project ${project.name} is archived: a mochi starts threads there once the owner restores it` : null;
}
/** Whether `projectId` names a project a mochi can work in. */
export const mochiWorksIn = (ctx: Pick<FakeContext, 'projects'>, projectId: string): boolean =>
  ctx.projects.some(project => project.id === projectId && mochiRefusal(project) === null);

/** A Windows path for comparison, resolving segments without a disk. */
export function pathKey(path: string): string {
  const normalized = path.replace(/\\/g, '/').toLowerCase();
  const root = /^(?:[a-z]:\/|\/\/[^/]+\/[^/]+(?:\/|$)|\/)/.exec(normalized)?.[0] ?? '';
  const parts: string[] = [];
  for (const part of normalized.slice(root.length).split('/')) {
    if (part === '' || part === '.') continue;
    if (part !== '..') parts.push(part);
    else if (parts.length && parts.at(-1) !== '..') parts.pop();
    else if (!root) parts.push(part);
  }
  return `${root}${parts.join('/')}`.replace(/\/+$/, '');
}

/** The core's `checkCwd`, without the disk: the directory must be the project or inside it. */
export function checkCwd(projectPath: string, cwd: string): string {
  const root = pathKey(projectPath);
  const inside = pathKey(cwd);
  if (inside !== root && !inside.startsWith(`${root}/`)) {
    throw refused('the working directory must be inside the project', { cwd, projectPath });
  }
  return cwd;
}

/** A folder the fake has no disk for counts as present, except under one named `missing`. */
export function missingFolder(path: string): boolean {
  return /(^|[\\/])missing([\\/]|$)/i.test(path);
}

/** The core's refusal for a provider turned off: a turn and a probe answer the same sentence. */
export function turnedOff(provider: ProviderSummary): RpcFailure {
  if (provider.policy) {
    return new RpcFailure({
      code: RpcErrorCode.Unavailable,
      message: `${provider.name} is blocked by your organization's policy, key ${provider.policy.policy} in ${provider.policy.file}`,
      data: { providerId: provider.id, disabled: true, ...provider.policy },
    });
  }
  return new RpcFailure({
    code: RpcErrorCode.Unavailable,
    message: `${provider.name} is turned off on this machine. Turn it on in Settings > Providers to use it`,
    data: { providerId: provider.id, disabled: true },
  });
}

export function checkCliGateway(ctx: FakeContext, provider: ProviderSummary, account: Account): void {
  if (provider.id === 'antigravity' && account.isolationDir === null && subscriptionProxyOf(ctx.settings, provider)) {
    throw refused('Turn off the Antigravity gateway before using its CLI account.');
  }
}

/** The core's `assertDriverRunnable`, for the fake's providers and accounts. */
export function checkRunnable(ctx: FakeContext, provider: ProviderSummary | undefined, account: Account): void {
  if (provider !== undefined && provider.enabled === false) throw turnedOff(provider);
  if (provider === undefined || !provider.available) {
    throw new RpcFailure({
      code: RpcErrorCode.Unavailable,
      message: `the provider ${account.providerId} is not available on this machine`,
      data: { providerId: account.providerId, executable: provider?.executable ?? null },
    });
  }
  checkCliGateway(ctx, provider, account);
  if (provider.id === 'antigravity' && provider.login === false && account.isolationDir !== null) {
    throw new RpcFailure({
      code: RpcErrorCode.Unavailable,
      message: "Install Boite's copy of Antigravity in Providers to use this account",
      data: { providerId: provider.id, accountId: account.id },
    });
  }
  if (account.status === 'unauthenticated') {
    throw new RpcFailure({
      code: RpcErrorCode.Unavailable,
      message: `the account ${account.label} is not logged in`,
      data: { accountId: account.id, providerId: account.providerId, providerName: provider.name },
    });
  }
}

/**
 * What the core's session check reads on a new or rechecked account: a
 * provider with no sign-in runs as is, an account at the provider's own
 * location is the user's own login, and an isolated one is signed in only
 * once a login finished in it, unless its agent needs none. One that runs
 * only behind a gateway is signed in while that gateway serves it (`gateway`).
 */
export function sessionStatus(provider: ProviderSummary | undefined, account: Account, signedIn: boolean, gateway = false): Account['status'] {
  if (provider === undefined) return 'error';
  if (subscriptionProxyOnly(provider)) return gateway ? 'ok' : 'unauthenticated';
  if (provider.login === false || account.isolationDir === null || signedIn) return 'ok';
  // Keys may come from elsewhere (pi), or the agent runs free models with no login at all.
  if (provider.protocol === 'pi' || provider.signInOptional === true) return 'unknown';
  return 'unauthenticated';
}
