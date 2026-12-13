<script lang="ts">
  import type { AgentLetter, Contact, ContactMessage, ContactRelation } from '@boite/contracts';
  import { ArrowUp, CheckCheck, CircleAlert, Clock, MessageCircle, X } from '@lucide/svelte';
  import { tick, untrack } from 'svelte';
  import type { ContactsView } from '../../lib/contacts.svelte';
  import { confirm } from '../../lib/confirm.svelte';
  import { errorText } from '../../lib/errors';
  import { clockTime } from '../../lib/format';
  import { secureId } from '../../lib/secure-id';
  import { workspace } from '../../lib/workspace.svelte';
  import { fill, strings } from '../../lib/strings';

  /** Keyed by store, contact and topic. A late reply can only change its own draft and scroll position. */
  let { view, contact, relation, now }: { view: ContactsView; contact: Contact; relation?: ContactRelation; now: number } = $props();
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
  const supported = $derived(relation ? contact.capabilities?.humanLetters === 1 : contact.capabilities?.directMessages === 1);
  type Row = Omit<ContactMessage, 'status'> & { status: ContactMessage['status'] | AgentLetter['status']; author?: string };
  let rows = $state.raw<Row[]>([]);
  let draft = $state('');
  let busy = $state(false);
  let more = $state(false);
  let error = $state('');
  let loading = $state(true);
  let log = $state<HTMLDivElement>();
  let field = $state<HTMLTextAreaElement>();
  let version = 0;
  let attempt: { requestId: string; text: string } | undefined;

  async function load(older = false) {
    const client = owner?.store.client;
    if (!client || owner?.store.connection !== 'ready') return;
    const read = ++version;
    const coreId = contact.coreId;
    try {
      const first = older ? rows[0]?.seq : undefined;
      const topic = relation;
      const cursor = first ? { before: first } : {};
      let page: { messages: Row[]; more: boolean };
      if (topic) {
        const threadId = owner.threadId;
        if (!threadId) return;
        const result = await client.call('contacts.topicHistory', { threadId, coreId, remoteThreadId: topic.remote.threadId, ...cursor });
        const messages = result.messages.map(({ seq, letter: m }): Row => {
          const incoming = m.from.coreId === coreId;
          const author = m.origin === 'contact-human' ? (incoming ? contact.name : labels.you) : (incoming ? topic.remote.title : topic.local.title);
          return { seq, id: m.id, text: m.text, direction: incoming ? 'in' : 'out', at: m.createdAt, status: m.status, author };
        });
        page = { messages, more: result.more };
      } else {
        page = await client.call('contacts.history', { coreId, ...cursor });
      }
      if (read !== version) return;
      const next = page.messages[0]?.seq;
      if (first) rows = [...page.messages, ...rows];
      else rows = next ? [...rows.filter(row => row.seq < next), ...page.messages] : [];
      if (first || rows.length === page.messages.length) more = page.more;
      const through = rows.at(-1)?.seq;
      if (!topic && through && !document.hidden && !older && page.messages.some(row => row.direction === 'in')) {
        void client.call('contacts.read', { coreId, through }).catch(e => { error = errorText(e); });
      }
      const height = log?.scrollHeight ?? 0;
      const follow = loading || !log || height - log.clientHeight - log.scrollTop < 48;
      loading = false;
      await tick();
      if (read !== version || !log) return;
      if (older) log.scrollTop += log.scrollHeight - height;
      else if (follow) log.scrollTop = log.scrollHeight;
    } catch (e) {
      if (read === version) { loading = false; error = errorText(e); }
    }
  }

  $effect(() => {
    const client = owner?.store.client;
    if (!client || owner?.store.connection !== 'ready' || !supported) { loading = false; return; }
    const topic = owner.threadId;
    const refresh = () => { void load(); };
    const off = topic ? client.on('collaboration.changed', p => { if (p.threadId === topic) refresh(); })
      : client.on('contacts.updated', refresh);
    document.addEventListener('visibilitychange', refresh);
    untrack(refresh);
    return () => { version++; off(); document.removeEventListener('visibilitychange', refresh); };
  });

  async function send() {
    const client = owner?.store.client;
    const text = draft.trim();
    if (!client || busy || !text || !supported || owner?.store.connection !== 'ready') return;
    busy = true;
    error = '';
    if (attempt?.text !== text) attempt = { requestId: secureId(), text };
    const coreId = contact.coreId;
    try {
      if (relation) {
        if (!owner.threadId) return;
        await client.call('contacts.sendHuman', { ...attempt, threadId: owner.threadId, to: { coreId, threadId: relation.remote.threadId } });
      } else {
        await client.call('contacts.message', { ...attempt, coreId });
      }
      attempt = undefined;
      draft = '';
      await load();
      if (log) log.scrollTop = log.scrollHeight;
    } catch (e) { error = errorText(e); }
    finally { busy = false; await tick(); field?.focus({ preventScroll: true }); }
  }

  async function cancel(requestId: string) {
    try {
      await view.store.client?.call('contacts.cancelMessage', { coreId: contact.coreId, requestId });
      await load();
    } catch (e) { error = errorText(e); }
  }

  async function end(topic: ContactRelation) {
    const bot = strings.contacts.bot;
    const words = { thread: topic.local.title, contact: topic.contact, remote: topic.remote.title };
    if (await confirm.ask({ title: bot.endTitle, body: fill(bot.endBody, words), confirmLabel: bot.end, cancelLabel: strings.common.cancel, danger: true })) await view.cutRelation(topic.id);
  }
</script>

<div class="chat" data-testid="contact-chat">
  {#if relation}
    <div class="topic">
      <strong>{relation.local.title} ↔ {relation.remote.title}</strong>
      <button type="button" class="ghost icon" title={labels.ending} aria-label={labels.ending} onclick={() => relation && void end(relation)}><X size={15} /></button>
    </div>
  {/if}
  {#if !supported}
    <p class="note">{labels.unavailable}</p>
  {:else}
    <div class="history" bind:this={log} role="log" aria-label={target}>
      {#if more}<button type="button" class="ghost earlier" onclick={() => void load(true)}>{labels.earlier}</button>{/if}
      {#each rows as row (row.direction + row.id)}
        {@const failed = row.status === 'rejected' || row.status === 'expired' || row.status === 'uncertain'}
        <div class="letter" class:mine={row.direction === 'out'}>
          {#if row.author}<strong>{row.author}</strong>{/if}
          <div class="bubble" dir="auto">{row.text}</div>
          <div class="stamp" class:failed>
            <time datetime={new Date(row.at).toISOString()}>{clockTime(row.at, now)}</time>
            {#if row.direction === 'out'}
              {#if row.status === 'delivered'}<CheckCheck size={14} />{:else if failed}<CircleAlert size={13} />{:else if row.status !== 'cancelled'}<Clock size={12} />{/if}
              {labels.status[row.status]}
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
    {:else if contact.link !== 'connected'}<p class="note">{labels.offline}</p>{/if}
    {#if error}<p class="note failed" role="alert">{error}</p>{/if}
    <form onsubmit={event => { event.preventDefault(); void send(); }}>
      <textarea bind:this={field} bind:value={draft} aria-label={target} placeholder={target} rows="1" maxlength="4000" readonly={busy}
        onkeydown={event => {
          if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && !matchMedia('(pointer: coarse)').matches) {
            event.preventDefault(); void send();
          }
        }}></textarea>
      <button type="submit" class="primary icon" title={labels.send} aria-label={labels.send} disabled={!draft.trim() || busy || owner?.store.connection !== 'ready'}><ArrowUp size={18} /></button>
    </form>
  {/if}
</div>

<style>
  .chat { display: grid; min-width: 0; gap: 8px; padding: 12px; background: var(--color-surface); border: 1px solid var(--color-border); border-radius: var(--radius-lg); box-shadow: var(--shadow-e1); }
  .topic, .stamp, form { display: flex; align-items: center; gap: 6px; }
  .topic { justify-content: space-between; padding-left: 6px; overflow-wrap: anywhere; }
  .history { min-height: 160px; max-height: min(45dvh, 500px); overflow-y: auto; overscroll-behavior: contain; overflow-anchor: none; padding: 4px; }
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
  @media (max-width: 720px) { form button { width: var(--touch-target); height: var(--touch-target); } form textarea { font-size: 16px; } }
</style>
