<script lang="ts">
  import { desktopShell } from '../lib/shell-platform';
  import VoiceNoteChip from './VoiceNoteChip.svelte';
  import { noteLength } from '../lib/voice-note-length';
  import { ArrowUpRight, CornerDownLeft, Download, FileText, PenTool, Puzzle, SquareTerminal } from '@lucide/svelte';
  import { isDesignPinReference, uploadedFile, type Message, type PreviewReference, type Turn } from '@boite/contracts';
  import { bytes, count } from '../lib/format';
  import { isSending } from '../lib/composer-queue';
  import { decodedBytes } from '../lib/attachments';
  import { browserDownload, decodeBase64, saveAttachment, saveAttachmentUrl } from '../lib/attachment-save';
  import { galleryFrom, media, viewerHost, type Gallery, type MediaItem } from '../lib/media-gallery';
  import { fill, strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import { claudeKeywords, promptCommand, promptSegments, promptText, sentByScript } from '../lib/message-display';
  import PreviewReferences from './PreviewReferences.svelte';
  import ChatImage from './ChatImage.svelte';
  import GoneFile from './GoneFile.svelte';
  import UploadProgress from './UploadProgress.svelte';
  import { THUMB_HEIGHT } from '../lib/message-window';
  import MessageReceipts from './MessageReceipts.svelte';
  import MoveMarker from './MoveMarker.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { experimentOn } from '../lib/experiments.svelte';
  import { openIncident, resolveMentions } from '../lib/incident-mentions.svelte';
  import { mentionIds, splitMentions, type Incident } from '../lib/incidents';
  import { workspace } from '../lib/workspace.svelte';

  /**
   * A prompt in the timeline: its bubble, the pictures and files it was sent
   * with, and the two receipts under it. A picture opens in the viewer, with
   * the thread's other pictures and videos a swipe away. An agent's
   * conversation draws its user's messages with it too, from a message whose
   * pictures and files are read where the agent's turn keeps them.
   */
  let {
    store,
    message,
    turn,
    accepted,
    responded,
    edit
  }: {
    store: Store;
    message: Message;
    turn: Turn | undefined;
    /** The first tick: the core holds the prompt. */
    accepted: boolean;
    /** The second tick: the agent took it into a turn. */
    responded: boolean;
    /** Rewinds the thread to before this prompt and puts it back in the composer. */
    edit?: () => void;
  } = $props();

  type ImagePart = Extract<Message['parts'][number], { type: 'image' }>;

  /** The pictures a prompt was sent with, each with its place among the parts; an assistant message never has one. */
  function imagesOf(message: Message): { image: ImagePart; index: number }[] {
    return message.parts.flatMap((part, index) => (part.type === 'image' ? [{ image: part, index }] : []));
  }

  type FilePart = Extract<Message['parts'][number], { type: 'file' }>;

  /** In the shell the link saves the file into Downloads and opens it; a browser downloads it. */
  async function openFile(event: MouseEvent, part: FilePart): Promise<void> {
    if (!desktopShell() && !part.dataDeferred) return;
    event.preventDefault();
    const owner = store, threadId = message.threadId, messageId = message.id, index = message.parts.indexOf(part);
    try {
      const data = part.dataDeferred ? await owner.loadMessageAttachment(threadId, messageId, index) : part.data;
      if (data === null) return;
      if (!desktopShell()) browserDownload(`data:application/octet-stream;base64,${data}`, part.name ?? strings.composer.attachAlt);
      else await saveAttachment(part.name ?? strings.composer.attachAlt, decodeBase64(data), true);
    } catch (error) {
      owner.reportError(error, 'minor');
    }
  }

  const images = $derived(imagesOf(message));
  /**
   * The pictures keep to one row of thumbnails: the ones that wrap past it are
   * clipped, and a "+N" over the last one in the row unfolds the rest. Every
   * thumbnail stays laid out, so the bubble is as wide as all of them would be
   * and what fits never depends on what is shown.
   */
  let row = $state<HTMLDivElement>();
  let rowSize = $state<DOMRectReadOnly>();
  let unfolded = $state(false);
  let fits = $state(Infinity);
  let cover = $state<{ left: number; width: number } | null>(null);
  $effect(() => {
    if (images.length < 2 || !row || unfolded) { fits = Infinity; cover = null; return; }
    void rowSize?.width;
    const tiles = Array.from(row.querySelectorAll<HTMLElement>(':scope > .shot'));
    const top = tiles[0]?.offsetTop;
    const count = tiles.filter(tile => tile.offsetTop === top).length;
    const last = tiles[count - 1];
    fits = count;
    cover = count < tiles.length && last ? { left: last.offsetLeft, width: last.offsetWidth } : null;
  });
  // The tile under the +N is pointer-blocked and its focus ring would be hidden:
  // it is inert like the wrapped ones, and counted with them.
  let hidden = $derived(cover ? images.length - fits + 1 : 0);
  /** The timeline's viewer; outside one (a test, a preview) the message shows its own. */
  const host = viewerHost();
  let viewing = $state<Gallery | null>(null);
  function show(gallery: Gallery): void {
    if (host) host.open(gallery); else viewing = gallery;
  }

  /** The viewer resolves a deferred original when the picture is selected. */
  function viewed(image: ImagePart, index: number, at: number): MediaItem {
    const extension = image.mimeType.split('/')[1]?.replace('jpeg', 'jpg') ?? 'png';
    const name = image.alt || `image-${at + 1}.${extension}`;
    const { threadId, id } = message;
    const owner = store;
    const src = image.dataDeferred || !image.data ? '' : `data:${image.mimeType};base64,${image.data}`;
    return {
      src, name, mimeType: image.mimeType, kind: 'image',
      ...(!src ? { load: () => owner.loadMediaAttachment(threadId, id, index, image.mimeType) } : {}),
      save: (url: string) => {
        if (!desktopShell()) { browserDownload(url, name); return; }
        const saved = url.startsWith('data:') ? saveAttachment(name, decodeBase64(url.slice(url.indexOf(',') + 1)), false) : saveAttachmentUrl(name, url, false);
        saved.catch((error: unknown) => owner.reportError(error, 'minor'));
      }
    };
  }
  function pinMeta(pin: PreviewReference): string {
    const where = pin.design?.frameTitle ?? pin.design?.frameId ?? '';
    const extra = pin.selector ? pin.selector : `(${Math.round(pin.bounds.x)}, ${Math.round(pin.bounds.y)})`;
    return where ? `${where} · ${extra}` : extra;
  }

  const designPins = $derived(message.parts.flatMap((part) => (part.type === 'text' ? (part.previewReferences ?? []).filter(isDesignPinReference) : [])));
  const copyText = $derived.by(() => {
    const text = message.parts.flatMap((part) => part.type === 'text' ? [promptText(part)] : []).filter(Boolean).join('\n\n');
    const pins = designPins.map((pin, idx) => `#${idx + 1} ${pin.design?.frameTitle ?? pin.design?.frameId ?? ''}: ${pin.text}`).join('\n');
    return [text, pins].filter(Boolean).join('\n\n');
  });

  /** The move this prompt told the agent about, first thing the core put before its words. */
  const moved = $derived(message.parts.flatMap((part) => (part.type === 'text' && part.moved ? [part.moved] : []))[0]);
  /** The thread whose agent sent this prompt with `boite thread new`. */
  const startedBy = $derived(message.parts.flatMap((part) => (part.type === 'text' && part.startedBy ? [part.startedBy] : []))[0]);
  /** The starting thread opens while this machine still has it. */
  /** The plugin that sent this prompt in the owner's name, through turns.start. */
  const byPlugin = $derived(message.parts.flatMap((part) => (part.type === 'text' && part.byPlugin ? [part.byPlugin] : []))[0]);
  /** The `boite` command sent this prompt with nobody at a terminal: it is not the user's own words. */
  const byScript = $derived(sentByScript(message));
  /**
   * The incidents this prompt's `!123` name, read in the thread's project on
   * this Store (one batched `incidents.list` for the whole thread). Empty, and
   * the numbers plain text, while the Incidents switch is off.
   */
  let mentioned = $state<Incident[]>([]);
  $effect(() => {
    const on = experimentOn('incidents');
    const ids = on ? mentionIds(message.parts.flatMap((part) => (part.type === 'text' ? [promptText(part)] : [])).join('\n')) : [];
    const owner = store, threadId = message.threadId;
    let live = true;
    if (!ids.length) mentioned = [];
    else void resolveMentions(owner, threadId, ids).then((known) => { if (live) mentioned = known; });
    return () => { live = false; };
  });
  const starterPresent = $derived(!!startedBy && store.rowOf(startedBy.threadId)?.archived === false);
</script>

{#snippet mentionText(text: string)}{#each splitMentions(text, mentioned, mentioned[0]?.projectId ?? null) as piece, at (at)}{#if 'incident' in piece}<button type="button" class="incident-link" data-testid="incident-link" data-incident-id={piece.incident.id} data-status={piece.incident.status} title="{piece.incident.priority} · {piece.incident.title}" onclick={() => openIncident(store, message.threadId, piece.incident.id)}>{piece.text}</button>{:else}{piece.text}{/if}{/each}{/snippet}

{#if moved}<MoveMarker notice={moved} />{/if}
<!-- A prompt another thread's agent wrote reads like forwarded mail, on the agents' side: never as the user's own bubble. -->
<div class="bubble" class:agent={!!startedBy} data-testid={startedBy ? 'agent-prompt' : undefined}>
  {#if startedBy}
    <div class="agent-from" data-testid="spawn-marker" data-direction="from">
      <span class="agent-icon"><CornerDownLeft size={16} strokeWidth={1.75} aria-hidden="true" /></span>
      <span class="agent-source">
        <span class="agent-label">{strings.chat.promptFromAgent}</span>
        {#if starterPresent}
          <button type="button" class="agent-link" data-testid="spawn-marker-open" data-preload-thread={startedBy.threadId} title={strings.chat.openLinkedThread} onclick={() => void store.open(startedBy.threadId)}>{startedBy.title}</button>
        {:else}
          <strong>{startedBy.title}</strong>
        {/if}
        <span class="agent-project">{startedBy.machine ? `${startedBy.project} · ${startedBy.machine}` : startedBy.project}</span>
      </span>
    </div>
  {/if}
  {#if byPlugin}<p class="by-plugin" data-testid="by-plugin" title={byPlugin.pluginId}><Puzzle size={12} strokeWidth={1.75} aria-hidden="true" />{fill(strings.plugins.byPlugin, { name: byPlugin.pluginName })}</p>{/if}
  {#if byScript}<p class="by-plugin" data-testid="by-script"><SquareTerminal size={12} strokeWidth={1.75} aria-hidden="true" />{strings.chat.promptFromScript}</p>{/if}
  {#each message.parts as part, index (index)}
    {#if part.type === 'text'}
      {@const prompt = promptText(part)}
      {@const keywords = turn?.execution
        ? claudeKeywords(store.providerOf(turn.execution.providerId)?.protocol, turn.execution.model)
        : claudeKeywords(store.providerOf(store.openThread?.providerId ?? '')?.protocol, store.openThread?.model)}
      {@const inlineRefs = (part.previewReferences ?? []).filter((ref) => !isDesignPinReference(ref))}
      {#if prompt.length > 0 || inlineRefs.length > 0 || designPins.length === 0}
        <p class="user-text" data-testid="text-part">{#if inlineRefs.length}<PreviewReferences text={prompt} references={inlineRefs} {store} threadId={message.threadId} {keywords} />{:else}{#each promptSegments(prompt, promptCommand(prompt), keywords) as segment, at (at)}{#if segment.kind === 'command'}<span class="command">{segment.text}</span>{:else if segment.kind === 'plain'}{#if mentioned.length}{@render mentionText(segment.text)}{:else}{segment.text}{/if}{:else}<span class="keyword-{segment.kind}" data-testid="keyword-highlight">{segment.text}</span>{/if}{/each}{/if}</p>
      {/if}

      {#if part.omitted}<p class="text-omitted" data-testid="text-omitted">{fill(strings.chat.textOmitted, { count: count(part.omitted) })}</p>{/if}
    {:else if part.type === 'file' && part.gone}
      <GoneFile name={part.name} mimeType={part.mimeType} />
    {:else if part.type === 'file' && uploadedFile(part.data)}
      <span class="file-attachment" data-testid="file-part">
        <FileText size={20} strokeWidth={1.5} />
        <span><span>{part.name}</span><small>{bytes(uploadedFile(part.data)!.bytes)}</small></span>
      </span>
    {:else if part.type === 'file' && noteLength(part) !== null}
      <div class="sent-note" data-testid="file-part">
        {#key part}
          <VoiceNoteChip attachment={part} load={part.dataDeferred ? () => store.loadMessageAttachment(message.threadId, message.id, index) : undefined} />
        {/key}
        <a href={part.dataDeferred ? '#' : 'data:application/octet-stream;base64,' + part.data} download={part.name ?? strings.composer.attachAlt}
          title={part.name ?? strings.composer.attachAlt} aria-label={part.name ?? strings.composer.attachAlt} onclick={event => openFile(event, part)}>
          <Download size={15} />
        </a>
      </div>
    {:else if part.type === 'file'}
      <a class="file-attachment" data-testid="file-part" href={part.dataDeferred ? '#' : `data:application/octet-stream;base64,${part.data}`} download={part.name ?? strings.composer.attachAlt} onclick={(event) => openFile(event, part)}>
        <FileText size={20} strokeWidth={1.5} />
        <span><span>{part.name ?? strings.composer.attachAlt}</span><small>{bytes(part.bytes ?? decodedBytes(part.data))}</small></span>
        {#if isSending(message)}<UploadProgress {store} data={part.data} />{/if}
      </a>
    {/if}
  {/each}
  {#if designPins.length > 0}
    {@const canOpenDesign = experimentOn('design')}
    <div class="design-pins" data-testid="design-pin-parts">
      {#each designPins as pin, idx (pin.id)}
        <button
          type="button"
          class="pin-chip"
          data-testid="design-pin-part"
          disabled={!canOpenDesign}
          title={canOpenDesign ? strings.design.pinOpenOnCanvas : undefined}
          onclick={() => { if (canOpenDesign) void store.revealPreviewReference(message.threadId, pin); }}
        >
          <span class="pin-num">#{idx + 1}</span>
          <span class="pin-body">
            <span class="pin-comment">{pin.text}</span>
            <small class="pin-meta">
              {#if pin.design?.hasStroke}<PenTool size={10} />{/if}
              <span>{pinMeta(pin)}</span>
            </small>
          </span>
          {#if canOpenDesign}<span class="pin-go" aria-hidden="true"><ArrowUpRight size={13} /></span>{/if}
        </button>
      {/each}
    </div>
  {/if}

  {#if images.length > 0}
    <div class="images" class:unfolded bind:this={row} bind:contentRect={rowSize} style:--thumb="{THUMB_HEIGHT}px" data-testid="message-images">
      {#each images as { image, index }, at (at)}
        {#if image.gone}
          <span class="shot gone" title={image.alt ? `${image.alt} · ${strings.chat.gone.picture}` : strings.chat.gone.picture} data-testid="image-gone">
            <ChatImage {store} threadId={message.threadId} messageId={message.id} partIndex={index} {image} tile={THUMB_HEIGHT} />
          </span>
        {:else}
        <!-- One box from the blur to the light copy to the original: nothing changes size. -->
        <button
          type="button"
          class="shot"
          title={image.alt ?? strings.chat.imagePart}
          inert={at >= (cover ? fits - 1 : fits)}
          use:media={() => viewed(image, index, at)}
          onclick={(event) => show(galleryFrom(event.currentTarget, viewed(image, index, at)))}
          data-testid="image-open"
        >
          <ChatImage {store} threadId={message.threadId} messageId={message.id} partIndex={index} {image} tile={THUMB_HEIGHT} />
          {#if isSending(message)}<UploadProgress {store} data={image.data} written />{/if}
        </button>
        {/if}
      {/each}
      {#if cover}
        <button
          type="button"
          class="more"
          style:left="{cover.left}px"
          style:width="{cover.width}px"
          aria-label={fill(strings.composer.attachMore, { count: String(hidden) })}
          title={fill(strings.composer.attachMore, { count: String(hidden) })}
          onclick={() => unfolded = true}
          data-testid="message-images-more"
        >+{hidden}</button>
      {/if}
    </div>
  {/if}
</div>
{#if viewing}{@const view = viewing}<Deferred part={parts.ImageViewer} floating>{#snippet children(ImageViewer)}<ImageViewer items={view.items} index={view.index} onclose={() => viewing = null} />{/snippet}</Deferred>{/if}
<MessageReceipts {store} text={copyText} at={message.createdAt} {edit} {accepted} {responded} agent={!!startedBy}
  plugin={store === workspace.primary ? { threadId: message.threadId, messageId: message.id, role: 'user' } : undefined} />

<style>
  .by-plugin { display: flex; align-items: center; gap: 5px; margin: 0 0 6px; font-size: var(--text-xs); color: var(--color-muted-foreground); }
  .text-omitted { margin: 4px 0 0; font-size: var(--text-sm); color: var(--color-muted-foreground); }

  .command { color: var(--color-accent-text); font-weight: 600; }

  .bubble {
    max-width: min(85%, var(--prose));
    padding: 12px 16px;
    /* The user's own words carry the accent: its tint under them, a third of it on the edge. */
    background: var(--color-accent-soft);
    border: 1px solid color-mix(in oklch, var(--color-accent) 35%, transparent);
    border-radius: var(--radius-bubble);
    border-bottom-right-radius: var(--radius-sm);
    box-shadow: var(--shadow-e1);
  }

  /* A prompt another agent sent: outlined on the agent's side, so it never reads as the user's own bubble. */
  .bubble.agent {
    align-self: flex-start;
    background: transparent;
    border-color: var(--color-border);
    box-shadow: none;
    border-radius: var(--radius-lg);
    border-bottom-left-radius: var(--radius-sm);
  }
  .agent-from { display: flex; align-items: flex-start; gap: 9px; margin-bottom: 8px; color: var(--color-muted-foreground); }
  .agent-icon { display: flex; flex: none; margin-top: 2px; color: var(--color-foreground); }
  .agent-source { min-width: 0; display: flex; flex-direction: column; align-items: flex-start; gap: 2px; font-size: var(--text-sm); }
  .agent-source strong, .agent-link { color: var(--color-foreground); font-size: var(--text-sm); font-weight: 600; overflow-wrap: anywhere; white-space: normal; text-align: left; }
  .agent-link { height: auto; padding: 0; border: 0; border-radius: var(--radius-sm); background: transparent; }
  .agent-link:hover { text-decoration: underline; }
  .agent-project { overflow-wrap: anywhere; }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .bubble { max-width: 90%; padding: 10px 14px; } }

  /* A prompt reads at the answer's size (Prose). */
  .user-text {
    white-space: pre-wrap;
    word-break: break-word;
    font-size: var(--text-reading);
    line-height: var(--leading-reading);
  }

  /* The images sent with the prompt, in a row that wraps under the text. */
  .sent-note { display: flex; align-items: center; gap: 8px; width: min(226px, 100%); min-height: var(--touch-target); }
  .sent-note a { display: grid; place-items: center; width: var(--control); height: var(--control); color: var(--color-muted-foreground); }
  .file-attachment { position: relative; overflow: hidden; display: flex; align-items: center; gap: 10px; margin-top: 8px; padding: 10px 12px; border: 1px solid var(--color-border); border-radius: var(--radius-md); color: inherit; text-decoration: none; max-width: 280px; }
  .file-attachment:hover { background: var(--color-surface); }
  .file-attachment > span { min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .file-attachment > span > span { overflow-wrap: anywhere; font-size: var(--text-sm); }
  .file-attachment small { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .images {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    /* A tile's height: the picture and its border. The file name stays in the tooltip, off the bubble. */
    --tile: calc(var(--thumb) + 2px);
    max-height: var(--tile);
    overflow: hidden;
    margin-top: 8px;
  }

  .images.unfolded {
    max-height: none;
  }

  .shot {
    position: relative;
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 0;
    height: auto;
    width: auto;
    padding: 0;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: var(--color-surface);
    overflow: hidden;
    cursor: zoom-in;
  }

  .shot.gone { cursor: default; }

  .shot:hover:not(:disabled) {
    background: var(--color-surface);
    border-color: var(--color-edge);
  }

  /* Over the row's last thumbnail, which still shows through. */
  .more {
    position: absolute;
    top: 0;
    height: var(--tile);
    padding: 0;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-md);
    background: color-mix(in oklab, var(--color-background) 72%, transparent);
    color: var(--color-foreground);
    font-size: var(--text-lg);
    font-weight: 600;
    /* Placed from script: reduced motion's blanket transition would slide it there. */
    transition-property: none;
  }

  .more:hover {
    background: color-mix(in oklab, var(--color-background) 58%, transparent);
  }

  .design-pins {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .user-text + .design-pins {
    margin-top: 8px;
  }
  .pin-chip {
    display: flex;
    align-items: flex-start;
    justify-content: flex-start;
    gap: 9px;
    width: 100%;
    max-width: 380px;
    height: auto;
    padding: 8px 10px;
    border: 1px solid color-mix(in oklch, var(--color-accent) 28%, var(--color-border));
    border-radius: var(--radius-md);
    background: var(--color-surface);
    color: var(--color-foreground);
    text-align: left;
    font-weight: 400;
    white-space: normal;
  }
  .pin-chip:hover:not(:disabled) {
    background: var(--color-surface-hover);
    border-color: var(--color-accent);
    color: var(--color-foreground);
  }
  .pin-chip:disabled {
    opacity: 1;
    cursor: default;
  }
  .pin-num {
    flex: none;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 22px;
    height: 22px;
    padding: 0 5px;
    border-radius: var(--radius-full);
    background: var(--color-accent-soft);
    color: var(--color-accent-text);
    font-size: var(--text-xs);
    font-weight: 700;
    line-height: 1;
  }
  .pin-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .pin-comment {
    font-size: var(--text-sm);
    line-height: 1.38;
    color: var(--color-foreground);
    overflow-wrap: anywhere;
  }
  .pin-meta {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--color-muted-foreground);
  }
  .pin-meta > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pin-go {
    flex: none;
    color: var(--color-muted-foreground);
    margin-top: 2px;
  }
  .pin-chip:hover .pin-go {
    color: var(--color-accent);
  }

</style>
