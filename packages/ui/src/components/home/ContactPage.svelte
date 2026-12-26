<script lang="ts">
  import { markFeature } from '@boite/contracts';
  import { onMount, tick } from 'svelte';
  import { Eye, FolderOpen, Inbox, MessageCircle, PanelRight, Pencil, Plus, Trash2, WifiOff, X } from '@lucide/svelte';
  import type { Contact, Project } from '@boite/contracts';
  import { ContactDraft, grantKey, initialsOf, splitRequests, watchContacts, type ContactsView } from '../../lib/contacts.svelte';
  import { confirm } from '../../lib/confirm.svelte';
  import { ago, count, projectName } from '../../lib/format';
  import type { Store } from '../../lib/store.svelte';
  import { fill, strings } from '../../lib/strings';
  import { workspace, type Machine } from '../../lib/workspace.svelte';
  import { contactsShown } from '../../lib/contacts-rail.svelte';
  import InfoTip from '../InfoTip.svelte';
  import MachineIcon from '../MachineIcon.svelte';
  import ProjectChoice from '../ProjectChoice.svelte';
  import ProjectTile from '../ProjectTile.svelte';
  import FingerprintWords from './FingerprintWords.svelte';
  import ContactChat from './ContactChat.svelte';
  import MailCard from './MailCard.svelte';
  import RequestCard from './RequestCard.svelte';
  import SharedAssociations from '../shared/SharedAssociations.svelte';

  /**
   * One contact, picked in the thread list: its name (a click renames it) and
   * how its link stands, its messages waiting for you, what it asks, the projects each side shares with the
   * other, then trust, the address
   * this machine dials a contact it joined (a click changes it), the eight
   * check words and Remove.
   */
  let { view, contact, now }: { view: ContactsView; contact: Contact; now: number } = $props();
  const labels = $derived(strings.contacts);
  const uid = $props.id();
  const drafts = new Map<string | undefined, ContactDraft>();
  function draftFor(id?: string): ContactDraft {
    let draft = drafts.get(id);
    if (!draft) {
      draft = new ContactDraft();
      drafts.set(id, draft);
    }
    return draft;
  }
  let topicId = $state('');
  const topics = $derived((view.state?.relations ?? []).filter(topic => topic.coreId === contact.coreId));
  const topic = $derived(topics.find(item => item.id === topicId));
  let projectsSection = $state<HTMLElement>();
  let detailsSection = $state<HTMLElement>();
  let requestsSection = $state<HTMLDivElement>();

  const pending = $derived(splitRequests(view.state?.requests.filter(request => request.coreId === contact.coreId) ?? []).pending);
  const mail = $derived(view.state?.mail?.filter(letter => letter.coreId === contact.coreId) ?? []);
  const requestCount = $derived(mail.length + pending.length);
  const machines = $derived(workspace.machinesOr(view.store).filter(machine => contactsShown(machine.store)));
  const watched = watchContacts(() => machines);
  // A contact's core identity, never its local nickname, links its copies on our machines.
  const links = $derived(watched().flatMap(entry => {
    const linked = entry.view.state?.contacts.find(candidate => candidate.coreId === contact.coreId);
    return linked ? [{ ...entry, contact: linked }] : [];
  }));
  /** A machine of a linked machine's group: the linked one answers the contact for its projects (`docs/internals/contacts.md`). */
  function linkFor(machine: Machine): (typeof links)[number] | undefined {
    const direct = links.find(entry => entry.machine.store === machine.store);
    if (direct) return direct;
    const group = machine.store.group;
    if (!group?.self) return undefined;
    const grouped = links.filter(entry => entry.machine.store.group?.id === group.id && entry.machine.store.connection === 'ready');
    return grouped.find(entry => entry.view === view) ?? grouped[0];
  }
  const shareMachines = $derived(machines.filter(machine => machine.store.connection === 'ready' && linkFor(machine) !== undefined));
  /** A grant names the member that holds its project; none, the linked machine itself. */
  function homeOf(entry: (typeof links)[number], machineId: string | undefined): Machine | undefined {
    return machineId ? machines.find(machine => machine.store.group?.self === machineId) : entry.machine;
  }
  const shared = $derived(links.flatMap(entry => entry.contact.grants.map(grant => {
    const home = homeOf(entry, grant.machine);
    return {
      ...entry, grant, home,
      project: home?.store.projects.find(project => project.id === grant.projectId)
    };
  })));
  function unshared(owner: Store): Project[] {
    const machine = machines.find(entry => entry.store === owner);
    if (!machine || !linkFor(machine)) return [];
    return owner.projects.filter(project => project.kind !== 'drafts' && !project.archived && !shared.some(entry => entry.home?.store === owner && entry.grant.projectId === project.id));
  }
  async function share(owner: Store, project: Project) {
    const machine = machines.find(entry => entry.store === owner);
    const link = machine ? linkFor(machine) : undefined;
    if (!link || owner.connection !== 'ready' || link.machine.store.connection !== 'ready') return;
    const target = link.view;
    await target.grant(contact.coreId, project.id, undefined, link.machine.store === owner ? undefined : owner.group?.self);
    // Errors from another machine belong on the page where the action started.
    view.error = target.error;
  }
  let editing = $state(false);
  let draft = $state('');
  let field = $state<HTMLInputElement>();
  let nameButton = $state<HTMLButtonElement>();

  async function startRename() {
    draft = contact.name;
    editing = true;
    await tick();
    field?.focus();
    field?.select();
  }
  let addressing = $state(false);
  let address = $state('');
  let addressField = $state<HTMLInputElement>();
  let addressButton = $state<HTMLButtonElement>();
  /** Why the core refused the last address, under the row: the page's banner sits out of sight on a phone scrolled down to it. */
  let addressError = $state('');
  async function startAddress() {
    // A refused address comes back to be corrected, not retyped.
    if (!addressError) address = contact.url ?? '';
    addressing = true;
    await tick();
    addressField?.focus();
    addressField?.select();
  }
  async function endAddress(save: boolean) {
    if (!addressing) return;
    addressing = false;
    const url = address.trim();
    if (save && url && url !== contact.url) {
      await view.readdress(contact.coreId, url);
      addressError = view.error;
      view.error = '';
    } else addressError = '';
    await tick();
    addressButton?.focus();
  }
  async function endRename(save: boolean) {
    if (!editing) return;
    editing = false;
    const name = draft.trim();
    if (save && name && name !== contact.name) await view.rename(contact.coreId, name);
    await tick();
    nameButton?.focus();
  }

  function nameOf(project: Project | undefined, projectId: string): string {
    return project ? projectName(project) : projectId;
  }
  async function stopSharing(owner: ContactsView, projectId: string, machine: string | undefined, name: string) {
    const ok = await confirm.ask({
      title: fill(labels.closeTitle, { project: name, name: contact.name }),
      body: fill(labels.closeBody, { name: contact.name }),
      confirmLabel: labels.closeConfirm,
      cancelLabel: labels.requests.cancel,
      danger: true
    });
    if (ok) { await owner.revoke(contact.coreId, projectId, machine); view.error = owner.error; }
  }
  async function readAccess(owner: ContactsView, projectId: string, machine: string | undefined, checked: boolean) {
    await owner.grant(contact.coreId, projectId, checked, machine);
    view.error = owner.error;
  }
  async function remove() {
    const ok = await confirm.ask({
      title: fill(labels.removeTitle, { name: contact.name }),
      body: labels.removeBody,
      confirmLabel: labels.remove,
      cancelLabel: labels.requests.cancel,
      danger: true
    });
    if (!ok) return;
    await view.remove(contact.coreId);
    // Gone from the list, so the page goes back to the one that adds a contact.
    if (!view.state?.contacts.some(entry => entry.coreId === contact.coreId)) view.store.showHome();
  }
  /**
   * Requests, projects and details sit in a drawer beside the chat: docked on
   * a wide page, over the chat on a narrower one, the whole screen on a phone.
   * A contact with no chat here (held by another machine, or a core that
   * offers none) shows them in the page's place instead.
   */
  type Section = 'requests' | 'projects' | 'details';
  const chatShown = $derived(!contact.heldBy && !!(contact.capabilities?.directMessages || contact.latest || topics.length));
  let section = $state<Section | null>(null);
  const open = $derived(!chatShown || section !== null);
  let width = $state(0);
  const covered = $derived(chatShown && open && width < 1040);
  let drawerPage = $state<HTMLElement>();
  let drawerHead = $state<HTMLElement>();
  let mailSection = $state<HTMLElement>();
  let requestsCard = $state<HTMLElement>();
  /** The button that opened the drawer gets the focus back when it closes. */
  let opener: HTMLElement | null = null;

  async function show(next: Section, from?: HTMLElement, focus = true) {
    if (from) opener = from;
    section = next;
    await tick();
    const target = next === 'requests' ? mailSection ?? requestsCard ?? requestsSection : next === 'projects' ? projectsSection : detailsSection;
    if (drawerPage && target) {
      // The card's title hangs above it: scroll to that, inside the drawer only.
      const head = target.querySelector('h2') ?? target;
      drawerPage.scrollTop += head.getBoundingClientRect().top - drawerPage.getBoundingClientRect().top - 12;
    }
    if (focus && chatShown) drawerHead?.focus({ preventScroll: true });
  }
  async function hide() {
    if (!chatShown || section === null) return;
    section = null;
    await tick();
    opener?.focus({ preventScroll: true });
    opener = null;
  }
  // Opened from a waiting request or letter (the notice's Review, the list's count), the page shows it first.
  onMount(() => { if (requestCount && chatShown) void show('requests', undefined, false); });

  markFeature('boite-feature:contacts');
</script>

<div class="frame" bind:clientWidth={width}>
<div class="contact" class:open class:inline={!chatShown} data-section={section ?? undefined}>
  <div class="main" inert={covered}>
    <header class="who" data-link={contact.link} data-testid="contact-{contact.coreId}">
      <span class="avatar" aria-hidden="true">{initialsOf(contact.name)}<span class="dot"></span></span>
      <div class="who-text">
        {#if editing}
          <input class="name-field" bind:this={field} bind:value={draft} aria-label={labels.nameLabel} maxlength="80" data-testid="contact-name-input"
            onkeydown={event => { if (event.key === 'Enter') { event.preventDefault(); void endRename(true); } else if (event.key === 'Escape') { event.preventDefault(); void endRename(false); } }}
            onblur={() => void endRename(true)} />
        {:else}
          <h1><button type="button" class="name" bind:this={nameButton} title={fill(labels.rename, { name: contact.name })} onclick={startRename} data-testid="contact-name">
            <span>{contact.name}</span><Pencil size={13} strokeWidth={2} aria-hidden="true" />
          </button></h1>
        {/if}
        <p>
          <span class="link" data-testid="contact-link" title={contact.lastSeenAt ? fill(labels.lastSeen, { time: ago(contact.lastSeenAt, now) }) : undefined}>{labels.link[contact.link]}</span>
          <span class="machine-name mono">{contact.machine}</span>
        </p>
      </div>
      <nav aria-label={contact.name}>
        {#if requestCount}
          <button type="button" class="ghost" aria-pressed={section === 'requests'} aria-controls="{uid}-drawer" title={labels.chat.requests} aria-label="{labels.chat.requests} {requestCount}"
            onclick={event => section === 'requests' ? void hide() : void show('requests', event.currentTarget)} data-testid="contact-show-requests">
            <Inbox size={16} aria-hidden="true" /><span class="ui-label">{labels.chat.requests}</span><b>{requestCount}</b>
          </button>
        {/if}
        <button type="button" class="ghost" aria-pressed={section === 'projects'} aria-controls="{uid}-drawer" title={labels.chat.projects} aria-label={labels.chat.projects}
          onclick={event => section === 'projects' ? void hide() : void show('projects', event.currentTarget)} data-testid="contact-show-projects">
          <FolderOpen size={16} aria-hidden="true" /><span class="ui-label">{labels.chat.projects}</span>
        </button>
        <button type="button" class="ghost" aria-pressed={section === 'details'} aria-controls="{uid}-drawer" title={labels.chat.settings} aria-label={labels.chat.settings}
          onclick={event => section === 'details' ? void hide() : void show('details', event.currentTarget)} data-testid="contact-show-details">
          <PanelRight size={16} aria-hidden="true" /><span class="ui-label">{labels.chat.settings}</span>
        </button>
      </nav>
    </header>

    {#if chatShown}
      <div class="column">
        {#if contact.link !== 'connected'}
          <div class="repair" role="status" data-testid="contact-repair">
            <WifiOff size={15} aria-hidden="true" />
            <span>{contact.role === 'host' ? labels.chat.waiting : contact.lan ? labels.chat.lan : contact.url?.startsWith('https:') ? labels.chat.funnel : labels.chat.tailscale}</span>
            {#if contact.role === 'guest' && contact.url}
              <button class="ghost" disabled={view.isBusy(`update:${contact.coreId}`) || view.store.connection !== 'ready'}
                onclick={() => contact.url && void view.readdress(contact.coreId, contact.url)} data-testid="contact-reconnect">{labels.chat.retry}</button>
            {/if}
          </div>
        {/if}
        {#if requestCount && section !== 'requests'}
          <div class="waiting" data-testid="contact-waiting">
            <Inbox size={15} aria-hidden="true" />
            <span>{fill(labels.chat.requestsWaiting, { count: count(requestCount) })}</span>
            <button type="button" class="ghost" onclick={event => void show('requests', event.currentTarget)}>{labels.chat.review}</button>
          </div>
        {/if}
        <!-- A private history stays readable after the contact's core stops offering private messages (`latest`). -->
        {#if topics.length}
          <div class="topics" role="group" aria-label={labels.chat.agents}>
            <button class="ghost" data-testid="contact-private" aria-pressed={!topic} onclick={() => topicId = ''}><MessageCircle size={14} aria-hidden="true" /><span>{labels.chat.private}</span>
              {#if contact.latest?.unread}<b>{contact.latest.unread}</b>{/if}
            </button>
            {#each topics as item (item.id)}
              <button class="ghost" aria-pressed={topic === item} title={item.remote.title} onclick={() => topicId = item.id} data-testid="contact-topic-{item.id}">
                <span>{item.local.title}</span>
              </button>
            {/each}
          </div>
        {/if}
        {#key topic?.id}
          <ContactChat {covered} {view} {contact} {now} relation={topic} draft={draftFor(topic?.id)} />
        {/key}
      </div>
    {/if}
  </div>

  {#if chatShown}
    <button type="button" class="scrim" tabindex="-1" aria-hidden="true" onclick={() => void hide()}></button>
  {/if}
  <!-- Mounted closed too: keep drafts when switching between chat and settings. -->
  <aside id="{uid}-drawer" class="drawer" inert={!open} aria-hidden={!open} aria-labelledby="{uid}-drawer-title" data-testid="contact-drawer"
    onkeydown={event => { if (event.key === 'Escape' && chatShown && !event.defaultPrevented) { event.preventDefault(); void hide(); } }}>
    {#if chatShown}
      <div class="drawer-head">
        <h2 id="{uid}-drawer-title" tabindex="-1" bind:this={drawerHead}>{section === 'projects' ? labels.chat.projects : section === 'requests' ? labels.chat.requests : labels.chat.settings}</h2>
        <button type="button" class="ghost icon" title={labels.chat.close} aria-label={labels.chat.close} onclick={() => void hide()} data-testid="contact-drawer-close"><X size={16} /></button>
      </div>
    {:else}
      <h2 id="{uid}-drawer-title" class="visually-hidden">{labels.chat.settings}</h2>
    {/if}
    <div class="page" bind:this={drawerPage}>
      <div bind:this={requestsSection}></div>
      {#if mail.length}
        <section class="card" bind:this={mailSection} data-testid="contact-mail">
          <h2 class="ui-label-box"><span class="ui-label">{labels.mail.title}</span><InfoTip topic={labels.mail.title} text={labels.mail.tip} /></h2>
          {#each mail as letter (letter.id)}<MailCard {view} {letter} {now} />{/each}
        </section>
      {/if}

      {#if pending.length}
        <section class="card" bind:this={requestsCard} data-testid="contact-requests">
          <h2>{labels.requests.title}</h2>
          {#each pending as request (request.id)}<RequestCard {view} {request} {now} />{/each}
        </section>
      {/if}

      <section class="card" bind:this={projectsSection} data-testid="contact-shared">
        <h2>{fill(labels.youShare, { name: contact.name })}</h2>
        {#each shared as { grant, project, machine, home, view: owner } (JSON.stringify([machine.id, grant.machine ?? null, grant.projectId]))}
          {@const name = nameOf(project, grant.name ?? grant.projectId)}
          {@const busy = machine.store.connection !== 'ready' || owner.isBusy(grantKey(contact.coreId, grant.projectId, grant.machine))}
          <div class="switch-row grant" data-testid="contact-grant-{grant.projectId}" data-machine-id={home?.id ?? grant.machine}>
            <span class="text project">{#if project && home}<ProjectTile {project} store={home.store} />{/if}<span class="ui-label">{name}</span>{#if home && machines.length > 1}<span class="machine"><MachineIcon icon={home.icon} os={home.store.core?.os} size={12} /><span class="ui-label">{home.label}</span></span>{/if}</span>
            <label class="read" title={labels.readTip}>
              <Eye size={14} strokeWidth={2} aria-hidden="true" /><span class="ui-label">{labels.read}</span>
              <input type="checkbox" role="switch" checked={grant.readThreads} aria-label={fill(labels.readLabel, { name: contact.name, project: name })}
                disabled={busy} data-testid="contact-read-{grant.projectId}"
                onchange={event => void readAccess(owner, grant.projectId, grant.machine, event.currentTarget.checked)} />
            </label>
            <button type="button" class="ghost icon" aria-label={fill(labels.closeProject, { project: name })} title={fill(labels.closeProject, { project: name })}
              disabled={busy}
              data-testid="contact-revoke-{grant.projectId}" onclick={() => void stopSharing(owner, grant.projectId, grant.machine, name)}><X size={15} /></button>
          </div>
          {#if home}<SharedAssociations store={home.store} contact={owner.state?.contacts.find(c => c.coreId === contact.coreId) ?? contact} projectId={grant.projectId} />{/if}
        {:else}
          <p class="hint none">{labels.nothingOpen}</p>
        {/each}
        <div class="share">
          <ProjectChoice store={view.store} selection={{ machines: shareMachines, projects: unshared, onpick: (owner, project) => void share(owner, project), label: fill(labels.openTo, { name: contact.name }), empty: labels.noProject }} testid="contact-open-{contact.coreId}">
            <Plus size={14} /><span class="ui-label">{labels.openProject}</span>
          </ProjectChoice>
        </div>
      </section>

      <section class="card" data-testid="contact-offers">
        <h2>{fill(labels.theyShare, { name: contact.name })}</h2>
        {#each contact.offers as offer (JSON.stringify([offer.sharedProject?.ownerCoreId ?? contact.coreId, offer.sharedProject?.coreId ?? contact.coreId, offer.projectId]))}
          <div class="switch-row" data-testid="contact-offer-{offer.projectId}">
            <span class="text project"><span class="initial" aria-hidden="true">{initialsOf(offer.name).slice(0, 1)}</span><span class="ui-label">{offer.name}</span></span>
          </div>
        {:else}
          <p class="hint none">{labels.nothingOpen}</p>
        {/each}
      </section>

      <section class="card" bind:this={detailsSection}>
        <h2>{labels.about}</h2>
        <label class="switch-row" for="{uid}-trusted">
          <span class="text ui-label-box"><span class="ui-label" id="{uid}-trusted-name">{labels.trusted}</span><InfoTip topic={labels.trusted} text={labels.trustedTip} /></span>
          <input id="{uid}-trusted" aria-labelledby="{uid}-trusted-name" type="checkbox" role="switch" checked={contact.trusted} disabled={view.isBusy(`update:${contact.coreId}`)}
            data-testid="contact-trusted" onchange={event => void view.trust(contact.coreId, event.currentTarget.checked)} />
        </label>
        {#if contact.role === 'guest' && contact.url}
          <div class="switch-row" data-testid="contact-address">
            <span class="text address">
              <span class="ui-label-box"><span class="ui-label" id="{uid}-address-name">{labels.address}</span><InfoTip topic={labels.address} text={labels.addressTip} /></span>
              {#if addressing}
                <input class="mono" bind:this={addressField} bind:value={address} aria-labelledby="{uid}-address-name" spellcheck="false" autocomplete="off" maxlength="2048" data-testid="contact-address-input"
                  onkeydown={event => { if (event.key === 'Enter') { event.preventDefault(); void endAddress(true); } else if (event.key === 'Escape') { event.preventDefault(); void endAddress(false); } }}
                  onblur={() => void endAddress(true)} />
              {:else}
                <span class="hint mono">{contact.url}</span>
              {/if}
              {#if addressError}<span class="failed" role="alert" data-testid="contact-address-error">{addressError}</span>{/if}
            </span>
            <button type="button" class="ghost icon" bind:this={addressButton} aria-label={labels.addressEdit} title={labels.addressEdit} disabled={addressing || view.isBusy(`update:${contact.coreId}`)}
              data-testid="contact-address-edit" onclick={() => void startAddress()}><Pencil size={14} /></button>
          </div>
        {/if}
        <div class="switch-row stacked">
          <span class="text">
            <span class="ui-label-box"><span class="ui-label">{labels.words}</span><InfoTip topic={labels.words} text={labels.wordsTip} /></span>
            <span class="hint">{labels.role[contact.role]} · {fill(labels.added, { time: ago(contact.addedAt, now) })}</span>
          </span>
          <FingerprintWords fingerprint={contact.fingerprint} testid="contact-words" />
        </div>
        <div class="switch-row">
          <span class="text">
            <span class="ui-label">{labels.remove}</span>
            <span class="hint">{labels.removeHint}</span>
          </span>
          <button type="button" class="danger" disabled={view.isBusy(`remove:${contact.coreId}`)} onclick={() => void remove()} data-testid="contact-remove">
            <Trash2 size={14} /><span class="ui-label">{labels.remove}</span>
          </button>
        </div>
      </section>
    </div>
  </aside>
</div>
</div>

<style>
  /*
   * The page is the conversation: a header with who it is and the doors to the
   * rest, then the chat to the card's foot. The drawer holds the rest.
   */
  .frame { height: 100%; min-height: 0; container: contact / inline-size; }
  .contact { --drawer-width: 400px; position: relative; display: grid; grid-template-columns: minmax(0, 1fr); height: 100%; min-height: 0; overflow: hidden; }
  .main { display: flex; flex-direction: column; min-width: 0; min-height: 0; }
  .column { flex: 1; display: flex; flex-direction: column; gap: 10px; width: 100%; max-width: 860px; min-height: 0; margin: 0 auto; padding: 12px 20px 16px; }
  .column > :global(.chat) { flex: 1; }

  .who { --tone: var(--color-subtle); display: flex; align-items: center; gap: 12px; min-width: 0; padding: 12px 16px 12px 20px; border-bottom: 1px solid var(--color-border); }
  .who[data-link='connected'] { --tone: var(--color-success); }
  .who[data-link='connecting'] { --tone: var(--color-muted-foreground); }
  .avatar { position: relative; flex: none; display: grid; place-items: center; width: 40px; height: 40px; border-radius: 50%; background: var(--color-active); color: var(--color-foreground); font-size: var(--text-md); font-weight: 700; }
  .dot { position: absolute; right: 0; bottom: 0; width: 11px; height: 11px; border-radius: 50%; background: var(--tone); box-shadow: 0 0 0 2px var(--color-background); }
  .who-text { flex: 1; display: grid; gap: 2px; min-width: 0; }
  .who h1 { margin: 0; min-width: 0; font-size: var(--text-md); line-height: 1.3; }
  .name { display: inline-flex; align-items: center; gap: 8px; max-width: 100%; height: auto; min-height: 0; padding: 0 6px; margin-left: -6px; border: 0; border-radius: var(--radius-sm); background: none; color: var(--color-foreground); font: inherit; }
  .name span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .name :global(svg) { flex: none; opacity: 0; color: var(--color-muted-foreground); transition: opacity var(--dur-2) var(--ease-out-quint); }
  .name:hover { background: var(--color-hover); }
  .name:hover :global(svg), .name:focus-visible :global(svg) { opacity: 1; }
  .name-field { width: min(100%, 280px); font-size: var(--text-md); font-weight: 600; }
  .who p { display: flex; align-items: baseline; gap: 8px; min-width: 0; margin: 0; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .link { flex: none; color: var(--tone); font-weight: 600; }
  .machine-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .mono { font-family: var(--font-mono); font-size: var(--text-xs); }

  nav, .topics { display: flex; align-items: center; gap: 2px; }
  nav { flex: none; }
  nav button, .topics button { display: inline-flex; align-items: center; gap: 6px; background: transparent; padding: 0 10px; color: var(--color-muted-foreground); }
  nav button:hover, .topics button:hover { background: var(--color-hover); color: var(--color-foreground); }
  nav button[aria-pressed='true'], .topics button[aria-pressed='true'] { background: var(--color-active); color: var(--color-foreground); }
  .topics button[aria-pressed='true'] { font-weight: 600; }
  b { font-size: var(--text-xs); font-variant-numeric: tabular-nums; background: var(--color-active); border-radius: var(--radius-md); padding: 1px 5px; }
  nav b { background: var(--color-accent-soft); color: var(--color-foreground); }

  /* What stands between the owner and the chat: the link down, answers waiting. One line each, its action at the end. */
  .repair, .waiting { display: flex; align-items: center; gap: 8px; min-width: 0; padding: 6px 6px 6px 12px; border-radius: var(--radius-md); background: var(--color-surface-2); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .repair > span, .waiting > span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
  .repair > :global(svg), .waiting > :global(svg) { flex: none; }
  .repair button, .waiting button { flex: none; color: var(--color-foreground); }
  .waiting > :global(svg) { color: var(--color-accent); }

  .topics { flex: none; overflow-x: auto; padding: 2px 0; scrollbar-width: none; }
  .topics button { flex: none; max-width: 70%; }
  .topics span { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }

  /* The drawer over the chat; docked beside it once the page has room for both (below). */
  .drawer { position: absolute; z-index: 4; inset: 0 0 0 auto; display: flex; flex-direction: column; width: min(var(--drawer-width), 100%); min-height: 0; background: var(--color-background); border-left: 1px solid var(--color-border); box-shadow: var(--shadow-overlay); transform: translateX(100%); visibility: hidden; transition: transform var(--dur-3) var(--ease-out-quint), visibility 0s linear var(--dur-3); }
  .open .drawer { transform: none; visibility: visible; transition: transform var(--dur-3) var(--ease-out-quint), visibility 0s; }
  .scrim { position: absolute; z-index: 3; inset: 0; display: none; width: auto; height: auto; padding: 0; border: 0; border-radius: 0; background: var(--sheet-scrim); }
  .open .scrim { display: block; animation: fade var(--dur-2) var(--ease-out-quint) var(--motion-lead); }
  .drawer-head { display: flex; flex: none; align-items: center; justify-content: space-between; gap: 8px; min-height: 65px; padding: 0 12px 0 20px; border-bottom: 1px solid var(--color-border); }
  .drawer-head h2 { margin: 0; font-size: var(--text-md); outline: none; }
  /* The cards keep the settings grammar (settings.css) in a column the drawer's width. */
  .drawer .page { flex: 1; min-height: 0; height: auto; padding: 4px 20px 32px; }
  @container contact (min-width: 1040px) {
    .contact.open:not(.inline) { grid-template-columns: minmax(0, 1fr) var(--drawer-width); }
    .contact:not(.inline) .drawer { position: static; width: auto; box-shadow: none; transition: none; }
    .open .scrim { display: none; }
  }

  /* No chat with this contact here: the drawer's cards are the page. */
  .inline .drawer { position: static; width: 100%; max-width: calc(var(--settings-width) + 2 * var(--settings-gutter)); margin: 0 auto; border-left: 0; box-shadow: none; transform: none; visibility: visible; transition: none; }
  .inline .drawer .page { padding: 12px var(--settings-gutter) 40px; }
  .inline { grid-template-rows: auto minmax(0, 1fr); }
  .inline .main { min-height: auto; }

  /* The address under its label, the field in its place while it is changed. */
  .address .hint { overflow-wrap: anywhere; }
  .address input { display: block; width: 100%; margin-top: var(--space-1); }
  .address .failed { display: block; margin-top: var(--space-1); color: var(--color-danger); font-size: var(--text-xs); overflow-wrap: anywhere; }
  .project { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .project .ui-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .machine { display: inline-flex; align-items: center; gap: 4px; min-width: 0; margin-left: auto; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .machine :global(svg) { flex: none; }
  .initial { display: grid; flex: none; place-items: center; width: 18px; height: 18px; border-radius: var(--radius-sm); background: var(--color-active); color: var(--color-foreground); font-size: var(--text-xs); font-weight: 700; }
  .read { display: inline-flex; flex: none; align-items: center; gap: 6px; color: var(--color-muted-foreground); font-size: var(--text-sm); cursor: pointer; }
  .none { margin: 0 0 12px; }
  .share { padding-top: 12px; }
  .switch-row + .share { border-top: 1px solid var(--color-border); }
  .share :global(.trigger) { gap: 6px; }
  /* In the drawer's width a shared project's name takes its own line; Read and Stop sharing go under it, on the right. */
  .contact:not(.inline) .grant { flex-wrap: wrap; row-gap: 4px; }
  .contact:not(.inline) .switch-row.grant .project { flex: 1 0 100%; }
  .contact:not(.inline) .grant .read { margin-left: auto; }
  /* The eight words take the row's width under its words, as keycaps. */
  :global(.settings .page) .stacked { flex-direction: column; align-items: stretch; gap: 12px; }

  @media (prefers-reduced-motion: reduce) { .name :global(svg), .drawer, .open .drawer { transition: none; } .open .scrim { animation: none; } }
  :global(html[data-motion='reduced']) :is(.name :global(svg), .drawer) { transition: none; }
  :global(html[data-motion='reduced']) .open .scrim { animation: none; }
  @container contact (max-width: 760px) {
    /* The doors keep their icons and counts; their names stay in the titles. */
    nav .ui-label { display: none; }
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .who { gap: 10px; padding: 8px 8px 8px 14px; }
    .avatar { width: 36px; height: 36px; font-size: var(--text-sm); }
    .column { padding: 10px 10px max(10px, env(safe-area-inset-bottom)); }
    nav button, .topics button, .repair button, .waiting button { min-height: var(--touch-target); }
    nav button { min-width: var(--touch-target); justify-content: center; padding: 0 8px; }
    .name :global(svg) { opacity: 1; }
    .switch-row button.icon, .drawer-head button { width: var(--touch-target); height: var(--touch-target); }
    /* A phone's drawer is the whole screen, entered from the right like a page. */
    .drawer { width: 100%; border-left: 0; box-shadow: none; }
    .drawer-head { min-height: 56px; padding: 0 6px 0 16px; }
    .drawer .page { padding: 4px 14px max(32px, env(safe-area-inset-bottom)); }
    .inline .drawer .page { padding: 8px 14px 40px; }
    .grant { flex-wrap: wrap; row-gap: 4px; }
    .switch-row.grant .project { flex: 1 0 100%; }
    .grant .read { margin-left: auto; }
  }
</style>
