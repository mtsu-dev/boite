<script lang="ts">
  import { onDestroy } from 'svelte';
  import { Copy, Download, Ellipsis, FileText, Share } from '@lucide/svelte';
  import { copyByCommand, copyText } from '../lib/clipboard';
  import { contextMenu } from '../lib/context-menu.svelte';
  import { canShareFiles, copyMediaImage, mediaFile, saveMedia, type MediaItem } from '../lib/media-gallery';
  import type { MenuItem } from '../lib/menu';
  import { mobileOverlay } from '../lib/mobile-history';
  import { desktopShell } from '../lib/shell-platform';
  import { fill, strings } from '../lib/strings';

  let { ready, notice = $bindable() }: { ready: MediaItem | null; notice: string } = $props();
  let more: HTMLButtonElement;
  const shareable = canShareFiles() && !desktopShell();
  const canCopy = typeof ClipboardItem === 'function' && typeof navigator.clipboard?.write === 'function';
  const files = new Map<string, File>();
  const menuOpen = $derived(contextMenu.current?.onpick === pick);

  $effect(() => {
    if (menuOpen) return mobileOverlay(() => contextMenu.close());
  });

  onDestroy(() => {
    if (menuOpen) contextMenu.close();
  });

  export function openMenu(event?: MouseEvent): void {
    event?.preventDefault();
    event?.stopPropagation();
    if (!ready) return;
    if (!event && menuOpen) { contextMenu.close(); return; }
    const items: MenuItem[] = [];
    if (ready.kind === 'image' && canCopy) items.push({ id: 'copy-image', label: strings.media.copyImage, glyph: Copy });
    if (ready.name) items.push({ id: 'copy-name', label: strings.media.copyName, glyph: FileText });
    items.push({ id: 'download', label: strings.artifacts.download, glyph: Download });
    if (shareable) items.push({ id: 'share', label: strings.media.share, glyph: Share });
    const rect = more.getBoundingClientRect();
    const at = event && (event.clientX || event.clientY)
      ? { x: event.clientX, y: event.clientY }
      : { x: rect.left, y: rect.bottom + 8 };
    contextMenu.show(at, items, pick, more);
  }

  export function shortcut(event: KeyboardEvent): void {
    if (!ready || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
    const key = event.key.toLowerCase();
    if (key !== 's' && !(key === 'c' && ready.kind === 'image' && canCopy)) return;
    if (key === 'c' && window.getSelection()?.toString()) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) pick(key === 's' ? 'download' : 'copy-image');
  }

  function pick(id: string): void {
    if (!ready) return;
    if (id === 'download') void download(ready);
    else if (id === 'share') void share();
    else void copy(ready, id === 'copy-image');
  }

  async function copy(current: MediaItem, image: boolean): Promise<void> {
    notice = '';
    let copied = false;
    try {
      if (image) { await copyMediaImage(current); copied = true; }
      else copied = await copyText(current.name) || copyByCommand(current.name);
    } catch { /* Report a denied write in the viewer. */ }
    if (ready?.src === current.src) notice = copied ? strings.chat.copied : strings.media.copyFailed;
  }

  $effect(() => {
    if (notice !== strings.chat.copied) return;
    const timeout = setTimeout(() => { notice = ''; }, 1800);
    return () => clearTimeout(timeout);
  });

  async function download(current: MediaItem): Promise<void> {
    notice = '';
    try { await saveMedia(current); }
    catch { if (ready?.src === current.src) notice = strings.artifacts.mediaFailed; }
  }

  /**
   * Hands the file to the share sheet. iOS opens the sheet only when it is
   * called straight from the tap, so a file already fetched is shared at once;
   * one fetched now may come too late for that, and is then ready for the next
   * tap. Without a share sheet, or for a file it refuses, the file downloads.
   */
  async function share(): Promise<void> {
    const current = ready;
    if (!current) return;
    notice = '';
    if (!shareable) { await download(current); return; }
    let file = files.get(current.src);
    try {
      if (!file) {
        file = await mediaFile(current.load ? { ...current, src: await current.load() } : current);
        files.set(current.src, file);
      }
      if (!navigator.canShare({ files: [file] })) { await download(current); return; }
      await navigator.share({ files: [file], title: current.name });
    } catch (error) {
      const name = error instanceof DOMException ? error.name : '';
      if (name === 'AbortError') return;
      if (name === 'NotAllowedError' && file) { notice = fill(strings.media.shareReady, { name: current.name }); return; }
      if (!file) { notice = fill(strings.media.shareFailed, { name: current.name }); return; }
      await download(current);
    }
  }

  // A file already in memory (an attachment, a pasted picture) is read ahead,
  // so Share can open the sheet from the tap itself.
  $effect(() => {
    const current = ready;
    if (!current || !shareable || files.has(current.src) || !/^(blob|data):/.test(current.src)) return;
    void mediaFile(current).then((file) => files.set(current.src, file), () => {});
  });
</script>

{#if shareable}<button type="button" class="ghost icon" disabled={!ready} onclick={share} aria-label={strings.media.share} title={strings.media.share} data-testid="image-viewer-share"><Share size={17} /></button>{/if}
<button type="button" class="ghost icon" class:redundant={shareable} disabled={!ready} onclick={() => ready && download(ready)} aria-label={strings.artifacts.download} title={strings.artifacts.download} data-testid="image-viewer-download"><Download size={17} /></button>
<!-- Let the click toggle the menu before the window treats this press as an outside click. -->
<button type="button" class="ghost icon" bind:this={more} disabled={!ready}
  onpointerdown={event => { if (menuOpen) event.stopPropagation(); }} onclick={() => openMenu()}
  aria-label={strings.media.actions} title={strings.media.actions} aria-haspopup="menu" aria-expanded={menuOpen} data-testid="image-viewer-actions"><Ellipsis size={18} /></button>

<style>
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .redundant { display: none; }
  }
</style>
