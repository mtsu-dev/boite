<script lang="ts">
  import { Check, Copy, RotateCcw, RotateCw, Send, Sliders, Sparkles, Trash2, X } from '@lucide/svelte';
  import type { DesignAnnotation, DesignDocument, DesignTweak } from '@boite/contracts';
  import { contrast, normalizeHex } from '../../lib/color-math';
  import type { SelectedElementInfo } from '../../lib/design/frame-doc';
  import { fill, strings } from '../../lib/strings';

  export type InspectorTab = 'tweaks' | 'edit' | 'pins';

  let {
    doc,
    tab = $bindable<InspectorTab>('tweaks'),
    owner,
    narrow = false,
    tweakPreview = {},
    selectedElement,
    canUndo,
    canRedo,
    ontweak,
    onextract,
    onpatchstyle,
    onpatchtext,
    onduplicateel,
    ondeleteel,
    onundo,
    onredo,
    onjumppin,
    onresolvepin,
    ondeletepin,
    onsendpins,
    onclose
  }: {
    doc: DesignDocument;
    tab?: InspectorTab;
    owner: boolean;
    narrow?: boolean;
    tweakPreview?: Record<string, string>;
    selectedElement: SelectedElementInfo | null;
    canUndo: boolean;
    canRedo: boolean;
    ontweak: (tweak: DesignTweak, nextValue: string, commit: boolean) => void;
    onextract: () => void;
    onpatchstyle: (prop: string, value: string, commit: boolean) => void;
    onpatchtext: (text: string) => void;
    onduplicateel: () => void;
    ondeleteel: () => void;
    onundo: () => void;
    onredo: () => void;
    onjumppin: (pin: DesignAnnotation) => void;
    onresolvepin: (pin: DesignAnnotation) => void;
    ondeletepin: (pin: DesignAnnotation) => void;
    onsendpins: () => void;
    onclose?: () => void;
  } = $props();

  let openPins = $derived(doc.annotations.filter((a) => !a.resolved));
  let frameTitles = $derived(new Map(doc.frames.map((f) => [f.id, f.title])));

  function tweakValue(tweak: DesignTweak): string {
    return tweakPreview[tweak.id] ?? tweak.value;
  }

  function parseRangeNumber(tweak: DesignTweak): number {
    const n = parseFloat(tweakValue(tweak));
    return Number.isFinite(n) ? n : (tweak.min ?? 0);
  }

  function rgbToHex(cssColor: string): string | null {
    const hex = normalizeHex(cssColor);
    if (hex) return hex;
    const m = /^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/.exec(cssColor);
    if (!m) return null;
    const toHex = (s: string) => Math.max(0, Math.min(255, Number(s))).toString(16).padStart(2, '0');
    return `#${toHex(m[1]!)}${toHex(m[2]!)}${toHex(m[3]!)}`;
  }

  function resolveTokenHex(varName: string): string {
    if (typeof document === 'undefined') return 'rgb(0, 0, 0)';
    const raw = getComputedStyle(document.documentElement).getPropertyValue(varName).trim();
    return rgbToHex(raw) ?? raw;
  }

  let contrastRatio = $derived.by(() => {
    if (!selectedElement) return null;
    const fg = rgbToHex(selectedElement.styles.color);
    const bg = rgbToHex(selectedElement.styles.backgroundColor);
    if (!fg || !bg) return null;
    return contrast(fg, bg);
  });
</script>

<aside class="inspector" class:overlay={narrow} data-testid="design-inspector">
  <div class="tabs" role="tablist">
    <button type="button" role="tab" aria-selected={tab === 'tweaks'} class:active={tab === 'tweaks'} onclick={() => (tab = 'tweaks')}>
      <span class="tab-label">{strings.design.tabTweaks}</span>
      {#if doc.tweaks.length > 0}<span class="badge">{doc.tweaks.length}</span>{/if}
    </button>
    {#if owner}
      <button type="button" role="tab" aria-selected={tab === 'edit'} class:active={tab === 'edit'} onclick={() => (tab = 'edit')}>
        <span class="tab-label">{strings.design.tabEdit}</span>
      </button>
    {/if}
    <button type="button" role="tab" aria-selected={tab === 'pins'} class:active={tab === 'pins'} onclick={() => (tab = 'pins')}>
      <span class="tab-label">{strings.design.tabPins}</span>
      {#if openPins.length > 0}<span class="badge accent">{openPins.length}</span>{/if}
    </button>
    {#if narrow && onclose}
      <button type="button" class="close-btn" aria-label={strings.design.closeInspector} title={strings.design.closeInspector} onclick={onclose} data-testid="design-inspector-close">
        <X size={14} strokeWidth={1.8} />
      </button>
    {/if}
  </div>

  <div class="content">
    {#if tab === 'tweaks'}
      {#if owner}
        <button type="button" class="action-row" onclick={onextract} data-testid="design-extract-btn">
          <Sparkles size={13} strokeWidth={1.8} />
          <span>{strings.design.extractSystem}</span>
        </button>
      {/if}

      {#if doc.tweaks.length === 0}
        <div class="empty">
          <Sliders size={18} strokeWidth={1.6} />
          <p>{strings.design.noTweaks}</p>
        </div>
      {:else}
        <div class="tweak-list">
          {#each doc.tweaks as tweak (tweak.id)}
            {@const currentVal = tweakValue(tweak)}
            <div class="tweak-item">
              <div class="tweak-head">
                <span class="tweak-label">{tweak.label}</span>
                <code class="tweak-var">{tweak.variable}</code>
              </div>
              {#if tweak.kind === 'color'}
                <div class="color-row">
                  <input
                    type="color"
                    value={normalizeHex(currentVal) ?? resolveTokenHex('--color-accent')}
                    disabled={!owner}
                    oninput={(e) => ontweak(tweak, (e.currentTarget as HTMLInputElement).value, false)}
                    onchange={(e) => ontweak(tweak, (e.currentTarget as HTMLInputElement).value, true)}
                  />
                  <input
                    type="text"
                    class="text-in"
                    value={currentVal}
                    disabled={!owner}
                    onchange={(e) => ontweak(tweak, (e.currentTarget as HTMLInputElement).value, true)}
                  />
                </div>
              {:else if tweak.kind === 'range'}
                <div class="range-row">
                  <input
                    type="range"
                    min={tweak.min ?? 0}
                    max={tweak.max ?? 48}
                    step={tweak.step ?? 1}
                    value={parseRangeNumber(tweak)}
                    disabled={!owner}
                    oninput={(e) => ontweak(tweak, `${(e.currentTarget as HTMLInputElement).value}${tweak.unit ?? 'px'}`, false)}
                    onchange={(e) => ontweak(tweak, `${(e.currentTarget as HTMLInputElement).value}${tweak.unit ?? 'px'}`, true)}
                  />
                  <span class="val">{currentVal}</span>
                </div>
              {:else if tweak.kind === 'choice' && tweak.options}
                <div class="choices">
                  {#each tweak.options as opt (opt)}
                    <button
                      type="button"
                      class="choice"
                      class:active={currentVal === opt}
                      disabled={!owner}
                      onclick={() => ontweak(tweak, opt, true)}
                    >
                      {opt}
                    </button>
                  {/each}
                </div>
              {:else}
                <button
                  type="button"
                  class="choice"
                  class:active={currentVal === '1' || currentVal === 'true'}
                  disabled={!owner}
                  onclick={() => ontweak(tweak, currentVal === '1' ? '0' : '1', true)}
                >
                  {currentVal}
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    {:else if tab === 'edit'}
      <div class="undo-bar">
        <button type="button" class="mini-btn" disabled={!canUndo} onclick={onundo} title={strings.design.editUndo}>
          <RotateCcw size={13} strokeWidth={1.8} /> {strings.design.editUndo}
        </button>
        <button type="button" class="mini-btn" disabled={!canRedo} onclick={onredo} title={strings.design.editRedo}>
          <RotateCw size={13} strokeWidth={1.8} /> {strings.design.editRedo}
        </button>
      </div>

      {#if !selectedElement}
        <div class="empty">
          <p>{strings.design.noSelection}</p>
        </div>
      {:else}
        <div class="el-head">
          <code class="el-tag">&lt;{selectedElement.tag}&gt;</code>
          <span class="el-sel" title={selectedElement.selector}>{selectedElement.selector}</span>
        </div>

        {#if contrastRatio !== null}
          <div class="contrast-pill" class:pass={contrastRatio >= 4.5} class:warn={contrastRatio < 4.5}>
            <span>{strings.design.editContrast}</span>
            <strong>{contrastRatio.toFixed(1)}:1 {contrastRatio >= 4.5 ? 'AA' : 'Low'}</strong>
          </div>
        {/if}

        <label class="field">
          <span>{strings.design.editText}</span>
          <input
            type="text"
            class="text-in"
            value={selectedElement.text}
            onchange={(e) => onpatchtext((e.currentTarget as HTMLInputElement).value)}
          />
        </label>

        <div class="two-col">
          <label class="field">
            <span>{strings.design.editColor}</span>
            <input
              type="color"
              value={rgbToHex(selectedElement.styles.color) ?? resolveTokenHex('--color-foreground')}
              oninput={(e) => onpatchstyle('color', (e.currentTarget as HTMLInputElement).value, false)}
              onchange={(e) => onpatchstyle('color', (e.currentTarget as HTMLInputElement).value, true)}
            />
          </label>
          <label class="field">
            <span>{strings.design.editBackground}</span>
            <input
              type="color"
              value={rgbToHex(selectedElement.styles.backgroundColor) ?? resolveTokenHex('--color-background')}
              oninput={(e) => onpatchstyle('backgroundColor', (e.currentTarget as HTMLInputElement).value, false)}
              onchange={(e) => onpatchstyle('backgroundColor', (e.currentTarget as HTMLInputElement).value, true)}
            />
          </label>
        </div>

        <div class="two-col">
          <label class="field">
            <span>{strings.design.editFontSize}</span>
            <input
              type="text"
              class="text-in"
              value={selectedElement.styles.fontSize}
              onchange={(e) => onpatchstyle('fontSize', (e.currentTarget as HTMLInputElement).value, true)}
            />
          </label>
          <label class="field">
            <span>{strings.design.editFontWeight}</span>
            <input
              type="text"
              class="text-in"
              value={selectedElement.styles.fontWeight}
              onchange={(e) => onpatchstyle('fontWeight', (e.currentTarget as HTMLInputElement).value, true)}
            />
          </label>
        </div>

        <div class="two-col">
          <label class="field">
            <span>{strings.design.editPadding}</span>
            <input
              type="text"
              class="text-in"
              value={selectedElement.styles.padding}
              onchange={(e) => onpatchstyle('padding', (e.currentTarget as HTMLInputElement).value, true)}
            />
          </label>
          <label class="field">
            <span>{strings.design.editGap}</span>
            <input
              type="text"
              class="text-in"
              value={selectedElement.styles.gap}
              onchange={(e) => onpatchstyle('gap', (e.currentTarget as HTMLInputElement).value, true)}
            />
          </label>
        </div>

        <label class="field">
          <span>{strings.design.editRadius}</span>
          <input
            type="text"
            class="text-in"
            value={selectedElement.styles.borderRadius}
            onchange={(e) => onpatchstyle('borderRadius', (e.currentTarget as HTMLInputElement).value, true)}
          />
        </label>

        <div class="el-actions">
          <button type="button" class="mini-btn" onclick={onduplicateel}>
            <Copy size={13} strokeWidth={1.8} /> {strings.design.editDuplicate}
          </button>
          <button type="button" class="mini-btn danger" onclick={ondeleteel}>
            <Trash2 size={13} strokeWidth={1.8} /> {strings.design.editDelete}
          </button>
        </div>
      {/if}
    {:else}
      <button
        type="button"
        class="send-btn"
        disabled={openPins.length === 0}
        onclick={onsendpins}
        data-testid="design-send-pins"
      >
        <Send size={13} strokeWidth={1.8} />
        <span>
          {openPins.length > 0 ? fill(openPins.length === 1 ? strings.design.sendPin : strings.design.sendPins, { count: String(openPins.length) }) : strings.design.sendPinsEmpty}
        </span>
      </button>

      {#if doc.annotations.length === 0}
        <div class="empty"><p>{strings.design.noPins}</p></div>
      {:else}
        <div class="pin-list">
          {#each doc.annotations as pin, idx (pin.id)}
            <div class="pin-card" class:resolved={pin.resolved}>
              <button type="button" class="pin-main" onclick={() => onjumppin(pin)}>
                <div class="pin-meta">
                  <span class="pin-num">#{idx + 1}</span>
                  <span class="pin-frame">{frameTitles.get(pin.frameId) ?? pin.frameId}</span>
                </div>
                {#if pin.selector}<code class="pin-sel">{pin.selector}</code>{/if}
                <p class="pin-text">{pin.text}</p>
              </button>
              <div class="pin-foot">
                <button type="button" class="mini-btn" onclick={() => onresolvepin(pin)}>
                  <Check size={12} strokeWidth={2} />
                  {pin.resolved ? strings.design.pinReopen : strings.design.pinResolve}
                </button>
                <button type="button" class="mini-btn danger" aria-label={strings.design.pinDelete} onclick={() => ondeletepin(pin)}>
                  <Trash2 size={12} strokeWidth={1.8} />
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    {/if}
  </div>
</aside>

<style>
  .inspector {
    width: 268px;
    flex: none;
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-left: 1px solid var(--color-border);
    background: var(--color-surface);
  }

  .inspector.overlay {
    position: absolute;
    inset: 0;
    width: 100%;
    z-index: 20;
    border-left: none;
  }

  .tabs {
    display: flex;
    align-items: center;
    border-bottom: 1px solid var(--color-border);
    padding: 4px;
    gap: 3px;
  }

  .tabs button.close-btn {
    flex: none;
    width: 28px;
    padding: 0;
  }

  .tabs button {
    flex: 1 1 0;
    min-width: 0;
    height: 28px;
    padding: 0 5px;
    border: none;
    background: transparent;
    color: var(--color-muted-foreground);
    font-size: 12px;
    font-weight: 500;
    border-radius: var(--radius-sm);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    overflow: hidden;
  }

  .tabs button:hover:not(:disabled) {
    background: var(--color-hover);
    color: var(--color-foreground);
  }

  .tabs button.active {
    background: var(--color-surface-2);
    color: var(--color-foreground);
  }

  .tabs button.active:hover:not(:disabled) {
    background: var(--color-surface-2);
  }

  .tab-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }

  .badge {
    flex: none;
    font-size: 10px;
    line-height: 1.3;
    padding: 1px 5px;
    border-radius: 999px;
    background: var(--color-hover);
    color: var(--color-muted-foreground);
  }

  .badge.accent {
    background: var(--color-accent-soft);
    color: var(--color-accent);
  }

  .content {
    flex: 1;
    overflow-y: auto;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .action-row,
  .send-btn {
    width: 100%;
    height: 30px;
    padding: 0 10px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: 12px;
    font-weight: 500;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    cursor: pointer;
    flex-shrink: 0;
  }

  .action-row:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .send-btn:not(:disabled) {
    background: var(--color-accent);
    color: var(--color-accent-ink);
    border-color: transparent;
  }

  .send-btn:not(:disabled):hover {
    background: var(--color-control-primary-hover);
  }

  .send-btn:disabled {
    opacity: 0.48;
    cursor: default;
  }

  .empty {
    padding: 20px 8px;
    text-align: center;
    color: var(--color-muted-foreground);
    font-size: 12px;
    line-height: 1.5;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
  }

  .empty p {
    margin: 0;
  }

  .tweak-list,
  .pin-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .tweak-item {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--color-border);
  }

  .tweak-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 6px;
  }

  .tweak-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--color-foreground);
  }

  .tweak-var {
    font-size: 10px;
    color: var(--color-subtle);
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .color-row,
  .range-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  input[type='color'] {
    flex: none;
    width: 28px;
    height: 26px;
    padding: 1px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background: transparent;
    cursor: pointer;
  }

  input[type='range'] {
    flex: 1;
    height: 22px;
    padding: 0;
    border: none;
    background: transparent;
    accent-color: var(--color-accent);
  }

  .val {
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    color: var(--color-muted-foreground);
    min-width: 36px;
    text-align: right;
  }

  .text-in {
    width: 100%;
    height: 26px;
    padding: 0 7px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-background);
    color: var(--color-foreground);
    font-size: 12px;
    min-width: 0;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .choice {
    height: auto;
    min-height: 24px;
    line-height: 1.2;
    padding: 3px 8px;
    font-size: 11px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    cursor: pointer;
  }

  .choice:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .choice.active {
    border-color: var(--color-accent);
    background: var(--color-accent-soft);
    color: var(--color-accent);
  }

  .choice.active:hover:not(:disabled) {
    background: var(--color-accent-soft);
  }

  .undo-bar,
  .el-actions,
  .two-col {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 11px;
    color: var(--color-muted-foreground);
  }

  .field > span {
    margin: 0;
    font-size: 11px;
    color: inherit;
  }

  .el-head {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .el-tag {
    font-size: 11px;
    color: var(--color-accent);
    font-weight: 600;
  }

  .el-sel {
    font-size: 11px;
    color: var(--color-muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .contrast-pill {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 5px 8px;
    border-radius: var(--radius-sm);
    font-size: 11px;
    border: 1px solid var(--color-border);
  }

  .contrast-pill.pass {
    color: var(--color-success);
    border-color: color-mix(in srgb, var(--color-success) 35%, var(--color-border));
  }

  .contrast-pill.warn {
    color: var(--color-danger);
    border-color: color-mix(in srgb, var(--color-danger) 35%, var(--color-border));
  }

  .mini-btn {
    height: 26px;
    padding: 0 8px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--color-border);
    background: var(--color-surface-2);
    color: var(--color-foreground);
    font-size: 11px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 4px;
    cursor: pointer;
  }

  .mini-btn:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .mini-btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .mini-btn.danger {
    color: var(--color-danger);
    border-color: var(--color-border);
  }

  .mini-btn.danger:hover:not(:disabled) {
    border-color: var(--color-danger);
    color: var(--color-danger);
    background: var(--color-hover);
  }

  .pin-card {
    border: 1px solid var(--color-border);
    border-radius: var(--radius-sm);
    background: var(--color-surface-2);
    overflow: hidden;
  }

  .pin-card.resolved {
    opacity: 0.6;
  }

  .pin-main {
    width: 100%;
    height: auto;
    min-width: 0;
    text-align: left;
    border: none;
    border-radius: 0;
    background: transparent;
    padding: 8px 10px;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    align-items: stretch;
    justify-content: flex-start;
    gap: 4px;
    font-weight: 400;
    white-space: normal;
    overflow-wrap: anywhere;
    color: var(--color-foreground);
  }

  .pin-main:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .pin-meta {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 6px;
    width: 100%;
    min-width: 0;
    font-size: 11px;
    color: var(--color-muted-foreground);
  }

  .pin-num {
    flex: none;
    font-weight: 600;
    color: var(--color-accent);
  }

  .pin-frame {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }

  .pin-sel {
    font-size: 10px;
    color: var(--color-subtle);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }

  .pin-text {
    margin: 0;
    font-size: 12px;
    line-height: 1.45;
    word-break: break-word;
  }

  .pin-foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 5px 8px;
    border-top: 1px solid var(--color-border);
  }
</style>
