<script lang="ts" module>
  /** The words that call the contact's Operator, whatever language either owner reads. */
  const MENTION = /(^|[\s([{"'«])@(?:operator|standardiste)(?=$|[\s,!?;:)\]}"'»\u2026\u2014]|\.(?![\p{L}\p{N}_]))/iu;
  const MENTIONS = new RegExp(MENTION.source, 'giu');
  export function mentions(text: string): boolean { return MENTION.test(text); }
  export function withoutMentions(text: string): string { return text.replace(MENTIONS, '$1').replace(/[ \t]{2,}/g, ' ').trim(); }
</script>

<script lang="ts">
  import { markFeature } from '@boite/contracts';
  import { RpcErrorCode } from '@boite/contracts';
  import type { AgentLetter, Contact, ContactMessage, ContactRelation } from '@boite/contracts';
  import { ArrowUp, AtSign, CheckCheck, CircleAlert, Clock, Headset, Lock, MessageCircle, Reply, X } from '@lucide/svelte';
  import { onDestroy, tick, untrack } from 'svelte';
  import type { ContactDraft, ContactsView } from '../../lib/contacts.svelte';
  import { confirm } from '../../lib/confirm.svelte';
  import { keepChat, keepScroll, keptChat, readAfter } from '../../lib/contact-chat-cache';
  import { errorText } from '../../lib/errors';
  import { RpcFailure } from '../../lib/rpc-error';
  import { clockTime } from '../../lib/format';
  import { secureId } from '../../lib/secure-id';
  import { workspace } from '../../lib/workspace.svelte';
  import { fill, strings } from '../../lib/strings';

  /** Keyed by store, contact and topic. A late reply can only change its own draft and scroll position. */
  let { view, contact, relation, now, draft, covered = false }: { covered?: boolean; draft: ContactDraft; view: ContactsView; contact: Contact; relation?: ContactRelation; now: number } = $props();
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
  // The direct chat reopens at once on the rows read last time, where the reader left them, then reads only what changed.
  const cached = untrack(() => relation ? undefined : keptChat<Row>(view.store, contact));
  let rows = $state.raw<Row[]>(cached?.rows ?? []);
  let more = $state(cached?.more ?? false);
  let error = $state('');
  /** The next read that answers clears it. `error`, a failed send or cancel, stays shown until the next try. */
  let readError = $state('');
  let loading = $state(!cached);
  let log = $state<HTMLDivElement>();
  let field = $state<HTMLTextAreaElement>();
  let version = 0;
  /** Reads run one after the other: an arriving message and an earlier page must not discard each other. */
  let reads: Promise<void> = Promise.resolve();
  /** Moves when the read effect restarts: what the old one queued never runs. */
  let epoch = 0;
  let earlier = $state(false);
  let readThrough = 0;
  let closed = false;
  /** `rows` match the core's history as of a read: the next one asks only what changed since. */
  let synced = !!cached;
  let placed = !cached;
  onDestroy(() => { closed = true; version++; });
  $effect(() => {
    const element = log;
    if (!element || relation) return;
    if (!placed) { placed = true; element.scrollTop = cached!.bottom ? element.scrollHeight : cached!.top; }
    const save = () => keepScroll(view.store, contact, element.scrollTop, element.scrollHeight - element.clientHeight - element.scrollTop < 48);
    element.addEventListener('scroll', save, { passive: true });
    return () => element.removeEventListener('scroll', save);
  });

  function load(older = false): Promise<void> {
    const mine = epoch;
    return reads = reads.then(() => mine === epoch ? read(older) : undefined);
  }
  async function loadEarlier() {
    if (earlier || !more) return;
    earlier = true;
    const mine = epoch;
    await load(true);
    if (mine === epoch) earlier = false;
  }
  /** Close enough to the top that the reader wants what came before. */
  const EARLIER_REACH = 80;

  function reachTop() {
    // The browser scrolls the button into view when the keyboard reaches it: only a press loads then.
    if (!log || log.scrollTop >= EARLIER_REACH || log.querySelector('.earlier:focus-visible')) return;
    void loadEarlier();
  }

  async function read(older: boolean) {
    // A send may complete after a topic switch. Never mark a hidden inbox read.
    if (closed) return;
    const client = owner?.store.client;
    if (!client || owner?.store.connection !== 'ready') return;
    const turn = ++version;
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
      if (older && !first) return;
      const delta = !topic && synced && !older
        ? await readAfter<Row>(rows, settling, cursor => client.call('contacts.history', { coreId, ...cursor }))
        : undefined;
      if (turn !== version) return;
      if (delta && 'rows' in delta) rows = delta.rows;
      else {
        // An older core answers its latest page whatever the cursor.
        const page = delta && 'latest' in delta ? delta.latest : await pageAt(first);
        if (turn !== version) return;
        // A reconnect can skip more than a page. Only keep an older prefix if
        // the new page overlaps it, otherwise restart paging from the new window.
        const overlap = page.more ? rows.findIndex(row => row.seq === page.messages[0]?.seq) : -1;
        const kept = overlap > 0 && !first ? await settled(rows.slice(0, overlap), pageAt) : [];
        if (turn !== version) return;
        if (first) rows = [...page.messages, ...rows];
        else rows = overlap > 0 ? [...kept, ...page.messages] : page.messages;
        if (first || overlap <= 0) more = page.more;
      }
      missingHistory = false;
      readError = '';
      if (!topic) {
        synced = true;
        // A chat removed while this read ran stays forgotten.
        if (view.state?.contacts.some(entry => entry.coreId === coreId && entry.addedAt === contact.addedAt)) keepChat(view.store, contact, rows, more);
      }
      // The newest page can contain only our replies. Mark earlier mail once it is shown.
      const through = rows.findLast(row => row.direction === 'in')?.seq;
      if (!topic && through && through > readThrough && !covered && !document.hidden) {
        readThrough = through;
        void client.call('contacts.read', { coreId, through }).catch(e => {
          if (readThrough === through) { readThrough = 0; readError = errorText(e); }
        });
      }
      const height = log?.scrollHeight ?? 0;
      const follow = loading || !log || height - log.clientHeight - log.scrollTop < 48;
      loading = false;
      await tick();
      if (turn !== version || !log) return;
      if (older) log.scrollTop += log.scrollHeight - height;
      else if (follow) log.scrollTop = log.scrollHeight;
    } catch (e) {
      if (turn !== version) return;
      loading = false;
      if (e instanceof RpcFailure && e.code === RpcErrorCode.MethodNotFound) missingHistory = true;
      else readError = errorText(e);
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

  // Refreshed contacts hand over an equal relation in a new object: only another store or thread restarts the reads.
  const ownerStore = $derived(owner?.store);
  const ownerThread = $derived(owner?.threadId);
  $effect(() => {
    const client = ownerStore?.client;
    if (!client || ownerStore?.connection !== 'ready' || !readable || covered) { loading = false; return; }
    const topic = ownerThread;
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
      // What is in flight or queued is void: the next connection does not wait for it.
      epoch++;
      reads = Promise.resolve();
      earlier = false;
      for (const off of offs) off();
      document.removeEventListener('visibilitychange', refresh);
    };
  });

  async function send() {
    const client = owner?.store.client;
    const current = draft;
    const text = current.text.trim();
    if (!client || current.busy || !text || !supported || owner?.store.connection !== 'ready' || (calling && !contact.bot)) return;
    current.busy = true;
    error = '';
    const chat = shared ? (calling ? 'mention' : 'human') : undefined;
    const message = retry ?? { requestId: secureId(), text, ...(chat ? { chat } : {}) };
    current.attempt = { explicit: current.mention, message };
    const coreId = contact.coreId;
    try {
      if (relation) {
        if (!owner.threadId) return;
        await client.call('contacts.sendHuman', { requestId: message.requestId, text: message.text, threadId: owner.threadId, to: { coreId, threadId: relation.remote.threadId } });
      } else {
        await client.call('contacts.message', { ...message, coreId });
      }
      current.attempt = undefined;
      current.text = '';
      current.mention = false;
      // The composer is free as soon as the core took the message, whatever read is still ahead.
      void load().then(() => { if (log) log.scrollTop = log.scrollHeight; });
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

  /**
   * A direct chat both Operators may read: the contact's core says so
   * (`operatorChat`). An agent topic is the threads' own, and an older core
   * keeps every direct message private between the two owners.
   */
  const shared = $derived(!relation && contact.capabilities?.operatorChat === 1);
  const sharedHistory = $derived(shared || (!relation && rows.some(row => row.chat)));
  /** The message calls the contact's Operator: the button, a reply to it, or @Operator typed in either language. */
  // A lost receipt may hide a successful send. A capability change must never
  // turn a retry into a new message or share text first sent privately.
  const retry = $derived(draft.attempt?.message.text === draft.text.trim() && draft.attempt.explicit === draft.mention
    ? draft.attempt.message : undefined);
  const calling = $derived(retry ? retry.chat === 'mention' : shared && (draft.mention || mentions(draft.text)));
  /** Their Operator's latest answer. A delivered mention after it still waits: Delivered alone would read as nothing left to come. */
  const answered = $derived(rows.findLast(row => row.chat === 'operator' && row.direction === 'in')?.seq ?? 0);
  const waits = (row: Row) => shared && !!contact.bot && row.chat === 'mention' && row.seq > answered;
  const operatorName = $derived(fill(labels.operator.theirs, { name: contact.name }));
  const prompt = $derived(calling ? fill(labels.operator.ask, { name: contact.name }) : target);

  // Growing the composer must keep the last reply in view for a reader at the bottom.
  $effect.pre(() => {
    const element = log;
    void calling;
    void draft.text;
    if (element && element.scrollHeight - element.clientHeight - element.scrollTop < 48) {
      void tick().then(() => { if (element === log) element.scrollTop = element.scrollHeight; });
    }
  });

  function toggleMention() {
    if (draft.busy) return;
    if (calling) {
      draft.mention = false;
      draft.text = withoutMentions(draft.text);
    } else draft.mention = true;
    field?.focus({ preventScroll: true });
  }
  function replyToOperator() {
    draft.mention = true;
    field?.focus({ preventScroll: true });
  }
  /** Who wrote a row: an Operator by its side, else the topic's author. */
  function authorOf(row: Row): string | undefined {
    if (row.chat === 'operator') return row.direction === 'in' ? operatorName : labels.operator.mine;
    return row.author;
  }
  markFeature('boite-feature:contacts');
</script>

<div class="chat" class:shared data-testid="contact-chat">
  {#if relation}
    <div class="topic">
      <strong>{relation.local.title} ↔ {relation.remote.title}</strong>
      <button type="button" class="ghost icon" title={labels.ending} aria-label={labels.ending} onclick={() => relation && void end(relation)}><X size={15} /></button>
    </div>
  {/if}
  {#if missingHistory || !readable}
    <p class="note">{labels.unavailable}</p>
  {:else}
    {#if sharedHistory}
      <!-- Stays in view whatever the scroll: who else may read what is written here. -->
      <p class="shared-note" data-testid="contact-chat-shared">
        <Headset size={15} strokeWidth={1.9} aria-hidden="true" />
        <span>{shared ? fill(labels.operator.shared, { name: contact.name }) : labels.operator.fallback}{#if rows.some(row => !row.chat)} {labels.operator.sharedLegacy}{/if}</span>
      </p>
    {/if}
    <div class="history" bind:this={log} role="log" aria-label={target} onscroll={reachTop}>
      {#if more}<button type="button" class="ghost earlier" aria-busy={earlier} onclick={() => void loadEarlier()}>{labels.earlier}</button>{/if}
      {#each rows as row (row.direction + row.id)}
        <!-- Handed to the contact's core, whose receipt the dropped link lost: it may have arrived. -->
        {@const status = row.status === 'sending' && contact.link !== 'connected' ? 'uncertain' : row.status}
        {@const failed = status === 'rejected' || status === 'expired' || status === 'uncertain'}
        {@const operator = row.chat === 'operator'}
        {@const legacy = sharedHistory && !row.chat}
        {@const author = authorOf(row)}
        <div class="letter" class:mine={row.direction === 'out'} class:operator class:legacy class:mention={shared && row.chat === 'mention'} data-chat={shared ? row.chat ?? 'private' : undefined}>
          {#if author}<strong class="author">{#if operator}<Headset size={13} strokeWidth={2} aria-hidden="true" />{/if}{author}</strong>{/if}
          <div class="bubble" dir="auto">{row.text}</div>
          <div class="stamp" class:failed>
            {#if legacy}<span class="tag private" title={labels.operator.privateTip}><Lock size={11} strokeWidth={2.2} aria-hidden="true" />{labels.operator.private}</span>{/if}
            {#if row.chat === 'mention'}<span class="tag called" title={row.direction === 'out' ? operatorName : labels.operator.mine}>{labels.operator.called}</span>{/if}
            <time datetime={new Date(row.at).toISOString()}>{clockTime(row.at, now)}</time>
            {#if row.direction === 'out'}
              {#if status === 'delivered'}<CheckCheck size={14} />{:else if failed}<CircleAlert size={13} />{:else if status !== 'cancelled'}<Clock size={12} />{/if}
              {row.inboxFull ? labels.status.inboxFull : status === 'delivered' && waits(row) ? labels.operator.waiting : labels.status[status]}
              {#if row.status === 'pending'}<button class="ghost" type="button" onclick={() => void cancel(row.id)}>{labels.stop}</button>{/if}
            {:else if operator && supported && shared && contact.bot}
              <button class="ghost reply" type="button" title={fill(labels.operator.replyTip, { name: contact.name })} onclick={replyToOperator} data-testid="contact-operator-reply"><Reply size={13} aria-hidden="true" />{labels.operator.reply}</button>
            {/if}
          </div>
        </div>
      {:else}
        {#if !loading && !error && !readError}
          <div class="empty">
            <MessageCircle size={24} strokeWidth={1.6} />
            <strong>{relation ? target : fill(labels.empty, { name: contact.name })}</strong>
            {#if shared}<span>{fill(contact.bot ? labels.operator.emptyShared : labels.operator.unavailable, { name: contact.name })}</span>{:else if !relation}<span>{labels.personal}</span>{/if}
          </div>
        {/if}
      {/each}
    </div>
    {#if owner?.store.connectionShown !== 'ready'}<p class="note">{labels.disconnected}</p>
    {:else if !supported}<p class="note">{labels.unavailable}</p>
    {:else if contact.link !== 'connected'}<p class="note">{labels.offline}</p>{/if}
    {#if error || readError}<p class="note failed" role="alert">{error || readError}</p>{/if}
    <form class:calling onsubmit={event => { event.preventDefault(); void send(); }}>
      {#if calling}
        <p class="calling-line" data-testid="contact-chat-calling">
          <Headset size={13} strokeWidth={2} aria-hidden="true" /><span>{fill(contact.bot ? labels.operator.calling : labels.operator.unavailable, { name: contact.name })}</span>
        </p>
      {/if}
      <div class="field">
        {#if (shared && contact.bot) || calling}
          <button type="button" class="ghost mention-toggle" aria-pressed={calling} disabled={!supported || draft.busy}
            title={calling ? labels.operator.uncall : fill(labels.operator.callTip, { name: contact.name })}
            aria-label={calling ? labels.operator.uncall : fill(labels.operator.callTip, { name: contact.name })}
            onclick={toggleMention} data-testid="contact-chat-mention"><AtSign size={15} strokeWidth={2} aria-hidden="true" /><span>{labels.operator.call}</span></button>
        {/if}
        <textarea bind:this={field} bind:value={draft.text} aria-label={prompt} placeholder={prompt} rows="1" maxlength="4000" readonly={draft.busy} disabled={!supported}
          onkeydown={event => {
            if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && !matchMedia('(pointer: coarse)').matches) {
              event.preventDefault(); void send();
            } else if (event.key === 'Escape' && draft.mention && !mentions(draft.text)) {
              event.preventDefault(); draft.mention = false;
            }
          }}></textarea>
        <button type="submit" class="primary icon" title={labels.send} aria-label={labels.send} aria-busy={draft.busy} disabled={!supported || !draft.text.trim() || draft.busy || (calling && !contact.bot) || owner?.store.connection !== 'ready'}><ArrowUp size={18} /></button>
      </div>
    </form>
  {/if}
</div>

<style>
  /* A column that fills what its page gives it: the history scrolls between the notes above and the composer below. */
  .chat { display: flex; flex-direction: column; min-width: 0; min-height: 0; gap: 8px; }
  .topic, .stamp, .field { display: flex; align-items: center; gap: 6px; }
  .topic { justify-content: space-between; padding-left: 6px; overflow-wrap: anywhere; }
  .history { flex: 1 1 auto; min-height: 160px; overflow-x: hidden; overflow-y: auto; overscroll-behavior: contain; overflow-anchor: none; padding: 4px 2px; }
  .note, .empty, .stamp, .letter .author { color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .note { margin: 0 6px; overflow-wrap: anywhere; }
  .empty { display: grid; justify-items: center; align-content: center; min-height: 100%; text-align: center; gap: 8px; padding: 30px 6px; }
  .empty strong { color: var(--color-foreground); font-size: var(--text-sm); }
  .empty span { max-width: 44ch; line-height: 1.5; }

  /* Who else reads a shared chat, in the Operator's own tone, never dismissed. */
  .shared-note { display: flex; align-items: flex-start; gap: 8px; margin: 0; padding: 8px 12px; border: 1px solid color-mix(in oklch, var(--color-resident) 35%, transparent); border-radius: var(--radius-md); background: var(--color-resident-soft); color: var(--color-foreground); font-size: var(--text-xs); line-height: 1.5; }
  .shared-note :global(svg) { flex: none; margin-top: 1px; color: var(--color-resident); }

  .letter { display: grid; justify-items: start; gap: 4px; padding: 5px 0; overflow-wrap: anywhere; }
  .mine { justify-items: end; }
  .letter .author { display: inline-flex; align-items: center; gap: 5px; padding-inline: 3px; font-weight: 600; }
  .bubble { padding: 9px 13px; white-space: pre-wrap; max-width: min(85%, 62ch); line-height: 1.5; border-radius: var(--radius-lg) var(--radius-lg) var(--radius-lg) var(--radius-sm); background: var(--color-surface-2); }
  .mine .bubble { background: var(--color-active); border-radius: var(--radius-lg) var(--radius-lg) var(--radius-sm) var(--radius-lg); }
  /* An Operator speaks in its tone, on whichever side it sits. */
  .operator .author { color: var(--color-resident); }
  .operator .bubble { border: 1px solid color-mix(in oklch, var(--color-resident) 40%, transparent); background: var(--color-resident-soft); }
  /* A message from before the chat was shared stays the two owners' only: drawn as kept apart. */
  .legacy .bubble { border: 1px dashed var(--color-edge); background: transparent; }
  .tag { display: inline-flex; align-items: center; gap: 3px; padding: 0 6px; border-radius: var(--radius-full); line-height: 18px; font-weight: 600; }
  .tag.private { background: var(--color-surface-3); color: var(--color-muted-foreground); }
  .tag.called { background: var(--color-resident-soft); color: var(--color-resident); }
  .stamp { flex-wrap: wrap; padding-inline: 3px; }
  .mine .stamp { justify-content: flex-end; }
  .stamp .reply { display: inline-flex; align-items: center; gap: 4px; height: auto; min-height: 22px; padding: 0 6px; color: var(--color-resident); }
  .failed { color: var(--color-danger); }

  form { display: grid; gap: 4px; background: var(--color-surface-2); border: 1px solid var(--color-border); padding: 6px; border-radius: var(--radius-lg); transition: border-color var(--dur-2) var(--ease-out-quint); }
  form:focus-within { border-color: var(--color-accent); }
  form.calling { border-color: color-mix(in oklch, var(--color-resident) 55%, transparent); }
  .field { align-items: end; }
  .calling-line { display: flex; align-items: center; gap: 6px; margin: 0; padding: 2px 6px 0; color: var(--color-resident); font-size: var(--text-xs); font-weight: 600; }
  .calling-line span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  form textarea { flex: 1; min-width: 0; resize: none; field-sizing: content; max-height: 130px; line-height: 1.5; padding: 6px; background: transparent; border: 0; box-shadow: none; outline: none; font: inherit; }
  .field > button[type='submit'] { flex: none; border-radius: 50%; }
  .mention-toggle { flex: none; display: inline-flex; align-items: center; gap: 4px; padding: 0 8px; border-radius: var(--radius-full); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .mention-toggle[aria-pressed='true'] { background: var(--color-resident-soft); color: var(--color-resident); }
  .earlier { display: block; margin: auto; }
  @media (prefers-reduced-motion: reduce) { form { transition: none; } }
  :global(html[data-motion='reduced']) form { transition: none; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .field > button[type='submit'], .topic button { width: var(--touch-target); height: var(--touch-target); }
    .stamp button, .earlier, .topic button, .mention-toggle { min-height: var(--touch-target); }
    /* The @ alone on a phone: its name stays in the title and the line above the field. */
    .mention-toggle span { display: none; }
    .mention-toggle { min-width: var(--touch-target); justify-content: center; padding: 0; }
    form textarea { font-size: 16px; }
  }
</style>
