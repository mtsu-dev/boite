<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import PolicyLock from './PolicyLock.svelte';
  import SettingField from './SettingField.svelte';
  import SettingSwitch from './SettingSwitch.svelte';
  import { lockedBy } from '../lib/policy';
  import { errorText } from '../lib/errors';
  import InfoTip from './InfoTip.svelte';
  import VoiceInputSettings from './VoiceInputSettings.svelte';
  import ChoiceSelect from './ChoiceSelect.svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { AlertTriangle, Check, Download, LoaderCircle, Trash2 } from '@lucide/svelte';
  import { RpcErrorCode, speechUrlProblem, type SpeechConfig, type SpeechModel, type SpeechStatus } from '@boite/contracts';
  import { RpcFailure } from '../lib/client';
  import type { Store } from '../lib/store.svelte';
  import { recall } from '../lib/page-memory';
  import { keptText } from '../lib/kept-words';
  import { fill, strings } from '../lib/strings';
  import { confirm } from '../lib/confirm.svelte';
  import { stepChoice } from '../lib/focus';
  import { linuxShell } from '../lib/shell-platform';
  let { store, readOnly = false }: { store: Store; readOnly?: boolean } = $props();
  /** A phone reads the engine as a label and its value, the row opening a sheet, as Appearance does. */
  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  /** The admin policy's dictation: `local` keeps the cloud engines off, `off` every engine and download. */
  const dictation = $derived(lockedBy(store.policy, 'dictation') ? store.policy?.values.dictation ?? null : null);
  const off = $derived(dictation === 'off');
  /** A download moves on by itself: its page starts from what the core says. */
  const kept = recall(() => store, 'voice', () => status?.installing ? null : { status: $state.snapshot(status), config: $state.snapshot(config) });
  let config: SpeechConfig | null = $state(kept?.config ?? null);
  let status: SpeechStatus | null = $state(kept?.status ?? null);
  let groqKey = $state(''), openrouterKey = $state('');
  let link = $state('');
  /** Why the link was refused, said under its field rather than above the page. */
  let linkError = $state('');
  let busy = $state(false), saved = $state(false), error = $state('');
  /** Why a typed key or language was refused, said under its field. */
  let keyError = $state(''), languageError = $state('');
  /** Retry after the page could not be read: the reads run again. */
  let attempt = $state(0);
  /** The Linux app cannot record: a model set up here serves the browser and the phones. */
  const remoteOnly = linuxShell();
  /** The last save carried a key: its Saved line shows by the key fields rather than at the top. */
  let savedKeys = $state(false);
  // The poll's own failure, kept apart so a status that comes back never wipes the error of an action.
  let pollError = $state('');
  // A core older than the voice engine answers MethodNotFound: say which machine to update, once.
  let unsupported = $state(false);
  let savedTimer: ReturnType<typeof setTimeout> | undefined;

  const message = (cause: unknown): string => (errorText(cause));
  const missing = (cause: unknown): boolean => cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound;
  const machine = $derived(store.core?.hostname ?? strings.app.name);

  $effect(() => {
    const client = store.client;
    if (!client || store.connection !== 'ready') return;
    void attempt;
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    // A hidden window asks nothing; the check that came due meanwhile runs when it shows again.
    let due = false;
    unsupported = false;
    const refresh = async () => {
      try {
        const next = await client.call('speech.status', {});
        if (!live) return;
        // A finished download makes its model the one in use: read the choice again.
        const finished = status?.installing && !next.installing;
        status = next;
        pollError = '';
        if (finished && config) config = await client.call('speech.config', {});
      } catch (cause) {
        if (!live) return;
        if (missing(cause)) { unsupported = true; return; }
        pollError = message(cause);
      }
      // A download reports its progress every second; otherwise a slow check keeps the state honest.
      if (live) timer = setTimeout(() => { if (document.hidden) due = true; else void refresh(); }, status?.installing ? 1000 : 5000);
    };
    const visible = () => {
      if (!live || !due || document.hidden) return;
      due = false;
      void refresh();
    };
    document.addEventListener('visibilitychange', visible);
    void refresh();
    if (store.owner && !readOnly) {
      const seen = { ...edits };
      const asked = client.call('speech.config', {}).then((value) => {
        if (!live) return;
        // A field typed in while the question was out keeps what was typed.
        const typed = (Object.keys(edits) as (keyof SpeechConfig)[]).filter((key) => edits[key] !== seen[key]);
        config = config ? { ...value, ...Object.fromEntries(typed.map((key) => [key, config![key]])) } : value;
      }).catch((cause) => { if (live && !missing(cause)) error = message(cause); });
      // A choice made over what was kept is sent with what the core holds now.
      applying = applying.then(() => asked);
    }
    return () => { live = false; clearTimeout(timer); document.removeEventListener('visibilitychange', visible); };
  });

  function flash() {
    saved = true;
    clearTimeout(savedTimer);
    savedTimer = setTimeout(() => (saved = false), 2400);
  }

  let applying: Promise<unknown> = Promise.resolve();
  /** How many times each typed field was edited: a value typed back to what it was is still an edit. */
  const edits: Partial<Record<keyof SpeechConfig, number>> = {};
  const edited = (key: keyof SpeechConfig) => { edits[key] = (edits[key] ?? 0) + 1; };
  /**
   * Every choice applies at once, a path when its field loses focus, typed keys with their button.
   * One write at a time, each sending the fields as they are when its turn comes, so an older answer
   * never lands after a newer one. A field edited while a write is out keeps the edit, the patched
   * field included: the answer lands its patch only on a field nobody typed in since it left.
   */
  function apply(patch: Partial<SpeechConfig> = {}, keys: { groqKey?: string; openrouterKey?: string } = {}): Promise<void> {
    const run = applying.then(() => write(patch, keys));
    applying = run.catch(() => undefined);
    return run;
  }
  async function write(patch: Partial<SpeechConfig>, keys: { groqKey?: string; openrouterKey?: string }) {
    if (!config || !store.client) return;
    const seen = { ...edits };
    const next = { ...config, ...patch };
    const sendsKeys = keys.groqKey !== undefined || keys.openrouterKey !== undefined;
    busy = true; saved = false; savedKeys = false; error = ''; keyError = '';
    try {
      status = await store.client.call('speech.configure', { ...next, ...keys });
      const landed = Object.fromEntries(Object.entries(patch).filter(([key]) => edits[key as keyof SpeechConfig] === seen[key as keyof SpeechConfig]));
      config = { ...config!, ...landed };
      if (keys.groqKey !== undefined) groqKey = '';
      if (keys.openrouterKey !== undefined) openrouterKey = '';
      savedKeys = keys.groqKey !== undefined || keys.openrouterKey !== undefined;
      flash();
    } catch (cause) { if (sendsKeys) keyError = message(cause); else error = message(cause); }
    finally { busy = false; }
  }

  /**
   * The engine last clicked, until its write lands: it shows at once and a
   * second click during a slow write queues behind it (`apply`) instead of
   * landing on a disabled button. A refusal puts the saved one back.
   */
  let wantedEngine = $state<SpeechConfig['engine'] | null>(null);
  const engine = $derived(wantedEngine ?? config?.engine);
  function pickEngine(next: SpeechConfig['engine']) {
    if (engine === next) return;
    wantedEngine = next;
    void apply({ engine: next }).finally(() => { if (wantedEngine === next) wantedEngine = null; });
  }

  async function manage<M extends 'speech.install' | 'speech.installCancel' | 'speech.uninstall'>(method: M, params: { model?: string; url?: string } = {}, fail = (text: string) => { error = text; }): Promise<boolean> {
    if (!store.client) return false;
    busy = true; error = '';
    try {
      status = await store.client.call(method, params as never);
      // A finished pick, a removal or a Cancel that undid a finished download can change the model in use.
      if (config) config = await store.client.call('speech.config', {});
      return true;
    } catch (cause) { fail(message(cause)); return false; }
    finally { busy = false; }
  }

  /** A model already here is used at once; one that is not downloads, then takes over. */
  function pick(model: SpeechModel) {
    if (status?.downloading === model.id) return;
    if (model.installed) { if (active !== model.id) void apply({ model: model.id, modelPath: '' }); }
    else void manage('speech.install', { model: model.id });
  }

  /** A model is hundreds of megabytes to fetch again: removing it asks first. */
  async function remove(model: SpeechModel) {
    const size = model.bytes ? fill(strings.speech.removeSize, { size: `${megabytes(model.bytes)} ${strings.units.megabytes}` }) : '';
    const yes = await confirm.ask({
      title: fill(strings.speech.removeTitle, { model: model.name }), body: [size, strings.speech.removeBody].filter(Boolean).join(' '),
      confirmLabel: strings.speech.removeKey, cancelLabel: strings.common.cancel, danger: true,
    });
    if (yes) await manage('speech.uninstall', { model: model.id });
  }

  /** A key may be shown once by its provider: removing it asks first, and says what no longer works without it. */
  async function removeSavedKey(id: SpeechConfig['apiProvider']) {
    const stops = fill(strings.speech.removeKeyBody, { provider: provider(id) });
    const yes = await confirm.ask({
      title: fill(strings.speech.removeKeyTitle, { provider: provider(id) }), body: config?.fallback ? `${stops} ${strings.speech.removeKeyFallback}` : stops,
      confirmLabel: strings.speech.removeKey, cancelLabel: strings.common.cancel, danger: true,
    });
    if (yes) await apply({ fallback: false }, id === 'groq' ? { groqKey: '' } : { openrouterKey: '' });
  }

  async function addLink(event: SubmitEvent) {
    event.preventDefault();
    if (off) return;
    const url = link.trim();
    if (!url) return;
    // Checked here with the core's own rule, so the refusal reads in the app's language.
    if (speechUrlProblem(url)) { linkError = strings.speech.linkInvalid; return; }
    if (await manage('speech.install', { url }, (text) => { linkError = text; })) link = '';
  }

  function saveKeys(event: SubmitEvent) {
    event.preventDefault();
    if (dictation !== null) return;
    // The core's own limits, said here in the page's language rather than as its field names.
    const typed = [groqKey.trim(), openrouterKey.trim()];
    if (typed.some((key) => key.length > 512)) { keyError = strings.speech.keyTooLong; return; }
    if (typed.some((key) => /\s/.test(key))) { keyError = strings.speech.keySpaces; return; }
    void apply({}, { ...(groqKey.trim() ? { groqKey: groqKey.trim() } : {}), ...(openrouterKey.trim() ? { openrouterKey: openrouterKey.trim() } : {}) });
  }

  const PROVIDERS = ['groq', 'openrouter'] as const;
  const bothKeys = $derived(!!status?.groqKeySet && !!status?.openrouterKeySet);
  const megabytes = (bytes: number): number => Math.round(bytes / 1_000_000);
  const provider = (id: SpeechConfig['apiProvider']): string => (id === 'groq' ? strings.speech.groq : strings.speech.openrouter);
  /** A path set by hand wins over the list, so no row is the one in use. */
  const active = $derived(config && !config.modelPath ? config.model : null);
  const current = $derived(status?.models.find((model) => model.id === config?.model));
  const mainModels = $derived(status?.models.filter((model) => !model.legacy) ?? []);
  const legacyModels = $derived(status?.models.filter((model) => model.legacy && (model.installed || model.id === config?.model || model.id === status?.downloading)) ?? []);
  /**
   * Advanced opens by itself when the model in use is listed there, and otherwise stays as the user left it:
   * a status read every few seconds never closes it.
   */
  const legacyActive = $derived(legacyModels.some((model) => model.id === active));
  let advancedOpen = $state(false);
  $effect(() => { if (legacyActive) advancedOpen = true; });
  const fetching = $derived(status?.models.find((model) => model.id === status?.downloading));
  /** A model on its way is the one that will be in use: its radio shows the pick while it downloads. */
  const chosen = $derived(fetching ? fetching.id : active);
  /** A two-letter code the language list knows, or empty for detection; the core holds the same rule. */
  const languageKnown = (code: string): boolean => code === '' || (/^[a-z]{2}$/.test(code) && new Intl.DisplayNames(['en'], { type: 'language', fallback: 'none' }).of(code) !== undefined);
  const modelName = $derived(config?.modelPath ? config.modelPath.split(/[\\/]/).at(-1) ?? '' : current?.name ?? config?.model ?? '');
  const meta = (model: SpeechModel): string => [
    model.bytes ? `${megabytes(model.bytes)} ${strings.units.megabytes}` : '',
    model.tier ? strings.speech.tiers[model.tier] : model.host ?? '',
    model.backend === 'tinyasr' ? strings.speech.tinyasrLanguages : model.backend === 'whistle' ? strings.speech.whistleLanguages : model.backend === 'parakeet' ? strings.speech.parakeetLanguages : model.backend === 'cohere' ? strings.speech.cohereLanguages : '',
    // A core from before the live tier marks Nemotron by its streaming flag alone.
    model.streaming && model.tier !== 'live' ? strings.speech.streaming : '',
  ].filter(Boolean).join(' · ');
  /** What the top line says: one state, at most one action. */
  /** What the provider made of a saved key; an older core does not say, and its key reads as working. */
  const keyState = (id: 'groq' | 'openrouter') => (id === 'groq' ? status?.groqKeyState : status?.openrouterKeyState) ?? 'working';
  const stage = $derived.by((): 'ready' | 'downloading' | 'failed' | 'broken' | 'local' | 'api' | 'rejected' => {
    if (!status) return 'local';
    if (status.installing) return 'downloading';
    if (status.ready) return 'ready';
    // A failed download is retried; an unreadable speech.json is repaired by saving the choices shown.
    // That file reads back as the local engine, so on the API engine an error is a download's, shown under the line.
    if (status.error && status.engine === 'local') return status.localReady ? 'broken' : 'failed';
    if (status.engine === 'api' && config && keyState(config.apiProvider) === 'rejected') return 'rejected';
    return status.engine === 'local' ? 'local' : 'api';
  });
  /** Ready on a key no dictation has used yet: it may still be refused, so the line does not say it works. */
  /** The provider that transcribes: the chosen one, or the other through the fallback when the chosen has no key. */
  const speaking = $derived.by((): SpeechConfig['apiProvider'] => {
    if (!config || !status) return 'groq';
    const other = config.apiProvider === 'groq' ? 'openrouter' : 'groq';
    const set = (id: SpeechConfig['apiProvider']) => (id === 'groq' ? status!.groqKeySet : status!.openrouterKeySet) && keyState(id) !== 'rejected';
    return !set(config.apiProvider) && config.fallback && set(other) ? other : config.apiProvider;
  });
  const unchecked = $derived(stage === 'ready' && status?.engine === 'api' && !!config && keyState(speaking) === 'unchecked');
  const tone = $derived(stage === 'ready' ? unchecked ? '' : 'ok' : stage === 'failed' || stage === 'broken' || stage === 'rejected' ? 'bad' : stage === 'downloading' ? 'busy' : '');
</script>

{#snippet modelRow(model: SpeechModel, group: SpeechModel[])}
  <div class="switch-row model" data-testid="voice-model-{model.id}">
    <button type="button" role="radio" class="pick" aria-checked={chosen === model.id} tabindex={chosen === model.id || (!group.some((row) => row.id === chosen) && model === group[0]) ? 0 : -1} disabled={busy || off}
      onkeydown={(event) => stepChoice(event, false)} onclick={() => pick(model)}>
      <span class="radio" aria-hidden="true"></span>
      <span class="text">{model.name}<span class="hint">{meta(model)}</span></span>
    </button>
    {#if status?.downloading === model.id}
      <span class="fetching"><LoaderCircle size={16} class="spinner" aria-hidden="true" /><span class="ui-label">{strings.speech.downloading}</span></span>
    {:else if model.installed}
      <button type="button" class="icon ghost" title={fill(strings.speech.remove, { model: model.name })} aria-label={fill(strings.speech.remove, { model: model.name })} data-testid="voice-model-remove-{model.id}" disabled={busy} onclick={() => void remove(model)}><Trash2 size={15} /></button>
    {:else}
      <button type="button" class="quiet small" data-testid="voice-model-download-{model.id}" aria-label={fill(strings.speech.downloadModel, { model: model.name })} disabled={busy || off || status?.installing} onclick={() => void manage('speech.install', { model: model.id })}><Download size={14} /><span class="ui-label">{strings.speech.download}</span></button>
    {/if}
  </div>
{/snippet}

<div class="page" data-testid="voice-settings">
  {#if saved && !savedKeys}<p class="saved" role="status"><Check size={14} /><span class="ui-label">{strings.speech.saved}</span></p>{/if}

  <VoiceInputSettings onpair={store.owner && !readOnly ? () => store.showSettings('machines') : undefined} />

  {#if unsupported}
    <section class="card status" data-testid="voice-status" data-state="unsupported">
      <div class="status-line">
        <AlertTriangle size={16} class="alert" />
        <div class="text">{fill(strings.speech.unsupported, { machine })}<span class="hint">{strings.speech.unsupportedHint}</span></div>
      </div>
    </section>
  {:else if !store.owner || readOnly}
    <section class="card status" data-testid="voice-status" data-state={status?.ready ? 'ready' : 'setup'}>
      <div class="status-line">
        <span class="dot" class:ok={status?.ready}></span>
        <div class="text">{status?.ready ? strings.speech.ready : strings.speech.notReady}
          <!-- The owner on a phone sets it up on the computer; another device asks the owner. -->
          {#if !store.owner}<span class="hint" data-testid="voice-owner-hint">{strings.speech.ownerOnly}</span>
          {:else if !status?.ready}<span class="hint" data-testid="voice-owner-hint">{strings.speech.setUpOnComputer}</span>{/if}</div>
      </div>
    </section>
  {:else if config && status}
    <section class="card status" data-testid="voice-status" data-state={stage}>
      <div class="status-line">
        {#if tone === 'bad'}<AlertTriangle size={16} class="alert" />{:else}<span class="dot {tone}"></span>{/if}
        <div class="text" role="status">
          {#if stage === 'ready'}
            {status.engine === 'local' ? fill(remoteOnly ? strings.speech.readyRemote : strings.speech.readyLocal, { model: modelName }) : fill(unchecked ? strings.speech.keyUnchecked : strings.speech.readyApi, { provider: provider(speaking) })}
            {#if status.engine === 'local' && status.runtimeOutdated}<span class="hint">{strings.speech.updateHint}</span>{/if}
          {:else if stage === 'downloading'}
            {fill(strings.speech.downloadingModel, { model: fetching?.name ?? '' })}
            <span class="hint bytes">{megabytes(status.downloadedBytes)}{status.totalBytes ? ` / ${megabytes(status.totalBytes)}` : ''} {strings.units.megabytes}{fetching?.bytes && status.totalBytes > fetching.bytes ? `, ${strings.speech.engineIncluded}` : ''}</span>
          {:else if stage === 'failed' || stage === 'broken'}
            {stage === 'failed' ? strings.speech.statusFailed : strings.speech.statusBroken}
            <span class="hint reason">{status.error && keptText(status.error)}</span>
          {:else if stage === 'rejected'}
            {fill(strings.speech.keyRejected, { provider: provider(config.apiProvider) })}
          {:else if stage === 'local'}
            {strings.speech.notSetUp}
            {#if !status.canInstallRuntime}<span class="hint">{strings.speech.needsCli}</span>{:else if current}<span class="hint">{meta(current) ? `${current.name}, ${meta(current)}` : current.name}</span>{/if}
          {:else}
            {fill(strings.speech.statusKey, { provider: provider(config.apiProvider) })}
          {/if}
        </div>
        {#if stage === 'downloading'}
          <button type="button" class="quiet small" disabled={busy} data-testid="voice-install-cancel" onclick={() => void manage('speech.installCancel')}><span class="ui-label">{strings.common.cancel}</span></button>
        {:else if stage === 'broken'}
          <button type="button" class="primary small" data-testid="voice-repair" disabled={busy || off} onclick={() => void apply()}><span class="ui-label">{strings.speech.repair}</span></button>
        {:else if stage === 'local' || stage === 'failed'}
          <button type="button" class="primary small" data-testid="voice-install" disabled={busy || off} onclick={() => void manage('speech.install')}>
            <Download size={14} /><span class="ui-label">{stage === 'failed' ? strings.common.retry : strings.speech.setUp}</span>
          </button>
        {:else if stage === 'ready' && status.engine === 'local' && status.runtimeOutdated}
          <button type="button" class="small" data-testid="voice-update" disabled={busy || off} onclick={() => void manage('speech.install')}><span class="ui-label">{strings.speech.update}</span></button>
        {/if}
      </div>
      {#if stage === 'downloading'}<progress value={status.downloadedBytes} max={status.totalBytes || undefined}></progress>{/if}
    </section>

    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <!-- A link or model that failed while another model stays ready: the top line says ready, the reason goes here. -->
    {#if status.error && stage !== 'failed' && stage !== 'broken' && status.error !== error}<p class="error" role="alert" data-testid="voice-download-error">{keptText(status.error)}</p>{/if}
    {#if pollError && pollError !== error}<p class="error" role="alert" data-testid="voice-poll-error">{pollError}</p>{/if}

    <section class="card">
      <SettingField title={strings.speech.engine} help={strings.speech.engineHint} field={false} class={phone.current ? 'value' : ''}>
        {#snippet actions()}<PolicyLock {store} keys={['dictation']} />{/snippet}
        {#snippet control()}
        {#if phone.current}
          <ChoiceSelect row label={strings.speech.engine} value={engine} testid="voice-engine-current" optionTestid={(id) => `voice-${id}`}
            options={[{ id: 'local' as const, name: strings.speech.local, disabled: busy || off }, { id: 'api' as const, name: strings.speech.api, disabled: busy || dictation !== null }]}
            onpick={pickEngine} />
        {:else}
        <div class="segmented" role="radiogroup" aria-label={strings.speech.engine}>
          <button type="button" role="radio" class:on={engine === 'local'} aria-checked={engine === 'local'} tabindex={engine === 'local' ? 0 : -1} onkeydown={stepChoice} data-testid="voice-local" disabled={off} onclick={() => pickEngine('local')}><span class="ui-label">{strings.speech.local}</span></button>
          <button type="button" role="radio" class:on={engine === 'api'} aria-checked={engine === 'api'} tabindex={engine === 'api' ? 0 : -1} onkeydown={stepChoice} data-testid="voice-api" disabled={dictation !== null} onclick={() => pickEngine('api')}><span class="ui-label">{strings.speech.api}</span></button>
        </div>
        {/if}
        {/snippet}
      </SettingField>
      <SettingField title={strings.speech.language} help={strings.speech.languageHint} error={languageError || undefined} errorTestid="voice-language-error">
        {#snippet control(attributes)}
          <input {...attributes} class="language" data-testid="voice-language" maxlength="2" value={config!.language} placeholder={strings.speech.languageAuto} spellcheck="false" autocomplete="off" disabled={off}
            oninput={() => { languageError = ''; }}
            onchange={(event) => {
              const value = event.currentTarget.value.trim().toLowerCase();
              if (!languageKnown(value)) { languageError = strings.speech.languageInvalid; return; }
              if (value !== config!.language) void apply({ language: value });
            }} />
        {/snippet}
      </SettingField>
    </section>

    {#if engine === 'local'}
      <SettingsSection testid="voice-models" title={strings.speech.model} info={strings.speech.modelHint}>
        {#if status.models}
        <div class="models" role="radiogroup" aria-label={strings.speech.model}>
          {#each mainModels as model (model.id)}
            {@render modelRow(model, mainModels)}
          {/each}
        </div>
        <form class="switch-row link" novalidate onsubmit={addLink}>
          <span class="text ui-label-box" id="voice-link-label"><span class="ui-label">{strings.speech.link}</span><InfoTip topic={strings.speech.link} text={strings.speech.linkHint} /></span>
          <div class="field">
            <input type="url" inputmode="url" spellcheck="false" autocomplete="off" data-testid="voice-model-url" aria-labelledby="voice-link-label" aria-invalid={!!linkError} aria-describedby={linkError ? 'voice-link-error' : undefined} placeholder={strings.speech.linkPlaceholder} disabled={off} bind:value={link} oninput={() => { linkError = ''; }} />
            <button type="submit" class="small" data-testid="voice-model-add" disabled={busy || off || status.installing || !link.trim()}><span class="ui-label">{strings.speech.add}</span></button>
          </div>
          {#if linkError}<p class="field-error" id="voice-link-error" role="alert" data-testid="voice-model-url-error">{linkError}</p>{/if}
        </form>
        {/if}
        <details class="disclosure" bind:open={advancedOpen}>
          <summary><span class="ui-label">{strings.speech.advanced}</span></summary>
          {#if legacyModels.length}
            <div class="models" role="radiogroup" aria-label={strings.speech.advanced}>
              {#each legacyModels as model (model.id)}
                {@render modelRow(model, legacyModels)}
              {/each}
            </div>
          {/if}
          <div class="paths">
            <label>{strings.speech.executable}<input data-testid="voice-executable" disabled={off} bind:value={config.executable} oninput={() => edited('executable')} onchange={() => void apply()} spellcheck="false" placeholder={status.canInstallRuntime ? '' : 'whisper-cli'} /></label>
            <label>{strings.speech.modelPath}<input data-testid="voice-model-path" disabled={off} bind:value={config.modelPath} oninput={() => edited('modelPath')} onchange={() => void apply()} spellcheck="false" /></label>
            <div class="actions"><InfoTip topic={strings.speech.advanced} text={strings.speech.pathHint} /></div>
          </div>
        </details>
      </SettingsSection>
    {:else}
      <form class="card" onsubmit={saveKeys}>
        <SettingField title={strings.speech.provider} help={strings.speech.providerHint} field={false}>
          {#snippet control()}
          <div class="segmented" role="radiogroup" aria-label={strings.speech.provider}>
            {#each PROVIDERS as id (id)}
              <button type="button" role="radio" class:on={config!.apiProvider === id} aria-checked={config!.apiProvider === id} tabindex={config!.apiProvider === id ? 0 : -1} onkeydown={stepChoice} data-testid="voice-provider-{id}" disabled={busy || dictation !== null} onclick={() => { if (config!.apiProvider !== id) void apply({ apiProvider: id }); }}><span class="ui-label">{provider(id)}</span></button>
            {/each}
          </div>
          {/snippet}
        </SettingField>
        {#each PROVIDERS as id (id)}
          {@const set = id === 'groq' ? status.groqKeySet : status.openrouterKeySet}
          <div class="switch-row key">
            <span class="text" id="voice-{id}-label">{id === 'groq' ? strings.speech.groqKey : strings.speech.openrouterKey}{#if set && keyState(id) === 'rejected'}<span class="hint bad" data-testid="voice-{id}-refused">{strings.speech.keyRefused}</span>{:else if set}<span class="hint ok">{strings.speech.keySaved}</span>{/if}</span>
            <div class="field">
              {#if id === 'groq'}
                <input type="password" autocomplete="new-password" data-testid="voice-groq-key" disabled={dictation !== null} aria-labelledby="voice-groq-label" bind:value={groqKey} oninput={() => { keyError = ''; }} placeholder={set ? strings.speech.keyReplace : strings.speech.keyEmpty} />
              {:else}
                <input type="password" autocomplete="new-password" data-testid="voice-openrouter-key" disabled={dictation !== null} aria-labelledby="voice-openrouter-label" bind:value={openrouterKey} oninput={() => { keyError = ''; }} placeholder={set ? strings.speech.keyReplace : strings.speech.keyEmpty} />
              {/if}
              {#if set}<button type="button" class="quiet small" data-testid="voice-{id}-remove" disabled={busy || dictation !== null} onclick={() => void removeSavedKey(id)}><span class="ui-label">{strings.speech.removeKey}</span></button>{/if}
            </div>
          </div>
        {/each}
        {#if keyError}<p class="field-error key-error" role="alert" data-testid="voice-key-error">{keyError}</p>{/if}
        {#if groqKey.trim() || openrouterKey.trim()}
          <div class="actions save"><button type="submit" class="primary small" data-testid="voice-save" disabled={busy || dictation !== null}><span class="ui-label">{strings.speech.saveKeys}</span></button></div>
        {:else if saved && savedKeys}
          <div class="actions save"><p class="saved" role="status" data-testid="voice-keys-saved"><Check size={14} /><span class="ui-label">{strings.speech.saved}</span></p></div>
        {/if}
        <!-- Falling back needs a key on each side: the switch turns on once both are saved, and always turns off. -->
        <SettingField title={strings.speech.fallback} help={strings.speech.fallbackHint} hint={bothKeys ? undefined : strings.speech.fallbackNeedsKeys}>
          {#snippet control(attributes)}
            <SettingSwitch {...attributes} data-testid="voice-fallback" checked={config!.fallback} disabled={busy || dictation !== null || (!bothKeys && !config!.fallback)}
              onchange={(event) => void apply({ fallback: event.currentTarget.checked })} />
          {/snippet}
        </SettingField>
      </form>
    {/if}
  {:else if error || pollError}
    <!-- Nothing could be read: say so where the sections would be, with a way to read again. -->
    <section class="card status" data-testid="voice-status" data-state="unread">
      <div class="status-line">
        <AlertTriangle size={16} class="alert" />
        <div class="text" role="alert">{strings.speech.statusUnread}<span class="hint reason">{error || pollError}</span></div>
        <button type="button" class="small" data-testid="voice-reload" onclick={() => { error = ''; pollError = ''; attempt++; }}><span class="ui-label">{strings.common.retry}</span></button>
      </div>
    </section>
  {/if}
</div>

<style>
  .saved { display: inline-flex; gap: 6px; align-items: center; font-size: var(--text-sm); white-space: nowrap; color: var(--color-success); }

  /* The one line that answers "can I dictate now", with the single action that gets there. */
  .status-line { display: flex; align-items: center; gap: 12px; }
  .status-line .text { flex: 1; min-width: 0; font-weight: 400; }
  .status-line .hint, .model .hint, .key .hint { display: block; margin-top: 2px; color: var(--color-muted-foreground); font-size: var(--text-sm); font-weight: 400; }
  .status-line > button { flex: none; }
  .dot { flex: none; width: 8px; height: 8px; border-radius: 50%; background: var(--color-subtle); }
  .dot.ok { background: var(--color-success); }
  .dot.busy { background: var(--color-accent); }
  .status-line :global(.alert) { flex: none; color: var(--color-danger); }
  .reason { overflow-wrap: anywhere; }
  .hint.ok { color: var(--color-success); }
  .hint.bad { color: var(--color-danger); }
  .bytes { font-variant-numeric: tabular-nums; }
  progress { display: block; width: 100%; height: 4px; margin-top: 12px; accent-color: var(--color-accent); }
  .error { max-width: var(--settings-width); margin: 0 0 16px; }

  .language { width: 10em; }
  .key-error { margin: 0 0 12px; color: var(--color-danger); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .fetching { display: inline-flex; align-items: center; gap: 6px; flex: none; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .link { flex-wrap: wrap; }
  .link .field-error { flex-basis: 100%; margin: 0; color: var(--color-danger); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .link input[aria-invalid='true'] { border-color: var(--color-danger); }

  /* A model is a radio with its size; the action on its right downloads or removes it. */
  .model { gap: 12px; }
  .pick { flex: 1; min-width: 0; height: auto; display: flex; align-items: center; gap: 12px; padding: 0; text-align: left; white-space: normal; font: inherit; color: inherit; background: none; border: none; box-shadow: none; }
  .pick:disabled { opacity: 1; }
  .pick .text { font-weight: 400; }
  .radio { flex: none; width: 16px; height: 16px; border-radius: 50%; border: 1.5px solid var(--color-edge); transition: border-color var(--dur-2) var(--ease-out-quint), border-width var(--dur-2) var(--ease-out-quint); }
  .pick:hover:not(:disabled) .radio { border-color: var(--color-muted-foreground); }
  .pick[aria-checked='true'] .radio { border: 5px solid var(--color-foreground); }
  .model :global(.spinner) { flex: none; color: var(--color-muted-foreground); animation: spin 1s linear infinite var(--loops); }

  .field { display: flex; align-items: center; gap: 8px; flex: 0 1 380px; min-width: 0; }
  .field input { flex: 1; min-width: 0; }
  .field button { flex: none; }
  .save { justify-content: flex-end; padding-bottom: 12px; }
  .paths { display: grid; gap: 12px; padding-top: 12px; }
  .paths label { display: grid; gap: 6px; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  details { margin-top: 8px; }

  /* The track and its lit option are app.css's settings segments, as on Appearance; a read-only one stays legible. */
  .segmented button:disabled { opacity: 1; }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    :global(.settings .page) .switch-row:has(.segmented),
    :global(.settings .page) .switch-row.link,
    :global(.settings .page) .switch-row.key { flex-direction: column; align-items: stretch; gap: 10px; }
    .segmented button { flex: 1; min-width: 0; }
    .field { flex-basis: auto; }
    .field input, .field button { min-height: var(--touch-target); }
    .status-line { flex-wrap: wrap; }
    .status-line > button { flex-basis: 100%; min-height: var(--touch-target); }
  }
  /* VoiceInputSettings stacks its microphone row here; the page's own row rule would centre it. */
  @media (max-width: 480px) { .page :global(.switch-row.microphone-row) { align-items: stretch; } }
  @media (prefers-reduced-motion: reduce) { .model :global(.spinner) { animation: none; } }
</style>
