<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import SettingSwitch from './SettingSwitch.svelte';
  import { lockedBy } from '../lib/policy';
  import { workspace } from '../lib/workspace.svelte';
  import { tick, untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { ChevronDown, ChevronRight, FileDown, Bug } from '@lucide/svelte';
  import { ATTACHMENT_MAX_BYTES, buildTrack, formatLogDuration, LOG_LEVELS, type CoreLogLevel, type CoreLogRecord, type CoreLogsQuery, type DiagnosticsFileExport, type DiagnosticProblem, type DiagnosticSummary, type LogOrigin } from '@boite/contracts';
  import InfoTip from './InfoTip.svelte';
  import Menu from './Menu.svelte';
  import DiagnosticsReport from './DiagnosticsReport.svelte';
  import { browserDownload, saveAttachment, saveAttachmentUrl, type SavedAttachment } from '../lib/attachment-save';
  import { coreHref } from '../lib/endpoint';
  import { desktopShell } from '../lib/shell-platform';
  import { bytes, count, exactTime, millis, relativeTime, time } from '../lib/format';
  import { errorText, olderCore } from '../lib/errors';
  import { fill, strings } from '../lib/strings';
  import { activeLocale } from '../lib/i18n.svelte';
  import type { Store } from '../lib/store.svelte';
  import { recall } from '../lib/page-memory';

  /**
   * Settings > Diagnostics, in the order a person reads it to report a
   * problem: how the last day went and the two ways to send it (an issue
   * draft, the anonymized export), the problems grouped, then the raw log,
   * folded until asked for. Owner only: `core.logs` and `diagnostics.*`
   * refuse anyone else.
   */
  let { store, onopenthread }: { store: Store; onopenthread?: () => void } = $props();
  const uid = $props.id();
  const PAGE = 200;
  const KEPT = 2000;
  /** How often an open, visible page reads the records written since its newest. */
  const LIVE_MS = 3000;
  const PERIODS = { '15m': 15 * 60_000, '1h': 3_600_000, '24h': 86_400_000, '7d': 7 * 86_400_000 } as const;
  type Period = keyof typeof PERIODS;
  const ORIGINS: LogOrigin[] = ['core', 'shell', 'ui'];
  const s = $derived(strings.diagnostics);

  const kept = recall(() => store, 'diagnostics', () => summary && { summary: $state.snapshot(summary), at: summaryAt });
  let summary: DiagnosticSummary | null = $state(kept?.summary ?? null);
  /** When `summary` arrived: the uptime it carries counts on from there. */
  let summaryAt: number = $state(kept?.at ?? 0);
  let now = $state(Date.now());
  let failure = $state('');
  let records = $state<CoreLogRecord[]>([]);
  let loading = $state(false);
  let older = $state(false);
  let minLevel = $state<CoreLogLevel>('info');
  let origin = $state<LogOrigin | null>(null);
  let threadId = $state<string | null>(null);
  let typed = $state('');
  let search = $state('');
  let period = $state<Period>('24h');
  const open = new SvelteSet<string>();
  const openProblems = new SvelteSet<string>();
  let list = $state<HTMLDivElement>();
  let exporting = $state(false);
  let exportNote = $state('');
  let reporting = $state(false);
  const reportsLocked = $derived(lockedBy(store.policy, 'issueReports') !== null);
  // Closed by the lock, the report dialog does not reopen when it lifts.
  $effect(() => { if (reportsLocked) reporting = false; });
  /**
   * The machine's core predates the anonymized log (#411): it still answers
   * `core.logs`, so the log reads, but the status, the export and the report
   * would only fail. Its summary says so once and those actions stay off.
   */
  let outdated = $state(false);
  /** The machine's facts and the raw log stay folded: most visits only report or export. */
  let about = $state(false);
  let logOpen = $state(false);
  /** A search result or link to the log opens it; an outdated core has nothing else to show. */
  $effect(() => { if (store.settingsSection?.id === 'settings-diagnostics-log' || store.settingsSection?.id === 'diagnostics-log') untrack(() => { logOpen = true; }); });
  let logShown = $derived(logOpen || outdated);
  // The uptime counts while the machine's facts are shown.
  $effect(() => {
    if (!about) return;
    now = Date.now();
    const timer = setInterval(() => { now = Date.now(); }, 1000);
    return () => clearInterval(timer);
  });

  // The search waits for a pause in the typing rather than asking on every key.
  $effect(() => {
    const value = typed.trim();
    const timer = setTimeout(() => { search = value; }, 300);
    return () => clearTimeout(timer);
  });

  let query = $derived<Omit<CoreLogsQuery, 'limit'>>({
    minLevel,
    ...(origin ? { origin } : {}),
    ...(threadId ? { threadId } : {}),
    ...(search ? { search: search.slice(0, 200) } : {})
  });

  // The status and the problems: once per connection.
  $effect(() => {
    const client = store.client;
    if (!client || !store.owner || store.connection !== 'ready') return;
    let active = true;
    failure = '';
    outdated = false;
    client.call('diagnostics.summary', {})
      .then(value => { if (active) { summary = value; summaryAt = Date.now(); now = summaryAt; } })
      .catch(error => {
        if (!active) return;
        if (olderCore(error)) { outdated = true; return; }
        failure = fill(s.failed, { reason: errorText(error) });
      });
    return () => { active = false; };
  });

  /** The newest page of the filters, oldest first so the newest sits at the bottom. */
  $effect(() => {
    const client = store.client;
    const filters = query;
    const since = Date.now() - PERIODS[period];
    if (!logShown || !client || !store.owner || store.connection !== 'ready') return;
    let active = true;
    loading = true;
    open.clear();
    client.call('core.logs', { ...filters, since, limit: PAGE })
      .then(page => {
        if (!active) return;
        records = page.slice().reverse();
        older = page.length === PAGE;
        void tick().then(() => { if (list) list.scrollTop = list.scrollHeight; });
      })
      .catch(error => { if (active) { records = []; failure = fill(s.failed, { reason: errorText(error) }); } })
      .finally(() => { if (active) loading = false; });
    return () => { active = false; };
  });

  // New records while the page is open and visible, read back every few seconds:
  // what the shell and the clients wrote too, with each record's own id, origin
  // and agent, which the live core.log event does not carry.
  $effect(() => {
    const client = store.client;
    const filters = query;
    if (!logShown || !client || !store.owner || store.connection !== 'ready') return;
    let active = true;
    let reading = false;
    const poll = async (): Promise<void> => {
      if (!active || reading || loading || document.visibilityState !== 'visible') return;
      reading = true;
      try {
        const newest = untrack(() => records.at(-1)?.at) ?? Date.now() - PERIODS[untrack(() => period)];
        const known = new Set(untrack(() => records).map(record => record.id));
        // Newest first. A burst past one page is read back page by page down to the newest row
        // shown (`until` is inclusive, ids already read are dropped), up to what the page keeps.
        const fresh: CoreLogRecord[] = [];
        let until: number | undefined;
        for (let pages = 0; pages < KEPT / PAGE; pages += 1) {
          const page = await client.call('core.logs', { ...filters, since: newest, ...(until === undefined ? {} : { until }), limit: PAGE });
          if (!active) return;
          const added = page.filter(record => !known.has(record.id));
          for (const record of added) known.add(record.id);
          fresh.push(...added);
          if (page.length < PAGE || added.length === 0) break;
          until = page.at(-1)!.at;
        }
        if (fresh.length === 0) return;
        fresh.reverse();
        const element = list;
        const atBottom = element ? element.scrollHeight - element.scrollTop - element.clientHeight < 24 : true;
        const next = [...untrack(() => records), ...fresh];
        // Rows dropped from the top are still in the files: Load older brings them back.
        if (next.length > KEPT) older = true;
        records = next.slice(-KEPT);
        if (atBottom) void tick().then(() => { if (element) element.scrollTop = element.scrollHeight; });
      } catch { /* The next read tries again; the page keeps what it shows. */ }
      finally { reading = false; }
    };
    const timer = setInterval(() => void poll(), LIVE_MS);
    return () => { active = false; clearInterval(timer); };
  });

  async function loadOlder() {
    const client = store.client;
    const first = records[0];
    if (!client || !first || loading) return;
    loading = true;
    const element = list;
    const before = element ? element.scrollHeight - element.scrollTop : 0;
    try {
      const page = await client.call('core.logs', { ...query, since: Date.now() - PERIODS[period], until: first.at, limit: PAGE });
      if (store.client !== client) return;
      const known = new Set(records.map(record => record.id));
      const fresh = page.filter(record => !known.has(record.id)).reverse();
      records = [...fresh, ...records];
      older = page.length === PAGE && fresh.length > 0;
      // The rows already read stay under the eye; the older ones grow above.
      void tick().then(() => { if (element) element.scrollTop = element.scrollHeight - before; });
    } catch (error) {
      failure = fill(s.failed, { reason: errorText(error) });
    } finally { loading = false; }
  }

  function threadTitle(id: string): string | null {
    return store.rowOf(id)?.title ?? null;
  }

  /** The thread opens on its own machine, the one this page shows, which may not be the window's. */
  function openThread(id: string) {
    const owner = store;
    onopenthread?.();
    void workspace.select(owner, id);
  }

  let levelItems = $derived(LOG_LEVELS.map(level => ({ id: level, label: s.atLeast[level], active: level === minLevel })));
  let originItems = $derived([{ id: 'all', label: s.origins.all, active: origin === null }, ...ORIGINS.map(id => ({ id, label: s.origins[id], active: origin === id }))]);
  let periodItems = $derived((Object.keys(PERIODS) as Period[]).map(id => ({ id, label: s.periods[id], active: id === period })));
  let threadItems = $derived([
    { id: '', label: s.allThreads, active: threadId === null },
    ...store.threads.filter(thread => !thread.archived).sort((a, b) => b.updatedAt - a.updatedAt).slice(0, 40)
      .map(thread => ({ id: thread.id, label: thread.title || thread.id, active: thread.id === threadId }))
  ]);
  let threadLabel = $derived(threadId === null ? s.allThreads : threadTitle(threadId) ?? threadId);

  /** The day only when it is not today: most of what is read here is from the last hours. */
  function stamp(at: number): string {
    return new Date(at).toDateString() === new Date().toDateString() ? time(at) : `${exactTime(at)}`;
  }

  function who(record: CoreLogRecord): string {
    if (!record.providerId) return '';
    return record.model ? `${record.providerId}/${record.model}` : record.providerId;
  }

  async function exportLogs() {
    const client = store.client;
    if (!client || exporting) return;
    exporting = true;
    exportNote = '';
    try {
      const endpoint = store.endpointUrl;
      const desktop = desktopShell();
      let exported: DiagnosticsFileExport | undefined;
      if (endpoint && desktop) {
        try { exported = await client.call('diagnostics.exportFile', {}); }
        catch (error) { if (!olderCore(error)) throw error; }
        if (store.client !== client) return;
        if (exported?.url !== undefined) {
          const saved = await saveAttachmentUrl(exported.name, coreHref(endpoint, exported.url), false);
          if (store.client === client) exportNote = savedNote(saved, exported.name, bytes(exported.bytes));
          return;
        }
      }
      const result = exported ?? await client.call('diagnostics.export', {});
      if (store.client !== client) return;
      const body = new TextEncoder().encode(result.text);
      const size = bytes(body.byteLength);
      if (desktop) {
        // Older cores send text through the desktop shell's capped save command.
        if (body.byteLength > ATTACHMENT_MAX_BYTES) {
          const machine = store.core?.hostname;
          exportNote = machine ? fill(strings.errors.olderCore, { machine }) : strings.errors.olderCoreHere;
          return;
        }
        const saved = await saveAttachment(result.name, body, false);
        if (store.client === client) exportNote = savedNote(saved, result.name, size);
        return;
      }
      const file = new File([body], result.name, { type: 'text/plain' });
      // A phone hands the file to the share sheet when it can; anything else downloads it.
      if (window.matchMedia('(pointer: coarse)').matches && navigator.canShare?.({ files: [file] })) {
        try { await navigator.share({ files: [file], title: result.name }); exportNote = fill(s.exportDone, { name: result.name, size }); return; }
        catch (error) { if (error instanceof DOMException && error.name === 'AbortError') return; }
      }
      const url = URL.createObjectURL(file);
      browserDownload(url, result.name);
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      exportNote = fill(s.exportDownloaded, { name: result.name, size });
    } catch (error) {
      if (store.client !== client) return;
      if (olderCore(error)) outdated = true;
      else exportNote = errorText(error);
    } finally { exporting = false; }
  }

  /** The file the desktop wrote and the folder it is in, as the shell saved it. */
  function savedNote(saved: SavedAttachment | null, name: string, size: string): string {
    const cut = Math.max(saved?.path.lastIndexOf('/') ?? -1, saved?.path.lastIndexOf('\\') ?? -1);
    if (!saved || cut <= 0) return fill(s.exportDone, { name, size });
    return fill(s.exportSaved, { name: saved.path.slice(cut + 1), size, folder: saved.path.slice(0, cut) });
  }

  async function toggleAgents(input: HTMLInputElement) {
    const ok = await store.saveSettings({ agentLogAccess: input.checked });
    if (!ok) input.checked = store.settings?.agentLogAccess ?? !input.checked;
  }

  let environment = $derived(summary?.environment ?? null);
  /** The machine's first answer is on its way: the cards under the status wait, or its problems would push them down as they are read. A link to one of them shows it at once. */
  let coming = $derived(!summary && !failure && !outdated && !store.settingsSection && !!store.client && store.connection === 'ready');
  /** Errors and warnings of the last day: the status line's tone. */
  let tone = $derived(!summary?.counts ? null : summary.counts.error > 0 ? 'error' : summary.counts.warn > 0 ? 'warn' : 'ok');
  /** A problem in this app's language, by its kind when known, else by where it was logged; the machine's English line is in its detail. */
  const problemTitle = (problem: DiagnosticProblem): string => {
    // A sign-in problem says whose account it is, by the provider's name where this machine knows it.
    const named = problem.providerId === undefined ? undefined : (s.providerEvents as Record<string, string | undefined>)[problem.event];
    if (named !== undefined) return fill(named, { provider: store.providerOf(problem.providerId!)?.name ?? problem.providerId! });
    return (s.events as Record<string, string | undefined>)[problem.event] ?? s.unknownEvents[problem.origin] ?? s.unknownEvents.core;
  };
  /** One row for each thing it says: kinds the app has one sentence for are lines of that row, the latest first. */
  let problemRows = $derived.by(() => {
    const rows = new Map<string, { title: string; level: CoreLogLevel; count: number; lastAt: number; kinds: DiagnosticProblem[] }>();
    for (const problem of (summary?.problems ?? []).slice().sort((a, b) => b.lastAt - a.lastAt)) {
      const title = problemTitle(problem);
      const row = rows.get(`${problem.level}|${title}`) ?? { title, level: problem.level, count: 0, lastAt: problem.lastAt, kinds: [] };
      row.count += problem.count;
      row.kinds.push(problem);
      rows.set(`${problem.level}|${title}`, row);
    }
    return [...rows].sort(([, a], [, b]) => (b.level === 'error' ? 1 : 0) - (a.level === 'error' ? 1 : 0) || b.lastAt - a.lastAt);
  });
  /** A level's word by its count: "1 error", "2 errors", in the app's language. */
  function levelWord(level: CoreLogLevel, value: number): string {
    return new Intl.PluralRules(activeLocale()).select(value) === 'one' ? s.levelOne[level] : s.levels[level];
  }
</script>

{#if store.owner}
<div class="page diagnostics" class:coming data-testid="diagnostics-page">

  {#if failure}<p class="hint alert" role="alert">{failure}</p>{/if}

  <SettingsSection id="settings-diagnostics-status" testid="diagnostics-status" title={s.status} info={s.statusHint} infoTestid="section-info">
    {#if summary?.counts}
      <div class="health" data-tone={tone}>
        <span class="period">{s.lastDay}</span>
        <span class="counts" data-testid="diagnostics-counts">
          {#each [...LOG_LEVELS].reverse() as level (level)}
            <span class="count" data-level={level}><strong>{count(summary.counts[level])}</strong> {levelWord(level, summary.counts[level])}</span>
          {/each}
        </span>
      </div>
      {#if tone === 'ok'}<p class="hint calm">{s.problemsEmpty}</p>{/if}
    {:else if outdated}
      <p class="hint alert" role="alert" data-testid="diagnostics-outdated">{store.core?.hostname ? fill(s.outdated, { machine: store.core.hostname }) : s.outdatedHere}</p>
    {:else if !failure && !summary}
      <p class="hint loading-notice">{s.loading}</p>
    {/if}
    <div class="actions buttons">
      <!-- An admin policy that forbids issue reports hides the button; the core refuses the call anyway. -->
      {#if !reportsLocked}
        <button type="button" class="primary" data-testid="diagnostics-report" disabled={outdated || store.connection !== 'ready'} onclick={() => { reporting = true; exportNote = ''; }}><Bug size={15} /><span class="ui-label">{s.report}</span></button>
      {/if}
      <button type="button" data-testid="diagnostics-export" disabled={exporting || outdated || store.connection !== 'ready'} onclick={() => void exportLogs()}><FileDown size={15} /><span class="ui-label">{s.export}</span></button>
      <InfoTip topic={s.export} text={reportsLocked ? s.exportHint : `${s.reportHint} ${s.exportHint}`} />
    </div>
    {#if exportNote}<p class="hint note" role="status" data-testid="diagnostics-export-note">{exportNote}</p>{/if}
    {#if environment && summary}
      <button type="button" class="ghost disclose" aria-expanded={about} data-testid="diagnostics-about" onclick={() => { about = !about; }}>
        <ChevronRight size={14} class={about ? 'turned' : ''} /><span class="ui-label">{s.about}</span>
        {#if !about}<span class="peek">{environment.version} · {environment.platform}</span>{/if}
      </button>
      {#if about}
        <dl class="facts">
          <div><dt>{s.version}</dt><dd>{environment.version} · {buildTrack(environment.version, environment.channel)}</dd></div>
          <div><dt>{s.system}</dt><dd>{environment.platform} {environment.osRelease} · {environment.arch}</dd></div>
          <div><dt>{s.uptime}</dt><dd data-testid="diagnostics-uptime">{millis(environment.uptimeMs + Math.max(0, now - summaryAt))}</dd></div>
          <div>
            <dt>{s.files}</dt>
            <dd>
              {#if summary.logFiles.length === 0}{s.noFiles}{:else}
                <ul class="files">{#each summary.logFiles as file (file.name)}<li><code>{file.name}</code> <span>{bytes(file.bytes)}</span></li>{/each}</ul>
              {/if}
            </dd>
          </div>
        </dl>
      {/if}
    {/if}
  </SettingsSection>

  <!-- Only when there is one: the status line already says a quiet day. -->
  {#if !outdated && problemRows.length > 0}
  <SettingsSection id="settings-diagnostics-problems" testid="diagnostics-problems" title={s.problems} info={s.problemsHint}>
      <ul class="problems">
        {#each problemRows as [key, row] (key)}
          {@const expanded = openProblems.has(key)}
          <li>
            <button type="button" class="ghost problem" aria-expanded={expanded} data-testid="diagnostics-problem" onclick={() => { if (expanded) openProblems.delete(key); else openProblems.add(key); }}>
              <ChevronRight size={14} class={expanded ? 'turned' : ''} />
              <span class="level" data-level={row.level}>{levelWord(row.level, 1)}</span>
              <span class="name" title={row.title}>{row.title}</span>
              <span class="meta"><span class="times">{fill(s.times, { count: count(row.count) })}</span><span class="when" title={exactTime(row.lastAt)}>{fill(s.lastSeen, { time: relativeTime(row.lastAt) })}</span></span>
            </button>
            {#if expanded}
              <div class="problem-detail">
                {#each row.kinds as problem (`${problem.origin}|${problem.source}|${problem.event}`)}
                  <p class="label">{s.logLine}{row.kinds.length > 1 ? ` · ${fill(s.times, { count: count(problem.count) })}` : ''}</p>
                  <p class="latest">{problem.message}</p>
                  <p class="latest muted" data-testid="diagnostics-problem-source">{fill(s.loggedBy, { origin: s.origins[problem.origin], event: problem.event })}</p>
                  {#if problem.threadIds.length > 0}
                    <p class="label">{s.threads}</p>
                    <ul class="thread-links">
                      {#each problem.threadIds as id (id)}
                        {@const title = threadTitle(id)}
                        <li>
                          {#if title !== null}
                            <button type="button" class="quiet link" onclick={() => openThread(id)}><span class="ui-label">{title}</span> <code>{id}</code></button>
                          {:else}
                            <code>{id}</code> <span class="muted">{s.missingThread}</span>
                          {/if}
                        </li>
                      {/each}
                    </ul>
                  {/if}
                {/each}
              </div>
            {/if}
          </li>
        {/each}
      </ul>
  </SettingsSection>
  {/if}

  <SettingsSection class="log-card" id="settings-diagnostics-log" testid="diagnostics-log" title={s.log} info={s.live}>
    {#if !outdated}
      <button type="button" class="ghost disclose log-toggle" aria-expanded={logShown} data-testid="diagnostics-log-toggle" onclick={() => { logOpen = !logOpen; }}>
        <ChevronRight size={14} class={logShown ? 'turned' : ''} /><span class="ui-label">{logShown ? s.hideLog : s.showLog}</span>
      </button>
    {/if}
    {#if logShown}
    <div class="filters">
      <Menu items={levelItems} label={s.level} placement="bottom" testid="diagnostics-level" onpick={id => { minLevel = id as CoreLogLevel; }}>
        <span class="ui-label">{s.atLeast[minLevel]}</span><ChevronDown size={13} />
      </Menu>
      <Menu items={originItems} label={s.origin} placement="bottom" testid="diagnostics-origin" onpick={id => { origin = id === 'all' ? null : id as LogOrigin; }}>
        <span class="ui-label">{origin ? s.origins[origin] : s.origins.all}</span><ChevronDown size={13} />
      </Menu>
      <Menu items={threadItems} label={s.thread} placement="bottom" testid="diagnostics-thread" onpick={id => { threadId = id === '' ? null : id; }}>
        <span class="ui-label thread-pick">{threadLabel}</span><ChevronDown size={13} />
      </Menu>
      <Menu items={periodItems} label={s.period} placement="bottom" testid="diagnostics-period" onpick={id => { period = id as Period; }}>
        <span class="ui-label">{s.periods[period]}</span><ChevronDown size={13} />
      </Menu>
      <input class="search" type="search" bind:value={typed} placeholder={s.search} aria-label={s.search} data-testid="diagnostics-search" spellcheck="false" autocomplete="off" />
    </div>

    <div class="rows" bind:this={list} data-testid="diagnostics-rows" aria-busy={loading}>
      {#if older}
        <button type="button" class="ghost older" disabled={loading} data-testid="diagnostics-older" onclick={() => void loadOlder()}><span class="ui-label">{s.loadOlder}</span></button>
      {:else if records.length > 0}
        <p class="edge">{s.noOlder}</p>
      {/if}
      {#if records.length === 0 && !loading}
        <p class="edge" data-testid="diagnostics-empty">{s.empty}</p>
      {/if}
      {#each records as record (record.id)}
        {@const expanded = open.has(record.id)}
        <div class="record" class:expanded data-level={record.level}>
          <button type="button" class="ghost line" aria-expanded={expanded} id="{uid}-{record.id}" data-testid="diagnostics-record" onclick={() => { if (expanded) open.delete(record.id); else open.add(record.id); }}>
            <span class="time" title={exactTime(record.at)}>{stamp(record.at)}</span>
            <span class="level" data-level={record.level}>{record.level}</span>
            <span class="origin">{record.origin ?? 'core'}</span>
            <span class="what"><code>{record.source}/{record.event}</code>{#if record.threadId}<code class="thread">{record.threadId}{who(record) ? ` ${who(record)}` : ''}</code>{/if}{#if record.durationMs !== undefined}<span class="duration">{formatLogDuration(record.durationMs)}</span>{/if}</span>
            <span class="message">{record.message}</span>
          </button>
          {#if expanded}
            <dl class="detail">
              {#if record.durationMs !== undefined}<div><dt>{s.duration}</dt><dd>{formatLogDuration(record.durationMs)}</dd></div>{/if}
              {#if who(record)}<div><dt>{s.agent}</dt><dd>{who(record)}</dd></div>{/if}
              <div><dt>{s.ids}</dt><dd class="ids">
                {#if record.threadId}<span>{s.thread} <code>{record.threadId}</code>{#if threadTitle(record.threadId) !== null} <button type="button" class="quiet link" onclick={() => openThread(record.threadId!)}><span class="ui-label">{threadTitle(record.threadId)}</span></button>{/if}</span>{/if}
                {#if record.parentThreadId}<span>{s.parent} <code>{record.parentThreadId}</code></span>{/if}
                {#if record.turnId}<span>{s.turn} <code>{record.turnId}</code></span>{/if}
                {#if record.requestId}<span>{s.request} <code>{record.requestId}</code></span>{/if}
                {#if record.runId}<span>{s.run} <code>{record.runId}</code></span>{/if}
              </dd></div>
              {#if record.data && Object.keys(record.data).length > 0}
                <div><dt>{s.details}</dt><dd><ul class="data">{#each Object.entries(record.data) as [key, value] (key)}<li><code>{key}</code> {String(value)}</li>{/each}</ul></dd></div>
              {/if}
            </dl>
          {/if}
        </div>
      {/each}
    </div>
    {/if}
  </SettingsSection>

  <section class="card" id="settings-diagnostics-agents">
    <SettingField title={s.agentAccess} hint={strings.settings.effects.agentAccess}>
      {#snippet control(attributes)}
        <SettingSwitch {...attributes} data-testid="setting-agent-log-access" checked={store.settings?.agentLogAccess ?? true}
          disabled={!store.settings} onchange={(event) => void toggleAgents(event.currentTarget)} />
      {/snippet}
    </SettingField>
  </section>
</div>

{#if reporting && !reportsLocked}<DiagnosticsReport {store} onclose={() => { reporting = false; }} />{/if}
{/if}

<style>
  .alert { color: var(--color-danger); max-width: var(--settings-width); margin-bottom: 16px; overflow-wrap: anywhere; }
  /* The settings row grammar: the name at the start, its value at the end, a hairline between rows. */
  /* The day at a glance: the period on the left, the counts on the right, errors in the danger tone. */
  .health { display: flex; flex-wrap: wrap; align-items: baseline; justify-content: space-between; gap: 6px 16px; }
  .period { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .calm { margin: 6px 0 0; }
  /* A folded part of the page: a quiet row with its chevron, what it hides peeking at its end. */
  .disclose { display: flex; align-items: center; justify-content: flex-start; gap: 8px; width: 100%; height: auto; min-height: var(--row); margin-top: 14px; padding: 4px; border-radius: var(--radius-sm); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .disclose :global(svg) { flex: none; color: var(--color-subtle); transition: transform var(--dur-2) var(--ease-out-quint); }
  .disclose :global(.turned) { transform: rotate(90deg); }
  .disclose .peek { margin-inline-start: auto; color: var(--color-subtle); font-variant-numeric: tabular-nums; }
  .disclose.log-toggle { margin: 0; }
  .facts { display: grid; margin: 4px 0 0 26px; }
  .facts > div { display: grid; grid-template-columns: 160px 1fr; gap: 12px; align-items: baseline; padding: 7px 0; }
  .facts > div + div { border-top: 1px solid var(--color-border); }
  dt { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  dd { margin: 0; min-width: 0; overflow-wrap: anywhere; }
  .facts dd { text-align: end; }
  .counts { display: flex; flex-wrap: wrap; justify-content: flex-end; gap: 6px 16px; }
  .count[data-level='info'], .count[data-level='debug'] { color: var(--color-subtle); }
  .count { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .count strong { color: var(--color-foreground); font-weight: 600; font-variant-numeric: tabular-nums; }
  .count[data-level='error'] strong { color: var(--color-danger); }
  .files { display: grid; gap: 2px; margin: 0; padding: 0; list-style: none; font-size: var(--text-sm); }
  .files span { color: var(--color-muted-foreground); }
  code { font-family: var(--font-mono); font-size: var(--text-xs); }
  .buttons { margin-top: 16px; }
  .buttons button { gap: 6px; }
  .note { margin-top: 10px; overflow-wrap: anywhere; }

  /* One column no wider than the card: a long message ellipsizes instead of widening the row past it. */
  .problems { display: grid; grid-template-columns: minmax(0, 1fr); margin: 0; padding: 0; list-style: none; }
  .problems > li + li { border-top: 1px solid var(--color-border); }
  .problem { display: flex; align-items: center; gap: 10px; width: 100%; height: auto; min-height: var(--row); padding: 6px 4px; text-align: left; color: var(--color-foreground); border-radius: var(--radius-sm); }
  .problem :global(svg) { flex: none; color: var(--color-subtle); transition: transform var(--dur-2) var(--ease-out-quint); }
  .problem :global(.turned) { transform: rotate(90deg); }
  .problem .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { flex: none; display: flex; gap: 10px; }
  .times, .when { font-size: var(--text-sm); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .problem-detail { padding: 4px 4px 12px 28px; display: grid; gap: 6px; }
  .label { display: block; font-size: var(--text-xs); color: var(--color-muted-foreground); margin-bottom: 2px; }
  .latest { margin: 0; overflow-wrap: anywhere; line-height: 1.5; }
  .thread-links { display: grid; gap: 4px; margin: 0; padding: 0; list-style: none; }
  .muted { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .link { height: auto; padding: 0; gap: 6px; color: var(--color-foreground); text-decoration: underline; text-underline-offset: 3px; text-decoration-color: var(--color-edge); }

  /* A level is a word, in sentence case like every label (no small capitals). */
  .level { flex: none; display: inline-block; min-width: 44px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .level::first-letter { text-transform: uppercase; }
  .level[data-level='error'] { color: var(--color-danger); font-weight: 600; }
  .level[data-level='warn'] { color: color-mix(in srgb, var(--color-danger) 55%, var(--color-muted-foreground)); font-weight: 600; }
  .level[data-level='debug'] { color: var(--color-subtle); }

  /* Open, the rows run to the card's edge; folded, the card closes under its toggle like the others. */
  .page.coming > :global(section ~ section) { display: none; }
  .page :global(.log-card:has(.rows)) { padding-bottom: 0; }
  .filters { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; margin: 8px 0 12px; }
  .thread-pick { max-width: 180px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .search { flex: 1 1 160px; min-width: 0; height: var(--control-sm); font-size: var(--text-sm); }
  .rows { max-height: min(60vh, 560px); overflow: auto; margin: 0 calc(-1 * var(--settings-padding)); border-top: 1px solid var(--color-border); overscroll-behavior: contain; }
  .edge { padding: 10px var(--settings-padding); margin: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .older { width: 100%; height: auto; min-height: var(--row); border-radius: 0; font-size: var(--text-sm); }
  .record + .record { border-top: 1px solid var(--color-border); }
  .record.expanded { background: var(--color-hover); }
  .line { display: grid; grid-template-columns: auto auto auto minmax(0, 1fr); grid-template-areas: 'time level origin what' 'message message message message'; column-gap: 10px; row-gap: 2px; width: 100%; height: auto; padding: 6px var(--settings-padding); text-align: left; border-radius: 0; color: var(--color-foreground); white-space: normal; font-weight: normal; }
  .time { grid-area: time; font-family: var(--font-mono); font-size: var(--text-xs); color: var(--color-muted-foreground); font-variant-numeric: tabular-nums; }
  .line .level { grid-area: level; min-width: 0; }
  .origin { grid-area: origin; font-family: var(--font-mono); font-size: var(--text-xs); color: var(--color-subtle); }
  .what { grid-area: what; display: flex; gap: 8px; min-width: 0; overflow: hidden; white-space: nowrap; color: var(--color-muted-foreground); }
  .what code { overflow: hidden; text-overflow: ellipsis; }
  .what .thread { flex: 0 1 auto; color: var(--color-subtle); }
  .duration { flex: none; font-size: var(--text-xs); }
  .message { grid-area: message; font-size: var(--text-sm); line-height: 1.45; overflow-wrap: anywhere; }
  .record:not(.expanded) .message { display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .detail { display: grid; gap: 6px; margin: 0; padding: 2px var(--settings-padding) 12px; }
  .detail > div { display: grid; grid-template-columns: 110px 1fr; gap: 10px; align-items: baseline; }
  .ids { display: flex; flex-wrap: wrap; gap: 4px 14px; font-size: var(--text-sm); }
  /* An id is one long word: it breaks anywhere rather than run past a phone's edge. */
  .ids > span { min-width: 0; }
  .ids code { word-break: break-all; }
  .data { display: grid; gap: 2px; margin: 0; padding: 0; list-style: none; font-size: var(--text-sm); overflow-wrap: anywhere; }
  .data code { color: var(--color-muted-foreground); }
  /* A provider's stderr tail keeps its own lines. */
  .data li { white-space: pre-wrap; }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .facts > div, .detail > div { grid-template-columns: 1fr; gap: 2px; }
    .facts dd { text-align: start; }
    .facts { margin-left: 0; }
    .disclose .peek { display: none; }
    .counts { justify-content: flex-start; }
    .problem { display: grid; grid-template-columns: auto auto minmax(0, 1fr); grid-template-areas: 'chevron level name' '. . meta'; column-gap: 8px; row-gap: 2px; }
    .problem > :global(svg) { grid-area: chevron; }
    .problem .level { grid-area: level; min-width: 0; }
    /* Whole on a phone: cut, the errors all read the same. */
    .problem .name { grid-area: name; overflow: visible; overflow-wrap: anywhere; white-space: normal; }
    .problem .meta { grid-area: meta; }
    .problem-detail { padding-left: 22px; }
    .line { grid-template-columns: auto auto minmax(0, 1fr); grid-template-areas: 'time level origin' 'what what what' 'message message message'; }
    .search { flex-basis: 100%; }
  }
  @media (prefers-reduced-motion: reduce) { .problem :global(svg), .disclose :global(svg) { transition: none; } }
</style>
