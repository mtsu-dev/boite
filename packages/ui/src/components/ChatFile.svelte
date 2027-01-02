<script lang="ts">
  import { desktopShell } from '../lib/shell-platform';
  import { errorText } from '../lib/errors';
  import { onMount } from 'svelte';
  import { Check, Download, FileText, FolderOpen, Image, Film, Music2, Maximize2, RefreshCw } from '@lucide/svelte';
  import { ATTACHMENT_MAX_BYTES, CHAT_PREVIEW_IMAGES, FILE_TICKET_TTL_MS, chatPreviewSize, decodedBytes, imageSize, type ChatPreviewSize, type MessagePart } from '@boite/contracts';
  import { onView } from '../lib/on-view';
  import { phoneLayout } from '../lib/viewport';
  import ImageSkeleton from './ImageSkeleton.svelte';
  import type { Store } from '../lib/store.svelte';
  import { featureOn } from '../lib/features.svelte';
  import { fill, strings } from '../lib/strings';
  import { bytes, millis, percent, transferBytes } from '../lib/format';
  import { programPath } from '../lib/file-links';
  import { confirmLaunch, fileNotice } from '../lib/file-open.svelte';
  import { clientPathInfo, revealClientPath } from '../lib/local-files';
  import { browserDownload, decodeBase64, saveAttachment, saveAttachmentUrl } from '../lib/attachment-save';
  import { galleryFrom, media, viewerHost, type Gallery, type MediaItem } from '../lib/media-gallery';
  import { videoPlayable } from '../lib/video-support';
  import { mediaKey, rememberedSize, rememberSize, sameShape, type MediaSize } from '../lib/media-size';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';

  /** An attachment or an artifact of a message. A file a link names opens in the panel or the viewer (`lib/file-open.svelte.ts`). */
  let { file, store, threadId, messageId, partIndex }: {
    file: Extract<MessagePart, { type: 'file' | 'artifact' }>; store?: Store; threadId?: string; messageId?: string; partIndex?: number;
  } = $props();
  let url = $state('');
  let mime = $state('');
  let size = $state(0);
  let error = $state('');
  let loading = $state(false);
  let expanded = $state(false);
  /** The timeline's viewer; outside one (a plan, a view) this file shows its own. */
  const host = viewerHost();
  let viewing = $state<Gallery | null>(null);
  let shot = $state<HTMLElement | undefined>(undefined);
  let clip = $state<HTMLElement | undefined>(undefined);
  let imageRequested = $state(false);
  /** Where the shell saved the file, shown in place of its size. */
  let saved = $state('');
  let saving = $state(false);
  let received = $state<number | null>(null);
  let retrySave = $state<(() => void) | null>(null);
  const transferring = $derived(saving && received !== null && size > 0);
  let previewError = $state(false);
  let dimensions = $state('');
  let duration = $state(0);
  let attempt = $state(0);
  let disposed = false;
  let objectUrl = '';
  /** The attachment's decoded bytes, kept for the shell to save. */
  let body: Uint8Array<ArrayBuffer> | null = null;
  const name = $derived(file.name || strings.composer.attachAlt);
  const timelineImage = $derived(!!file && (file.type === 'artifact' || file.dataDeferred || file.bytes !== undefined)
    && CHAT_PREVIEW_IMAGES.test(file.mimeType) && !!store && !!threadId && !!messageId && partIndex !== undefined);
  const rich = $derived(featureOn('chat-artifacts'));
  const image = $derived(/^image\/(png|jpeg|gif|webp|avif|bmp)$/.test(mime));
  const pdf = $derived(mime === 'application/pdf');
  const audio = $derived(mime.startsWith('audio/'));
  const video = $derived(mime.startsWith('video/'));
  // A WebM on an iPhone without WebM support: offer the download rather than a black frame.
  const unplayable = $derived(video && !videoPlayable(mime));
  const deferredImage = $derived(image && size > ATTACHMENT_MAX_BYTES && !imageRequested);
  const previewable = $derived(image || (pdf && !!file) || audio || video);
  /**
   * A picture's own size, from the core for one it deferred or from the header
   * of the bytes it sent: the preview is drawn at it from the first frame, so
   * nothing below moves when the picture decodes.
   */
  const box = $derived.by(() => {
    if (!file || !file.mimeType.startsWith('image/')) return null;
    if (file.width && file.height) return { width: file.width, height: file.height };
    return file.type === 'file' && file.data ? imageSize(file.data) : null;
  });
  /** The size this attachment loaded at, here or in an earlier mount of its row (lib/media-size.ts). */
  const sizeKey = $derived(mediaKey({ threadId, messageId, partIndex, artifactId: file?.type === 'artifact' ? file.id : undefined }));
  let learned = $state<MediaSize | null>(null);
  /** A picture or a video, known from the part before an artifact's bytes say so. */
  const visual = $derived(image || video || (!mime && /^(image|video)\//.test(file?.mimeType ?? '')));
  /** What the preview reserves before the bytes or the metadata arrive: the picture's own size, else a size already learnt. A loaded picture that contradicts its header wins, or the box would crop it. */
  const frame = $derived.by(() => {
    const loaded = visual ? learned ?? rememberedSize(sizeKey) : null;
    return loaded && !(box && sameShape(box, loaded)) ? loaded : box;
  });
  const boxWidth = $derived(frame === null ? undefined : `min(${frame.width}px, calc(min(480px, 65vh) * ${frame.width} / ${frame.height}))`);
  const boxRatio = $derived(frame === null ? undefined : `${frame.width} / ${frame.height}`);
  /**
   * Mounted again, the file holds the size it loaded at while its bytes come back. Its kind is not
   * known yet, so it is laid out as the inline media it will be: in a full-width card the box stood
   * up to 480 px tall, then dropped to the 560 px-wide player, and the timeline jumped on every mount.
   */
  const reserved = $derived(!!file && frame !== null && !url && loading);
  const inlineMedia = $derived(!!file && (timelineImage || (image && !deferredImage) || video || audio || reserved));
  const showPreview = $derived(inlineMedia || (expanded && rich));
  /** The original keeps its own URL in the viewer. */
  let copy = $state('');
  let copyShown = $state(false);
  let copyAsked = false;
  let copyRetried = false;
  let requested: ChatPreviewSize = 576;

  async function artifactUrl(previewMax?: ChatPreviewSize): Promise<string> {
    if (file?.type !== 'artifact' || !store || !threadId || !messageId) throw new Error(strings.artifacts.failed);
    const result = await store.readArtifact(threadId, messageId, file.id, undefined, false, previewMax);
    if (!result.ok) throw new Error(result.error);
    if (!result.value.url) throw new Error(strings.chat.imageUnavailable);
    return result.value.url;
  }

  /** Near the screen, request the physical pixel size of the box (capped at 2x so 3x phones stay fast; tapping still opens the full original). */
  function near(): void {
    if (!timelineImage || !file || !shot || copy || copyAsked) return;
    copyAsked = true;
    error = '';
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    // An early intersection can precede layout. Fall back to the card's long edge.
    let edge = Math.max(shot.clientWidth, shot.clientHeight);
    if (!edge) {
      const available = shot.parentElement?.clientWidth || window.innerWidth || 560;
      const width = frame && phoneLayout() ? available : Math.min(560, available);
      const height = Math.min(480, window.innerHeight * 0.65 || 480);
      edge = frame ? Math.max(frame.width, frame.height) * Math.min(1, width / frame.width, height / frame.height) : width;
    }
    requested = chatPreviewSize(edge * dpr);
    const pending = file.type === 'artifact' ? artifactUrl(requested) : store!.loadDisplayImage(threadId!, messageId!, partIndex!, file.mimeType, requested);
    pending.then((value) => { if (!disposed) copy = value; }, (reason: unknown) => {
      copyAsked = false;
      if (!disposed) error = reason instanceof Error ? reason.message : strings.artifacts.failed;
    });
  }

  /** Players fetch their URL only near the screen; the browser reads metadata and streams the bytes. */
  function nearMedia(): void {
    if (file?.type === 'file' && file.dataDeferred && /^(video|audio)\//.test(file.mimeType) && !loading && !url && !error) void load();
  }

  /** A copy's address that stopped loading (a ticket the core forgot) is asked for again, once. */
  function copyFailed(): void {
    copy = '';
    copyShown = false;
    copyAsked = false;
    if (store && threadId && messageId) {
      if (file?.type === 'artifact') store.forgetArtifactPreview?.(threadId, messageId, file.id, requested);
      else if (partIndex !== undefined) store.forgetDisplayImage?.(threadId, messageId, partIndex, requested);
    }
    if (copyRetried) { error = strings.artifacts.mediaFailed; return; }
    copyRetried = true;
    near();
  }

  function previewItem(): MediaItem | null {
    const attachment = file, owner = store, thread = threadId, message = messageId, index = partIndex, filename = name;
    if (!timelineImage || !attachment || !owner || !thread || !message || index === undefined) return null;
    const load = async (): Promise<string> => {
      if (attachment.type === 'artifact') {
        const result = await owner.readArtifact(thread, message, attachment.id);
        if (!result.ok) throw new Error(result.error);
        if (!result.value.url) throw new Error(strings.chat.imageUnavailable);
        return result.value.url;
      }
      return await owner.loadMediaAttachment(thread, message, index, attachment.mimeType);
    };
    return { src: '', name: filename, mimeType: attachment.mimeType, kind: 'image', load, save: src => savePicture(src, filename) };
  }

  function openOriginal(): void {
    const item = previewItem();
    if (!item) return;
    const gallery = galleryFrom(shot, item);
    if (host) host.open(gallery); else viewing = gallery;
  }

  function stream(filename: string, source: string, open: boolean) {
    received = 0;
    return saveAttachmentUrl(filename, source, open, value => { if (!disposed) received = value; });
  }

  async function savePicture(source: string | (() => Promise<string>), filename: string): Promise<void> {
    if (saving) return;
    saving = true;
    error = '';
    retrySave = null;
    try {
      const original = typeof source === 'string' ? source : await source();
      if (!desktopShell()) { browserDownload(original, filename); return; }
      const result = original.startsWith('data:') ? await saveAttachment(filename, decodeBase64(original.slice(original.indexOf(',') + 1)), false)
        : await stream(filename, original, false);
      if (!disposed) saved = result?.path ?? '';
    } catch (reason) {
      error = errorText(reason);
      retrySave = () => void savePicture(previewItem()?.load ?? source, filename);
    } finally { saving = false; received = null; }
  }

  async function visitSaved(action: 'launch' | 'reveal', fresh = false): Promise<void> {
    error = '';
    retrySave = null;
    const path = saved;
    try {
      if (!fresh) {
        const kind = await clientPathInfo(path);
        if (disposed || saved !== path || saving) return;
        if (kind === 'missing') {
          saved = '';
          if (action === 'launch') return launch();
          return fileNotice.show(strings.chat.fileLink.notFoundHere, path);
        }
      }
      if (action === 'launch') await confirmLaunch(path);
      else await revealClientPath(path);
    } catch (reason) {
      error = errorText(reason);
      retrySave = () => void visitSaved(action);
    }
  }

  /**
   * The shell writes the file into Downloads and, asked to, opens it: a picture
   * or a document in its viewer. Programs ask separately after the save finishes.
   * Returns false outside the shell, where the browser handles it.
   */
  async function save(andOpen: boolean): Promise<boolean> {
    if (!desktopShell()) return false;
    if (saving) return true;
    const ask = andOpen && programPath(name);
    const open = andOpen && !ask;
    saving = true;
    error = '';
    retrySave = null;
    try {
      if (file?.type === 'artifact') await loadArtifact();
      // Older cores and shell relays return data URLs, which the native HTTP downloader cannot read.
      const bytes = body ?? (url.startsWith('data:') ? decodeBase64(url.slice(url.indexOf(',') + 1)) : null);
      saved = (bytes ? await saveAttachment(name, bytes, open) : await stream(name, url, open))?.path ?? '';
    } catch (reason) {
      error = errorText(reason);
      retrySave = () => void save(andOpen);
      return true;
    } finally { saving = false; received = null; }
    if (ask && saved && !disposed) await visitSaved('launch', true);
    return true;
  }

  /**
   * A PDF of the message, the agent's or one attached to a prompt, shows its
   * preview here: its bytes are fetched once and checked, never copied into
   * Downloads to open in another app.
   */
  async function togglePreview(): Promise<void> {
    const opening = !expanded;
    if (opening && file?.type === 'file' && file.dataDeferred && !url) await load();
    // Bytes that failed to load or are no preview after all leave it closed, with no open state and no button.
    if (!opening || (url && previewable)) expanded = opening;
  }

  /** The name or the icon: take the file out and open it. */
  async function launch(): Promise<void> {
    if (timelineImage) { openOriginal(); return; }
    if (saved && programPath(name)) return visitSaved('launch');
    if (rich && pdf && file?.type === 'file') {
      if (file.dataDeferred && !url) await load();
      // Bytes that do not start as a PDF lose the name on load, and leave as any other file.
      if (pdf && url) { expanded = !expanded; return; }
    }
    if (file?.type === 'file' && file.dataDeferred) await load();
    if (!url) return;
    if (image) { imageRequested = true; view(shot); return; }
    if (await save(true)) return;
    if (file) {
      if (file.type === 'artifact') await loadArtifact();
      browserDownload(url, name);
    }
    else expanded = !expanded;
  }

  function requestImage(): void {
    imageRequested = true;
    if (file?.type === 'file' && file.dataDeferred && box && !url && !error) void load();
  }

  function download(event: MouseEvent): void {
    if (loading || saving) { event.preventDefault(); return; }
    if (timelineImage) {
      event.preventDefault();
      const item = previewItem();
      if (!item?.load) return;
      void savePicture(item.load, item.name);
      return;
    }
    if (file?.type === 'file' && file.dataDeferred) {
      event.preventDefault();
      void load().then(async () => { if (!disposed && url && !(await save(false))) browserDownload(url, name); });
      return;
    }
    if (!desktopShell()) {
      if (file?.type === 'artifact') {
        event.preventDefault();
        void loadArtifact().then(() => browserDownload(url, name)).catch(reason => error = String(reason));
      }
      return;
    }
    event.preventDefault();
    void save(false);
  }

  async function loadArtifact(): Promise<void> {
    if (file?.type !== 'artifact' || !store || !threadId || !messageId) throw new Error(strings.artifacts.failed);
    const result = await store.readArtifact(threadId, messageId, file.id, url.split('/file/')[1]);
    if (disposed) return;
    if (!result.ok) throw new Error(result.error);
    url = result.value.url;
    mime = result.value.mimeType;
    size = result.value.bytes;
  }

  async function load() {
      loading = true;
      retrySave = null;
      error = ''; previewError = false; dimensions = ''; attempt++;
      if (objectUrl) { URL.revokeObjectURL(objectUrl); objectUrl = ''; }
      if (file?.type === 'file') { url = ''; body = null; }
      try {
        if (file?.type === 'artifact') {
          await loadArtifact();
        } else if (file) {
          if (file.dataDeferred && (!store || !threadId || !messageId || partIndex === undefined)) throw new Error(strings.artifacts.failed);
          if (file.dataDeferred && /^(video|audio)\//.test(file.mimeType)) {
            const mediaUrl = await store!.loadMediaAttachment(threadId!, messageId!, partIndex!, file.mimeType);
            if (disposed) return;
            mime = file.mimeType;
            size = file.bytes ?? 0;
            url = mediaUrl;
            return;
          }
          const data = file.dataDeferred ? await store!.loadMessageAttachment(threadId!, messageId!, partIndex!) : file.data;
          if (disposed || data === null) return;
          body = decodeBase64(data);
          mime = file.mimeType;
          if (mime === 'application/pdf' && new TextDecoder().decode(body.subarray(0, 5)) !== '%PDF-') mime = 'application/octet-stream';
          size = body.length;
          // Only inert media gets an inline URL. Other content is download-only.
          objectUrl = URL.createObjectURL(new Blob([body], { type: mime }));
          url = objectUrl;
        }
      } catch (reason) { if (!disposed) error = reason instanceof Error ? reason.message : strings.artifacts.failed; }
      finally { if (!disposed) loading = false; }
  }

  /** What the viewer shows for this file; null for what it cannot show, or a large picture not asked for yet. */
  function mediaItem(): MediaItem | null {
    if (!url || !(image || video) || deferredImage) return null;
    return { src: url, name, mimeType: mime, kind: image ? 'image' : 'video', save: saveForViewer };
  }

  function saveForViewer(): void {
    if (desktopShell()) { void save(false); return; }
    if (file?.type === 'artifact') void loadArtifact().then(() => browserDownload(url, name)).catch(reason => error = String(reason));
    else browserDownload(url, name);
  }

  function view(from: HTMLElement | undefined): void {
    if (!url || !(image || video)) return;
    // The viewer has its own player: the inline one stops so the two never play over each other.
    const inline = clip?.querySelector('video');
    if (inline && !inline.paused) inline.pause();
    const gallery = galleryFrom(from, { src: url, name, mimeType: mime, kind: image ? 'image' : 'video', save: saveForViewer });
    if (host) host.open(gallery); else viewing = gallery;
  }

  function imageLoaded(event: Event) {
    const element = event.currentTarget as HTMLImageElement;
    dimensions = `${element.naturalWidth} × ${element.naturalHeight}`;
    learned = rememberSize(sizeKey, element.naturalWidth, element.naturalHeight);
  }

  function previewLoaded(event: Event): void {
    copyShown = true;
    const { naturalWidth: width, naturalHeight: height } = event.currentTarget as HTMLImageElement;
    if (box === null || !sameShape(box, { width, height })) learned = rememberSize(sizeKey, width, height);
  }

  function mediaLoaded(event: Event) {
    const element = event.currentTarget as HTMLMediaElement;
    duration = Number.isFinite(element.duration) ? element.duration : 0;
    if (element instanceof HTMLVideoElement) {
      dimensions = `${element.videoWidth} × ${element.videoHeight}`;
      learned = rememberSize(sizeKey, element.videoWidth, element.videoHeight);
    }
  }

  onMount(() => {
    if (file && (timelineImage || (file.type === 'file' && file.dataDeferred))) {
      mime = file.mimeType; size = file.bytes ?? (file.type === 'file' ? decodedBytes(file.data) : 0);
    }
    else void load();
    const renewal = file?.type === 'artifact' && !timelineImage ? setInterval(() => {
      void loadArtifact().catch(() => {}); // A transient disconnect can retry on the next interval.
    }, FILE_TICKET_TTL_MS / 2) : null;
    const resume = () => { if (file?.type === 'artifact' && !timelineImage && !document.hidden) void loadArtifact().catch(() => {}); };
    document.addEventListener('visibilitychange', resume);
    return () => { disposed = true; document.removeEventListener('visibilitychange', resume); if (renewal) clearInterval(renewal); if (objectUrl) { if (host) host.release(objectUrl); else URL.revokeObjectURL(objectUrl); } };
  });
</script>

<section class="chat-file" class:inline-media={inlineMedia} class:sound={inlineMedia && audio} data-testid="chat-file" aria-busy={loading || saving} use:onView={nearMedia}>
  {#if timelineImage}
    <div class="preview" data-testid="artifact-content">
      <button type="button" class="shot boxed" class:shown={copyShown} style:width={boxWidth ?? '560px'} style:aspect-ratio={boxRatio ?? '16 / 9'} bind:this={shot} use:onView={near}
        use:media={previewItem} onclick={openOriginal} title={strings.artifacts.enlarge} aria-label={fill(strings.artifacts.enlargeFile, { name })} data-testid="artifact-open-original">
        {#if copy}<img class="copy" src={copy} alt={name} decoding="async" onload={previewLoaded} onerror={copyFailed} data-testid="artifact-copy" />{/if}
        <ImageSkeleton preview={file?.preview} previewId="artifact-blur" shown={copyShown} failed={!!error} />
        <span class="enlarge"><Maximize2 size={16} /></span>
      </button>
    </div>
  {:else if reserved}
    <!-- Mounted again, the file keeps the size it loaded at while its bytes come back. -->
    <div class="preview" data-testid="artifact-reserved"><div class="clip boxed" style:width={boxWidth} style:aspect-ratio={boxRatio}><ImageSkeleton /></div></div>
  {:else if showPreview && url}
    <div class="preview" data-testid="artifact-content">
      {#if previewError || unplayable}
        <div class="media-fallback" role="status" data-testid="media-fallback">{#if video}<Film size={28} />{:else}<FileText size={28} />{/if}<p>{video ? strings.artifacts.videoFailed : strings.artifacts.mediaFailed}</p>
          <div class="fallback-actions">
            {#if video}<a class="ghost small download-label" href={url} download={name} onclick={download} data-testid="media-fallback-download"><Download size={14} /><span class="ui-label">{strings.artifacts.download}</span></a>{/if}
            {#if !unplayable}<button type="button" class="ghost small" onclick={load}><RefreshCw size={14} /><span class="ui-label">{strings.common.retry}</span></button>{/if}
          </div>
        </div>
      {:else}
        {#key attempt}
          {#if image}<button type="button" class="shot" class:boxed={frame !== null} class:shown={!!dimensions} style:width={boxWidth} style:aspect-ratio={boxRatio} bind:this={shot} use:media={mediaItem} onclick={() => view(shot)} title={strings.artifacts.enlarge} aria-label={fill(strings.artifacts.enlargeFile, { name })} data-testid="artifact-enlarge">
            <img class:copy={frame !== null} src={url} alt={name} loading="lazy" decoding="async" onload={imageLoaded} onerror={() => previewError = true} />
            {#if frame !== null}<ImageSkeleton preview={box !== null ? file?.preview : undefined} shown={!!dimensions} />{/if}
            <span class="enlarge"><Maximize2 size={16} /></span></button>
          {:else if pdf && file}
            <!-- Only signature-checked PDF content reaches the built-in viewer. -->
            <iframe title={name} src={url} referrerpolicy="no-referrer"></iframe>
          {:else if video}<div class="clip" class:boxed={frame !== null} style:width={boxWidth} style:aspect-ratio={boxRatio} bind:this={clip} use:media={mediaItem}><video src={url} aria-label={name} controls playsinline preload="metadata" onloadedmetadata={mediaLoaded} onerror={() => previewError = true}><track kind="captions" /></video><button type="button" class="enlarge" onclick={() => view(clip)} title={strings.artifacts.enlarge} aria-label={strings.artifacts.enlarge} data-testid="video-enlarge"><Maximize2 size={16} /></button></div>
          {:else if audio}<audio src={url} aria-label={name} controls preload="metadata" onloadedmetadata={mediaLoaded} onerror={() => previewError = true}></audio>
          {:else}<p>{strings.artifacts.unavailable}</p>{/if}
        {/key}
      {/if}
    </div>
  {/if}
  <div class="file-row">
    <button type="button" class="identity" onclick={launch} disabled={saving || loading || (!timelineImage && !url && !(file?.type === 'file' && file.dataDeferred))} title={saved || name}
      aria-label={fill(strings.chat.openFile, { name })} data-testid="artifact-launch">
      {#if image}<Image size={18} />{:else if video}<Film size={18} />{:else if audio}<Music2 size={18} />{:else}<FileText size={20} />{/if}
      <span class="label"><span class="filename">{name}</span>
        {#if transferring && received !== null}
          <small class="transfer">{fill(strings.chat.openingProgress, { received: transferBytes(received), total: transferBytes(size) })} <strong>{percent(Math.min(100, Math.floor(100 * received / size)))}</strong></small>
        {:else}
          <small>{loading ? strings.artifacts.loading : saving ? strings.artifacts.saving : saved ? strings.artifacts.saved : [bytes(size), dimensions || (box ? `${box.width} × ${box.height}` : ''), duration ? millis(duration * 1000) : ''].filter(Boolean).join(' · ')}</small>
        {/if}
      </span>
    </button>
    {#if url || timelineImage || (file?.type === 'file' && file.dataDeferred)}
      {#if deferredImage && !timelineImage}<button class="ghost small" type="button" onclick={requestImage} data-testid="artifact-load-image"><span class="ui-label">{strings.artifacts.loadImage}</span></button>
      {:else if rich && previewable && !inlineMedia}<button class="ghost small" type="button" onclick={() => void togglePreview()} aria-expanded={expanded} data-testid="artifact-preview"><span class="ui-label">{strings.artifacts.preview}</span></button>{/if}
      {#if saved && !saving}
        <button type="button" class="ghost small download" onclick={() => void visitSaved('reveal')} aria-label={strings.chat.revealFile} title={strings.chat.revealFile}><FolderOpen size={16} /></button>
      {/if}
      <a class="ghost small download" href={url || '#'} download={name} onclick={download} data-testid="artifact-download" aria-label={strings.artifacts.download} aria-disabled={saving || loading} title={strings.artifacts.download}>{#if saved && !saving}<Check size={16} />{:else}<Download size={16} />{/if}</a>
    {/if}
  </div>
  {#if saving}
    <progress aria-label={name} value={transferring ? received ?? 0 : undefined} max={size || 1}></progress>
  {/if}
  {#if error}<div class="error" role="alert"><p>{error}</p><button type="button" class="ghost small" onclick={retrySave ?? (timelineImage ? near : load)} disabled={loading || saving}><span class="ui-label">{strings.common.retry}</span></button></div>{/if}
</section>
{#if viewing}{@const view = viewing}<Deferred part={parts.ImageViewer} floating>{#snippet children(ImageViewer)}<ImageViewer items={view.items} index={view.index} onclose={() => viewing = null} />{/snippet}</Deferred>{/if}

<style>
  .chat-file { margin-block: 10px; max-width: 100%; min-width: 0; border-radius: var(--radius-lg); background: var(--color-surface); overflow: hidden; display: flex; flex-direction: column; }
  .inline-media { width: fit-content; min-width: min(240px, 100%); max-width: min(560px, 100%); }
  /* A player has no size of its own: fitted to the file name, its seek bar was too short to aim at a moment. */
  .sound { width: min(560px, 100%); }
  .file-row { display: flex; align-items: center; gap: 10px; padding: 10px 12px; min-width: 0; order: 0; }
  .inline-media .file-row { order: 1; }
  .identity { flex: 1; min-width: 0; display: flex; align-items: center; gap: 10px; height: auto; margin: -6px; padding: 6px; border: 0; border-radius: var(--radius-sm); background: none; color: inherit; font: inherit; font-weight: 400; text-align: left; justify-content: flex-start; }
  .identity:hover:not(:disabled) { background: var(--color-hover); }
  .identity:disabled { cursor: default; opacity: 1; }
  .identity :global(svg) { flex: none; }
  .label { min-width: 0; display: flex; flex-direction: column; gap: 2px; font-size: var(--text-sm); }
  .filename { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .shot { position: relative; display: block; width: 100%; height: auto; padding: 0; border: 0; border-radius: 0; background: none; cursor: zoom-in; }
  .shot:hover:not(:disabled) { background: none; }
  /* Sized from the picture, the box keeps its height while the bytes load and decode. */
  .shot.boxed { max-width: 100%; margin: auto; overflow: hidden; background: var(--color-surface-2); }
  .shot.boxed img { position: absolute; top: 0; left: 0; width: 100%; height: 100%; min-height: 0; max-height: none; object-fit: cover; }
  .shot.boxed .copy { opacity: 0; }
  .shot.boxed.shown .copy { opacity: 1; }
  .enlarge { position: absolute; right: 10px; top: 10px; display: grid; place-items: center; width: 30px; height: 30px; border-radius: var(--radius-sm); background: var(--color-surface); box-shadow: var(--shadow-e1); opacity: 0; transition: opacity var(--dur-1); }
  .shot:hover .enlarge, .shot:focus-visible .enlarge, .shot.boxed:hover .enlarge, .clip:hover .enlarge, .clip .enlarge:focus-visible { opacity: 1; }
  .clip { position: relative; }
  /* Sized from a size already learnt, the player keeps its box while the metadata loads. */
  .clip.boxed { max-width: 100%; margin: auto; }
  .clip.boxed video { width: 100%; height: 100%; min-width: 0; max-height: none; }
  .clip .enlarge { padding: 0; border: 0; color: inherit; }
  small { color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .transfer { font-variant-numeric: tabular-nums; }
  .transfer strong { margin-inline-start: 6px; color: var(--color-accent-text); }
  progress { order: 2; width: 100%; height: 4px; border: 0; accent-color: var(--color-accent); }
  progress[value] { appearance: none; background: var(--color-accent-soft); }
  progress::-webkit-progress-bar { background: var(--color-accent-soft); }
  progress::-webkit-progress-value { background: var(--color-accent); }
  progress::-moz-progress-bar { background: var(--color-accent); }
  .download { display: inline-flex; align-items: center; justify-content: center; min-height: var(--control); }
  .fallback-actions { display: flex; flex-wrap: wrap; justify-content: center; gap: 8px; }
  .download-label { display: inline-flex; align-items: center; gap: 6px; min-height: 40px; padding-inline: 12px; color: var(--color-foreground); text-decoration: none; }
  .preview { order: 1; border-top: 1px solid var(--color-border); background: var(--color-surface-2); }
  .inline-media .preview { order: 0; border-top: 0; border-bottom: 1px solid var(--color-border); }
  .media-fallback { min-height: 150px; max-width: 360px; display: flex; align-items: center; justify-content: center; flex-direction: column; padding: 20px; text-align: center; color: var(--color-muted-foreground); }
  .error { order: 2; padding: 0 12px 10px; }
  p { margin: 12px; font-size: var(--text-sm); overflow-wrap: anywhere; }
  /* Text belongs to the conversation's vertical scroll; long lines still scroll sideways. */
  img, video { display: block; width: auto; height: auto; max-width: 100%; max-height: min(480px, 65vh); margin: auto; object-fit: contain; }
  img { min-height: 80px; }
  video { min-width: min(320px, 100%); }
  audio { width: 100%; }
  iframe { display: block; width: 100%; height: 420px; border: 0; }
  @media (hover: none) { .enlarge { opacity: 1; } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .inline-media { max-width: 100%; } .file-row { padding: 8px 10px; gap: 6px; } .download { min-width: 40px; min-height: 40px; } }
</style>
