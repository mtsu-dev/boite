<script lang="ts">
  import { markFeature } from '@boite/contracts';
  import { RpcErrorCode } from '@boite/contracts';
  import type { AgentLetter, Contact, ContactMessage, ContactRelation } from '@boite/contracts';
  import { ArrowUp, CheckCheck, CircleAlert, Clock, MessageCircle, X } from '@lucide/svelte';
  import { onDestroy, tick, untrack } from 'svelte';
  import type { ContactDraft, ContactsView } from '../../lib/contacts.svelte';
  import { confirm } from '../../lib/confirm.svelte';
  import { errorText } from '../../lib/errors';
  import { RpcFailure } from '../../lib/rpc-error';
  import { clockTime } from '../../lib/format';
  import { secureId } from '../../lib/secure-id';
  import { workspace } from '../../lib/workspace.svelte';
  import { fill, strings } from '../../lib/strings';

  /** Keyed by store, contact and topic. A late reply can only change its own draft and scroll position. */
  let { view, contact, relation, now, draft }: { draft: ContactDraft; view: ContactsView; contact: Contact; relation?: ContactRelation; now: number } = $props();
  // A group host names a member's thread as threadId~machinePrefix.
  // Read and send only on the owning machine, even if a local thread has the same id.
  const owner = $derived.by(() => {
    const id = relation?.local.threadId;
    const alias = id?.match(/^(.+)~([0-9a-f]{16})$/);
    if (!alias) return { store: view.store, threadId: id };
    const group = view.store.group;
    const matches = workspace.machinesOr(view.store).filter(({ store }) =>
      group?.id && store.group?.id === group.id && store.group.self?.startsWith(alias[2]!) && store.owner);
    return matches.length === 1 ? { store: matches[0]!.store, threadId: alias[1] } : undefined;
  });
  const labels = $derived(strings.contacts.chat);
  const target = $derived(relation ? fill(labels.reply, { thread: relation.remote.title }) : fill(labels.placeholder, { name: contact.name }));
  /** The contact's core takes a new message here: the composer works. */
  const supported = $derived(relation ? contact.capabilities?.humanLetters === 1 : contact.capabilities?.directMessages === 1);
  /**
   * The history is this machine's own: it stays readable, and a waiting message
   * cancellable, after the contact's core stops offering private messages. A
   * preview (`latest`) comes only from a core that keeps a private inbox, so an
   * older one is never asked for it. An agent topic's letters are this thread's
   * own, whatever the contact's core offers: an older local core answers it has
   * no such history (`missingHistory`).
   */
  const readable = $derived(supported || !!relation || contact.latest !== undefined);
  /** This machine's core answered it has no such history: an older core. */
  let missingHistory = $state(false);
  type Row = Omit<ContactMessage, 'status'> & { status: ContactMessage['status'] | AgentLetter['status']; author?: string };
  type Page = { messages: Row[]; more: boolean };
  /** A status the core can still change: a reconnect may have settled it on a page loaded before. */
  const settling = (row: Row) => row.direction === 'out' && !['delivered', 'rejected', 'cancelled', 'expired'].includes(row.status);
  let rows = $state.raw<Row[]>([]);
  let more = $state(false);
  let error = $state('');
  let loading = $state(true);
  let log = $state<HTMLDivElement>();
  let field = $state<HTMLTextAreaElement>();
  let version = 0;
  let readThrough = 0;
  let closed = false;
  onDestroy(() => { closed = true; version++; });

  async function load(older = false) {
    // A send may complete after a topic switch. Never mark a hidden inbox read.
    if (closed) return;
    const client = owner?.store.client;
    if (!client || owner?.store.connection !== 'ready') return;
    const read = ++version;
    const coreId = contact.coreId;
    const topic = relation;
    const threadId = owner.threadId;
    if (topic && !threadId) return;
    const pageAt = async (before?: number): Promise<Page> => {
      const cursor = before ? { before } : {};
      if (!topic || !threadId) return client.call('contacts.history', { coreId, ...cursor });
      const result = await client.call('contacts.topicHistory', { threadId, coreId, remoteThreadId: topic.remote.threadId, ...cursor });
      const messages = result.messages.map(({ seq, letter: m }): Row => {
        const incoming = m.from.coreId === coreId;
        const author = m.origin === 'contact-human' ? (incoming ? contact.name : labels.you) : (incoming ? topic.remote.title : topic.local.title);
        return { seq, id: m.id, text: m.text, direction: incoming ? 'in' : 'out', at: m.createdAt, status: m.status, author };
      });
      return { messages, more: result.more };
    };
    try {
      const first = older ? rows[0]?.seq : undefined;
      const page = await pageAt(first);
      if (read !== version) return;
      // A reconnect can skip more than a page. Only keep an older prefix if
      // the new page overlaps it, otherwise restart paging from the new window.
      const overlap = page.more ? rows.findIndex(row => row.seq === page.messages[0]?.seq) : -1;
      const kept = overlap > 0 && !first ? await settled(rows.slice(0, overlap), pageAt) : [];
      if (read !== version) return;
      missingHistory = false;
      if (first) rows = [...page.messages, ...rows];
      else rows = overlap > 0 ? [...kept, ...page.messages] : page.messages;
      if (first || overlap <= 0) more = page.more;
      // The newest page can contain only our replies. Mark earlier mail once it is shown.
      const through = rows.findLast(row => row.direction === 'in')?.seq;
      if (!topic && through && through > readThrough && !document.hidden) {
        readThrough = through;
        void client.call('contacts.read', { coreId, through }).catch(e => {
          if (readThrough === through) { readThrough = 0; error = errorText(e); }
        });
      }
      const height = log?.scrollHeight ?? 0;
      const follow = loading || !log || height - log.clientHeight - log.scrollTop < 48;
      loading = false;
      await tick();
      if (read !== version || !log) return;
      if (older) log.scrollTop += log.scrollHeight - height;
      else if (follow) log.scrollTop = log.scrollHeight;
    } catch (e) {
      if (read !== version) return;
      loading = false;
      if (e instanceof RpcFailure && e.code === RpcErrorCode.MethodNotFound) missingHistory = true;
      else error = errorText(e);
    }
  }

  /**
   * The older pages kept on a reload, with each status the core could have
   * changed read again: one page ending at the newest such row, then the next
   * one below what that page covered. Never more pages than the kept rows.
   */
  async function settled(kept: Row[], pageAt: (before: number) => Promise<Page>): Promise<Row[]> {
    const fresh = new Map<number, Row>();
    let below = Infinity;
    for (let index = kept.length - 1; index >= 0; index--) {
      const row = kept[index]!;
      if (row.seq >= below || !settling(row)) continue;
      const { messages } = await pageAt(row.seq + 1);
      for (const message of messages) fresh.set(message.seq, message);
      // A page that does not reach the row ends the walk: the core no longer pages that far.
      if (!fresh.has(row.seq)) break;
      below = messages[0]!.seq;
    }
    return fresh.size ? kept.map(row => fresh.get(row.seq) ?? row) : kept;
  }

  $effect(() => {
    const client = owner?.store.client;
    if (!client || owner?.store.connection !== 'ready' || !readable) { loading = false; return; }
    const topic = owner.threadId;
    // Events that land together read the history once, and one more read follows one in flight.
    let queued = false;
    let running = false;
    let again = false;
    let stopped = false;
    const reload = async () => {
      if (running) { again = true; return; }
      running = true;
      try {
        do { again = false; await load(); } while (again && !stopped);
      } finally { running = false; }
    };
    const refresh = () => {
      if (queued || stopped) return;
      queued = true;
      queueMicrotask(() => { queued = false; if (!stopped) void reload(); });
    };
    // A topic's letters change on the thread; a reply the core files from the contact's side also says so on the owner's contacts.
    const offs = [client.on('contacts.updated', refresh)];
    if (topic) offs.push(client.on('collaboration.changed', p => { if (p.threadId === topic) refresh(); }));
    document.addEventListener('visibilitychange', refresh);
    untrack(refresh);
    return () => {
      stopped = true;
      version++;
      for (const off of offs) off();
      document.removeEventListener('visibilitychange', refresh);
    };
  });

  async function send() {
    const client = owner?.store.client;
    const current = draft;
    const text = current.text.trim();
    if (!client || current.busy || !text || !supported || owner?.store.connection !== 'ready') return;
    current.busy = true;
    error = '';
    if (current.attempt?.text !== text) current.attempt = { requestId: secureId(), text };
    const coreId = contact.coreId;
    try {
      if (relation) {
        if (!owner.threadId) return;
        await client.call('contacts.sendHuman', { ...current.attempt, threadId: owner.threadId, to: { coreId, threadId: relation.remote.threadId } });
      } else {
        await client.call('contacts.message', { ...current.attempt, coreId });
      }
      current.attempt = undefined;
      current.text = '';
      await load();
      if (log) log.scrollTop = log.scrollHeight;
    } catch (e) { error = errorText(e); }
    finally { current.busy = false; await tick(); field?.focus({ preventScroll: true }); }
  }

  async function cancel(requestId: string) {
    const client = owner?.store.client;
    if (!client) return;
    error = '';
    try {
      const { cancelled } = await client.call('contacts.cancelMessage', { coreId: contact.coreId, requestId });
      // The core had already handed it over: the reload shows where it went.
      if (!cancelled) error = labels.tooLate;
      await load();
    } catch (e) { error = errorText(e); }
  }

  async function end(topic: ContactRelation) {
    const bot = strings.contacts.bot;
    const words = { thread: topic.local.title, contact: topic.contact, remote: topic.remote.title };
    if (await confirm.ask({ title: bot.endTitle, body: fill(bot.endBody, words), confirmLabel: bot.end, cancelLabel: strings.common.cancel, danger: true })) await view.cutRelation(topic.id);
  }
  markFeature('boite-feature:contacts');
</script>

<div class="chat" data-testid="contact-chat">
  {#if relation}
    <div class="topic">
      <strong>{relation.local.title} ↔ {relation.remote.title}</strong>
      <button type="button" class="ghost icon" title={labels.ending} aria-label={labels.ending} onclick={() => relation && void end(relation)}><X size={15} /></button>
    </div>
  {/if}
  {#if missingHistory || !readable}
    <p class="note">{labels.unavailable}</p>
  {:else}
    <div class="history" bind:this={log} role="log" aria-label={target}>
      {#if more}<button type="button" class="ghost earlier" onclick={() => void load(true)}>{labels.earlier}</button>{/if}
      {#each rows as row (row.direction + row.id)}
        <!-- Handed to the contact's core, whose receipt the dropped link lost: it may have arrived. -->
        {@const status = row.status === 'sending' && contact.link !== 'connected' ? 'uncertain' : row.status}
        {@const failed = status === 'rejected' || status === 'expired' || status === 'uncertain'}
        <div class="letter" class:mine={row.direction === 'out'}>
          {#if row.author}<strong>{row.author}</strong>{/if}
          <div class="bubble" dir="auto">{row.text}</div>
          <div class="stamp" class:failed>
            <time datetime={new Date(row.at).toISOString()}>{clockTime(row.at, now)}</time>
            {#if row.direction === 'out'}
              {#if status === 'delivered'}<CheckCheck size={14} />{:else if failed}<CircleAlert size={13} />{:else if status !== 'cancelled'}<Clock size={12} />{/if}
              {row.inboxFull ? labels.status.inboxFull : labels.status[status]}
              {#if row.status === 'pending'}<button class="ghost" type="button" onclick={() => void cancel(row.id)}>{labels.stop}</button>{/if}
            {/if}
          </div>
        </div>
      {:else}
        {#if !loading && !error}
          <div class="empty">
            <MessageCircle size={24} strokeWidth={1.6} />
            <strong>{relation ? target : fill(labels.empty, { name: contact.name })}</strong>
            {#if !relation}<span>{labels.personal}</span>{/if}
          </div>
        {/if}
      {/each}
    </div>
    {#if owner?.store.connection !== 'ready'}<p class="note">{labels.disconnected}</p>
    {:else if !supported}<p class="note">{labels.unavailable}</p>
    {:else if contact.link !== 'connected'}<p class="note">{labels.offline}</p>{/if}
    {#if error}<p class="note failed" role="alert">{error}</p>{/if}
    <form onsubmit={event => { event.preventDefault(); void send(); }}>
      <textarea bind:this={field} bind:value={draft.text} aria-label={target} placeholder={target} rows="1" maxlength="4000" readonly={draft.busy} disabled={!supported}
        onkeydown={event => {
          if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && !matchMedia('(pointer: coarse)').matches) {
            event.preventDefault(); void send();
          }
        }}></textarea>
      <button type="submit" class="primary icon" title={labels.send} aria-label={labels.send} disabled={!supported || !draft.text.trim() || draft.busy || owner?.store.connection !== 'ready'}><ArrowUp size={18} /></button>
    </form>
  {/if}
</div>

<style>
  .chat { display: grid; min-width: 0; gap: 8px; padding: 12px; background: var(--color-surface); border: 1px solid var(--color-border); border-radius: var(--radius-lg); box-shadow: var(--shadow-e1); }
  .topic, .stamp, form { display: flex; align-items: center; gap: 6px; }
  .topic { justify-content: space-between; padding-left: 6px; overflow-wrap: anywhere; }
  .history { min-height: 160px; max-height: min(45dvh, 500px); overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; overflow-anchor: none; padding: 4px; }
  .note, .empty, .stamp, .letter strong { color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .note { margin: 0 6px; overflow-wrap: anywhere; }
  .empty { display: grid; justify-items: center; text-align: center; gap: 8px; padding: 30px 6px; }
  .empty strong { color: var(--color-foreground); font-size: var(--text-sm); }
  .letter { display: grid; justify-items: start; gap: 4px; padding: 5px 0; overflow-wrap: anywhere; }
  .mine { justify-items: end; }
  .bubble { padding: 9px 13px; white-space: pre-wrap; max-width: min(85%, 58ch); border-radius: var(--radius-lg) var(--radius-lg) var(--radius-lg) var(--radius-sm); background: var(--color-surface-2); }
  .mine .bubble { background: var(--color-active); border-radius: var(--radius-lg) var(--radius-lg) var(--radius-sm) var(--radius-lg); }
  .stamp { flex-wrap: wrap; padding-inline: 3px; }
  .failed { color: var(--color-danger); }
  form { background: var(--color-surface-2); border: 1px solid var(--color-border); padding: 6px; border-radius: var(--radius-lg); align-items: end; }
  form:focus-within { border-color: var(--color-accent); }
  form textarea { flex: 1; min-width: 0; resize: none; field-sizing: content; max-height: 130px; line-height: 1.5; padding: 6px; background: transparent; border: 0; box-shadow: none; outline: none; font: inherit; }
  form button { border-radius: 50%; }
  .earlier { display: block; margin: auto; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    form button, .topic button { width: var(--touch-target); height: var(--touch-target); }
    .stamp button, .earlier, .topic button { min-height: var(--touch-target); }
    form textarea { font-size: 16px; }
  }
</style>
