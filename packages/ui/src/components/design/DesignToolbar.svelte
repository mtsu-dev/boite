<script lang="ts">
  import {
    Crosshair,
    FileUp,
    Hand,
    LayoutGrid,
    MessageSquarePlus,
    MoreVertical,
    MousePointer2,
    PanelRight,
    Pencil,
    PenTool,
    Plus,
    Send,
    SlidersHorizontal,
    Trash2
  } from '@lucide/svelte';
  import type { DesignDocument, DesignSummary } from '@boite/contracts';
  import { fill, strings } from '../../lib/strings';
  import Menu from '../Menu.svelte';
  import type { DesignTool } from './DesignArtboard.svelte';

  let {
    summaries,
    doc,
    owner,
    narrow,
    tool,
    effectiveTool,
    openPinCount,
    inspectorOpen,
    onpickdesign,
    ontogglecreate,
    onopenimport,
    onaddframe,
    ondeletedesign,
    onpicktool,
    onsendpins,
    ontoggleinspector
  }: {
    summaries: readonly DesignSummary[];
    doc: DesignDocument | null;
    owner: boolean;
    narrow: boolean;
    tool: DesignTool;
    effectiveTool: DesignTool;
    openPinCount: number;
    inspectorOpen: boolean;
    onpickdesign: (slug: string) => void;
    ontogglecreate: () => void;
    onopenimport: () => void;
    onaddframe: (preset: 'desktop' | 'tablet' | 'mobile') => void;
    ondeletedesign: () => void;
    onpicktool: (next: DesignTool) => void;
    onsendpins: () => void;
    ontoggleinspector: () => void;
  } = $props();

  let designMenuItems = $derived(
    summaries.map((s) => ({
      id: s.slug,
      label: s.title,
      hint: `${s.frameCount}`
    }))
  );

  let addFrameItems = $derived([
    { id: 'desktop', label: strings.design.frameDesktop },
    { id: 'tablet', label: strings.design.frameTablet },
    { id: 'mobile', label: strings.design.frameMobile }
  ]);

  let narrowActionItems = $derived([
    { id: 'new', label: strings.design.newDesign },
    { id: 'import', label: strings.design.import },
    ...(doc
      ? [
          { id: 'frame-desktop', label: `${strings.design.addFrame}: ${strings.design.frameDesktop}` },
          { id: 'frame-mobile', label: `${strings.design.addFrame}: ${strings.design.frameMobile}` },
          { id: 'delete', label: strings.design.deleteDesign, danger: true }
        ]
      : [])
  ]);

  function onNarrowAction(id: string): void {
    if (id === 'new') ontogglecreate();
    else if (id === 'import') onopenimport();
    else if (id === 'frame-desktop') onaddframe('desktop');
    else if (id === 'frame-mobile') onaddframe('mobile');
    else if (id === 'delete') ondeletedesign();
  }
</script>

<header class="toolbar">
  <div class="tb-group">
    {#if summaries.length > 0}
      <Menu
        items={designMenuItems}
        onpick={onpickdesign}
        label={strings.design.selectDesign}
        variant="chip"
        testid="design-picker"
      >
        <LayoutGrid size={13} strokeWidth={1.8} />
        <span class="design-name">{doc?.title ?? strings.design.heading}</span>
      </Menu>
    {:else}
      <span class="design-name plain">{strings.design.heading}</span>
    {/if}

    {#if !narrow && doc?.source && doc.source.kind !== 'boite'}
      <span class="source-badge" title={fill(strings.design.sourceBadge, { source: doc.source.kind })}>
        {doc.source.kind}
      </span>
    {/if}

    {#if owner}
      {#if narrow}
        <Menu
          items={narrowActionItems}
          onpick={onNarrowAction}
          label={strings.design.moreActions}
          variant="chip"
          testid="design-more-actions"
        >
          <MoreVertical size={14} strokeWidth={1.8} />
        </Menu>
      {:else}
        <button type="button" class="tb-btn icon" title={strings.design.newDesign} aria-label={strings.design.newDesign} onclick={ontogglecreate} data-testid="design-new-btn">
          <Plus size={14} strokeWidth={1.8} />
        </button>
        <button type="button" class="tb-btn" title={strings.design.import} onclick={onopenimport} data-testid="design-import-btn">
          <FileUp size={14} strokeWidth={1.8} />
          <span class="hide-narrow">{strings.design.import}</span>
        </button>
        {#if doc}
          <Menu
            items={addFrameItems}
            onpick={(id) => onaddframe(id as 'desktop' | 'tablet' | 'mobile')}
            label={strings.design.addFrame}
            variant="chip"
            testid="design-add-frame"
          >
            <Plus size={13} strokeWidth={1.8} />
            <span class="hide-narrow">{strings.design.addFrame}</span>
          </Menu>
          <button type="button" class="tb-btn icon danger" title={strings.design.deleteDesign} aria-label={strings.design.deleteDesign} onclick={ondeletedesign} data-testid="design-delete-btn">
            <Trash2 size={13} strokeWidth={1.8} />
          </button>
        {/if}
      {/if}
    {/if}
  </div>

  {#if doc}
    <div class="tb-group tools" role="toolbar" aria-label={strings.design.heading}>
      {#if !narrow}
        <button type="button" class="tb-btn icon" class:active={effectiveTool === 'select'} title={strings.design.toolSelect} aria-label={strings.design.toolSelect} onclick={() => onpicktool('select')}>
          <MousePointer2 size={14} strokeWidth={1.8} />
        </button>
        <button type="button" class="tb-btn icon" class:active={effectiveTool === 'hand'} title={strings.design.toolHand} aria-label={strings.design.toolHand} onclick={() => onpicktool('hand')}>
          <Hand size={14} strokeWidth={1.8} />
        </button>
      {/if}
      <button type="button" class="tb-btn icon" class:active={effectiveTool === 'pick'} title={strings.design.toolPick} aria-label={strings.design.toolPick} onclick={() => onpicktool(tool === 'pick' ? 'select' : 'pick')}>
        <Crosshair size={14} strokeWidth={1.8} />
      </button>
      <button type="button" class="tb-btn icon" class:active={effectiveTool === 'pin'} title={strings.design.toolPin} aria-label={strings.design.toolPin} onclick={() => onpicktool(tool === 'pin' ? 'select' : 'pin')} data-testid="design-tool-pin">
        <MessageSquarePlus size={14} strokeWidth={1.8} />
      </button>
      {#if !narrow}
        <button type="button" class="tb-btn icon" class:active={effectiveTool === 'draw'} title={strings.design.toolDraw} aria-label={strings.design.toolDraw} onclick={() => onpicktool(tool === 'draw' ? 'select' : 'draw')}>
          <Pencil size={14} strokeWidth={1.8} />
        </button>
        {#if owner}
          <button type="button" class="tb-btn icon" class:active={effectiveTool === 'edit'} title={strings.design.toolEdit} aria-label={strings.design.toolEdit} onclick={() => onpicktool(tool === 'edit' ? 'select' : 'edit')} data-testid="design-tool-edit">
            <PenTool size={14} strokeWidth={1.8} />
          </button>
        {/if}
      {/if}
    </div>

    <div class="tb-group right">
      {#if openPinCount > 0}
        <button type="button" class="tb-btn accent" onclick={onsendpins} title={fill(openPinCount === 1 ? strings.design.sendPin : strings.design.sendPins, { count: String(openPinCount) })}>
          <Send size={13} strokeWidth={1.8} />
          <span>{openPinCount}</span>
        </button>
      {/if}
      <button
        type="button"
        class="tb-btn icon"
        class:active={inspectorOpen}
        title={strings.design.inspector}
        aria-label={strings.design.inspector}
        onclick={ontoggleinspector}
        data-testid="design-inspector-toggle"
      >
        {#if narrow}
          <SlidersHorizontal size={14} strokeWidth={1.8} />
        {:else}
          <PanelRight size={14} strokeWidth={1.8} />
        {/if}
      </button>
    </div>
  {/if}
</header>

<style>
  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-surface);
    flex: none;
    flex-wrap: wrap;
  }

  .tb-group {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }

  .tb-group.tools,
  .tb-group.right {
    flex-shrink: 0;
  }

  .design-name {
    font-size: 12px;
    font-weight: 600;
    color: var(--color-foreground);
    max-width: 150px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .design-name.plain {
    padding: 0 6px;
  }

  .source-badge {
    font-size: 10px;
    font-weight: 500;
    padding: 2px 6px;
    border-radius: 999px;
    background: var(--color-surface-2);
    border: 1px solid var(--color-border);
    color: var(--color-muted-foreground);
    white-space: nowrap;
    flex-shrink: 0;
  }

  .tb-btn {
    height: 28px;
    padding: 0 8px;
    flex-shrink: 0;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: 12px;
    font-weight: 500;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    cursor: pointer;
    transition: background var(--dur-1), border-color var(--dur-1);
  }

  .tb-btn.icon {
    width: 28px;
    padding: 0;
  }

  .tb-btn:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .tb-btn.danger:hover:not(:disabled) {
    color: var(--color-danger);
    border-color: var(--color-danger);
    background: var(--color-hover);
  }

  .tb-btn.active {
    background: var(--color-accent-soft);
    border-color: var(--color-accent);
    color: var(--color-accent);
  }

  .tb-btn.active:hover:not(:disabled) {
    background: var(--color-accent-soft);
  }

  .tb-btn.accent {
    background: var(--color-accent);
    color: var(--color-accent-ink);
    border-color: transparent;
  }

  .tb-btn.accent:hover:not(:disabled) {
    background: var(--color-control-primary-hover);
  }

  @container (max-width: 715px) {
    .hide-narrow {
      display: none;
    }
  }
</style>
