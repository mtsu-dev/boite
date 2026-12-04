import { requestExcerpt, type PermissionRequest, type QuestionRequest } from '@boite/contracts';

/**
 * What "For you", at the head of the desktop's sidebar, counts and lists: every
 * request that waits on the user, on every connected machine. A question an
 * agent asks, a permission it needs, and a card asking to apply a change (a
 * setting, a mochi's setting, a team) each count once, whichever thread or
 * mochi asked. A machine's own lists can hold a request twice while a refresh
 * lands: its id counts once per machine, since ids can collide between two.
 */
export type ForYouKind = 'question' | 'permission' | 'card';

export interface ForYouSource {
  pendingQuestions: readonly QuestionRequest[];
  pendingPermissions: readonly PermissionRequest[];
}

export interface ForYouItem<M> {
  /** Unique across machines: the machine's id, then the request's. */
  key: string;
  kind: ForYouKind;
  machine: M;
  requestId: string;
  threadId: string;
  /** The request in one line, as a notification says it. */
  text: string;
  createdAt: number;
}

/** A question that carries a card is a request to apply a change, not a question. */
export function questionKind(question: Pick<QuestionRequest, 'setting' | 'agentSetting' | 'team'>): 'question' | 'card' {
  return question.setting || question.agentSetting || question.team ? 'card' : 'question';
}

/** Every request waiting on the user across `machines`, the newest first. */
export function forYou<M extends { id: string; store: ForYouSource }>(machines: readonly M[]): ForYouItem<M>[] {
  const items: ForYouItem<M>[] = [];
  for (const machine of machines) {
    const seen = new Set<string>();
    const add = (requestId: string, threadId: string, kind: ForYouKind, text: string, createdAt: number) => {
      if (seen.has(requestId)) return;
      seen.add(requestId);
      items.push({ key: JSON.stringify([machine.id, requestId]), kind, machine, requestId, threadId, text, createdAt });
    };
    for (const question of machine.store.pendingQuestions) add(question.id, question.threadId, questionKind(question), requestExcerpt(question), question.createdAt);
    for (const permission of machine.store.pendingPermissions) add(permission.id, permission.threadId, 'permission', requestExcerpt(permission), permission.createdAt);
  }
  return items.sort((a, b) => b.createdAt - a.createdAt);
}

/** How many requests wait on the user across `machines`: the number "For you" shows. */
export function forYouCount(machines: readonly { id: string; store: ForYouSource }[]): number {
  return forYou(machines).length;
}
