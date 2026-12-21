import { afterEach, describe, expect, test, vi } from 'vitest';
import { renderMarkdown } from './markdown';
import { richMarkdown, type RichMarkdownOptions } from './rich-markdown';
import { selectedSource } from './selection-copy';

let mounted: { destroy(): void } | null = null;

function show(markdown: string, options?: RichMarkdownOptions, rich = false): HTMLElement {
  const host = document.createElement('div');
  host.innerHTML = renderMarkdown(markdown, rich);
  document.body.append(host);
  mounted = richMarkdown(host, options);
  return host;
}

afterEach(() => {
  mounted?.destroy();
  mounted = null;
  document.body.replaceChildren();
  document.documentElement.removeAttribute('style');
});

describe('richMarkdown', () => {
  test('a diagram with a trapped label is drawn with nothing that runs or loads', async () => {
    const host = show([
      '```mermaid',
      'flowchart LR',
      '  A["<img src=x onerror=alert(1)><script>alert(2)</script>"] --> B["javascript:alert(3)"]',
      '  click A "javascript:alert(4)"',
      '```'
    ].join('\n'));
    const figure = await vi.waitFor(() => {
      const found = host.querySelector('[data-testid="diagram"]');
      if (!found) throw new Error(host.querySelector('[data-testid="diagram-error"]')?.textContent ?? 'not drawn yet');
      return found;
    }, { timeout: 10_000 });
    expect(figure.querySelector('svg')).not.toBeNull();
    expect(figure.querySelector('script, img, image, foreignObject, a')).toBeNull();
    for (const element of figure.querySelectorAll('*')) {
      for (const attribute of element.attributes) {
        expect(attribute.name.startsWith('on'), `${element.localName} ${attribute.name}`).toBe(false);
        expect(attribute.value).not.toMatch(/javascript:/i);
      }
    }
    // Markup in a label is dropped to its text; an address is only words.
    expect(figure.textContent).toBe('alert(2)javascript:alert(3)');
  });

  test('a diagram that does not parse keeps its code and says why in one line', async () => {
    const host = show('```mermaid\nflowchart LR\n  A --> \n```');
    const error = await vi.waitFor(() => {
      const found = host.querySelector('[data-testid="diagram-error"]');
      if (!found) throw new Error('not drawn yet');
      return found;
    });
    // Line 2 holds the arrow with nothing after it. Since Pele 1.10.1 an error at the end of the input names it, not a line 3 the code does not have.
    expect(error.textContent).toBe("This diagram could not be drawn: Parse error on line 2: Expecting 'NODE_STRING', got 'EOF'");
    expect(host.querySelector('.md-mermaid pre code')?.textContent).toBe('flowchart LR\n  A --> ');
    expect(host.querySelector('[data-testid="diagram"]')).toBeNull();
  });

  test('streaming text becomes a drawn formula when the paragraph receives its rendered markup', async () => {
    const host = show('Energy');
    const paragraph = host.querySelector('p')!;
    paragraph.textContent = 'Energy E';
    await Promise.resolve();
    host.innerHTML = renderMarkdown('Energy \\(E = mc^2\\)', false);
    await vi.waitFor(() => expect(host.querySelector('math msup')).not.toBeNull());
  });

  test('a formula is drawn, and one Temml cannot read keeps its source', async () => {
    const host = show('Energy \\(E = mc^2\\) and \\(\\frac{a}{\\)');
    const [good, bad] = [...host.querySelectorAll<HTMLElement>('.md-math')];
    await vi.waitFor(() => {
      if (!good!.classList.contains('md-drawn') || !bad!.classList.contains('md-math-failed')) throw new Error('not drawn yet');
    });
    expect(good!.querySelector('math msup')).not.toBeNull();
    expect(bad!.textContent).toBe('\\(\\frac{a}{\\)');
    expect(bad!.title).toMatch(/^This formula could not be read: Unexpected end of input/);
  });

  test('copying a selection gives the formula and the diagram back as written', async () => {
    const host = show('Energy \\(E = mc^2\\) here.\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\nEnd.');
    await vi.waitFor(() => {
      if (host.querySelectorAll('.md-drawn').length < 2) throw new Error('not drawn yet');
    });
    const range = document.createRange();
    range.selectNodeContents(host);
    expect(selectedSource(range)).toBe('Energy \\(E = mc^2\\) here.\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\nEnd.');

    // A selection that starts inside a drawn formula takes the whole formula.
    const inside = document.createRange();
    inside.setStart(host.querySelector('math')!, 0);
    inside.setEndAfter(host.querySelector('p')!.lastChild!);
    expect(selectedSource(inside)).toBe('\\(E = mc^2\\) here.');
  });

  test('the copy button copies a diagram on a page without the clipboard API', async () => {
    const host = show('```mermaid\nflowchart LR\n  A --> B\n```');
    const copy = await vi.waitFor(() => {
      const found = host.querySelector<HTMLButtonElement>('[data-testid="diagram-copy"]');
      if (!found) throw new Error('not drawn yet');
      return found;
    });
    // Plain HTTP: no navigator.clipboard, only the copy command, which copies the selection.
    vi.stubGlobal('navigator', { ...navigator, clipboard: undefined });
    let selected = '';
    let readOnly = false;
    document.execCommand = vi.fn(() => {
      const field = document.activeElement as HTMLTextAreaElement;
      readOnly = field.readOnly;
      selected = field.value.slice(field.selectionStart, field.selectionEnd);
      return true;
    });
    try {
      copy.focus();
      copy.click();
      expect(selected).toBe('flowchart LR\n  A --> B');
      // Read-only: a phone opens no keyboard for it.
      expect(readOnly).toBe(true);
      expect(copy.textContent).toBe('Copied');
      // The field goes, and focus comes back to the button.
      expect(document.querySelector('.clipboard-copy-field')).toBeNull();
      expect(document.activeElement).toBe(copy);
    } finally {
      vi.unstubAllGlobals();
      Reflect.deleteProperty(document, 'execCommand');
    }
  });

  test('a view block opens its page from the machine and shows it only once the page is up', async () => {
    const asked: string[] = [];
    const host = show('```view\n<p>Hi</p>\n```', { viewBlock: async (html) => { asked.push(html); return { ok: true, value: 'about:blank' }; } });
    const block = host.querySelector<HTMLElement>('.md-view')!;
    const frame = await vi.waitFor(() => {
      const found = block.querySelector<HTMLIFrameElement>('[data-testid="view-block-frame"]');
      if (!found) throw new Error('not mounted yet');
      return found;
    });
    expect(asked).toEqual(['<p>Hi</p>']);
    expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
    expect(frame.getAttribute('src')).toMatch(/^about:blank#boite-view=/);
    // Loading under the placeholder: neither drawn nor its source.
    expect(block.matches('.md-drawn, .md-source')).toBe(false);
    const post = (data: unknown) => window.dispatchEvent(new MessageEvent('message', { data, source: frame.contentWindow }));
    // An accent picked while the page loads reaches it once it is up, not only at the next change.
    const sent = vi.spyOn(frame.contentWindow!, 'postMessage');
    document.documentElement.style.setProperty('--color-accent', 'rgb(1, 2, 3)');
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(sent).not.toHaveBeenCalled();
    post({ boiteView: 1, type: 'size', height: 180 });
    post({ boiteView: 1, type: 'ready' });
    expect(sent).toHaveBeenCalledWith(expect.objectContaining({ type: 'theme', theme: expect.objectContaining({ vars: expect.objectContaining({ '--color-accent': 'rgb(1, 2, 3)' }) }) }), '*');
    expect(frame.style.height).toBe('180px');
    expect(block.classList.contains('md-drawn')).toBe(true);
    expect(block.dataset.view).toBe('diagram');
    const toggle = block.querySelector<HTMLButtonElement>('[data-testid="diagram-toggle"]')!;
    toggle.click();
    expect(block.dataset.view).toBe('code');
    expect(toggle.textContent).toBe('View');
    // Hidden behind its code the page has no width: what it measures then is not kept.
    post({ boiteView: 1, type: 'size', height: 900 });
    expect(frame.style.height).toBe('180px');
  });

  test('a view block whose page cannot show keeps its code and says why', async () => {
    const refused = show('```view\n<p>A</p>\n```', { viewBlock: async () => ({ ok: false, error: 'the machine is offline' }) });
    await vi.waitFor(() => { if (!refused.querySelector('[data-testid="diagram-error"]')) throw new Error('not shown yet'); });
    expect(refused.querySelector('[data-testid="diagram-error"]')?.textContent).toBe('This view could not be shown: the machine is offline');
    expect(refused.querySelector('.md-view')?.classList.contains('md-source')).toBe(true);
    expect(refused.querySelector('.md-view pre code')?.textContent).toBe('<p>A</p>');
    mounted?.destroy();
    document.body.replaceChildren();

    // A page that loads a second time has left its own address: it is closed, even after it showed.
    const host = show('```view\n<p>B</p>\n```', { viewBlock: async () => ({ ok: true, value: 'about:blank' }) });
    const frame = await vi.waitFor(() => {
      const found = host.querySelector<HTMLIFrameElement>('[data-testid="view-block-frame"]');
      if (!found) throw new Error('not mounted yet');
      return found;
    });
    window.dispatchEvent(new MessageEvent('message', { data: { boiteView: 1, type: 'ready' }, source: frame.contentWindow }));
    frame.dispatchEvent(new Event('load'));
    frame.dispatchEvent(new Event('load'));
    expect(host.querySelector('[data-testid="view-block-frame"]')).toBeNull();
    expect(host.querySelector('[data-testid="diagram-toggle"]')).toBeNull();
    expect(host.querySelector('[data-testid="diagram-error"]')?.textContent).toBe('This view could not be shown: it left its own page');
    mounted?.destroy();
    document.body.replaceChildren();

    // Where no machine serves it, as in a file preview, it stays code.
    const plain = show('```view\n<p>C</p>\n```');
    await vi.waitFor(() => { if (!plain.querySelector('[data-testid="diagram-error"]')) throw new Error('not shown yet'); });
    expect(plain.querySelector('[data-testid="diagram-error"]')?.textContent).toBe('The view could not be shown here.');
    expect(plain.querySelector('[data-testid="diagram-copy"]')).not.toBeNull();
  });

  test('copying across a view gives back its fenced HTML', async () => {
    const host = show('Look.\n\n```view\n<p>Hi</p>\n```', { viewBlock: async () => ({ ok: true, value: 'about:blank' }) });
    const frame = await vi.waitFor(() => {
      const found = host.querySelector<HTMLIFrameElement>('[data-testid="view-block-frame"]');
      if (!found) throw new Error('not mounted yet');
      return found;
    });
    window.dispatchEvent(new MessageEvent('message', { data: { boiteView: 1, type: 'ready' }, source: frame.contentWindow }));
    const range = document.createRange();
    range.selectNodeContents(host);
    expect(selectedSource(range)).toBe('Look.\n\n```view\n<p>Hi</p>\n```');
  });

  test('a native block is drawn in place with a code toggle, copies back as its fence, and one that does not fit stays code', async () => {
    const host = show('Plan.\n\n```steps\n1. Read | the brief\n* 2. Build\n```\n\n```bars\nA | fast\nB | 2 s\n```', undefined, true);
    const [good, bad] = await vi.waitFor(() => {
      const blocks = [...host.querySelectorAll<HTMLElement>('.md-native.md-drawn')];
      if (blocks.length < 2) throw new Error('not drawn yet');
      return blocks;
    });
    expect([...good!.querySelectorAll('.md-native-title')].map(title => title.textContent)).toEqual(['Read', 'Build']);
    expect(good!.dataset.view).toBe('diagram');
    good!.querySelector<HTMLButtonElement>('[data-testid="diagram-toggle"]')!.click();
    expect(good!.dataset.view).toBe('code');
    expect(good!.querySelector('[data-testid="diagram-toggle"]')!.textContent).toBe('Block');
    // A bar with no number would draw a misleading chart: its code stays, with a copy button and no error line.
    expect(bad!.classList.contains('md-source')).toBe(true);
    expect(bad!.querySelector('[data-testid="native-block"], [data-testid="diagram-error"]')).toBeNull();
    expect(bad!.querySelector('[data-testid="diagram-copy"]')).not.toBeNull();
    const range = document.createRange();
    range.selectNodeContents(host);
    expect(selectedSource(range)).toBe('Plan.\n\n```steps\n1. Read | the brief\n* 2. Build\n```\n\n```bars\nA | fast\nB | 2 s\n```');

    // A tilde-fenced block containing triple backticks copies back with tildes; a formula selected inside one copies as the formula alone.
    mounted?.destroy();
    document.body.replaceChildren();
    const nested = show('Then.\n\n~~~steps\n1. Use \\(x^2\\) | ```\n~~~', undefined, true);
    await vi.waitFor(() => {
      if (!nested.querySelector('.md-native.md-drawn .md-math.md-drawn math')) throw new Error('not drawn yet');
    });
    const whole = document.createRange();
    whole.selectNodeContents(nested);
    expect(selectedSource(whole)).toBe('Then.\n\n~~~steps\n1. Use \\(x^2\\) | ```\n~~~');
    const insideMath = document.createRange();
    insideMath.setStart(nested.querySelector('math')!, 0);
    insideMath.setEnd(nested.querySelector('math')!, 1);
    expect(selectedSource(insideMath)).toBe('\\(x^2\\)');
  });

  test('a native block selected in part copies the text selected, not its whole fence', async () => {
    const host = show('Prices.\n\n```bars\n* ASUS XG32UCWMG (32") | 729 | 789 € chez EasyLounge\nLG 32GS95UV-B (32") | 760\n```\n\nEnd.', undefined, true);
    const block = await vi.waitFor(() => {
      const found = host.querySelector<HTMLElement>('.md-native.md-drawn');
      if (!found) throw new Error('not drawn yet');
      return found;
    });
    const [first, second] = [...block.querySelectorAll('.md-bar-label')];

    // A word inside one label: the word.
    const word = document.createRange();
    word.setStart(first!.firstChild!, 0);
    word.setEnd(first!.firstChild!, 'ASUS XG32UCWMG'.length);
    expect(selectedSource(word)).toBe('ASUS XG32UCWMG');

    // Across rows: the rows as drawn, fields split by tabs, without the hidden cue, the bar's buttons or the hidden code.
    const rows = document.createRange();
    rows.setStart(first!.firstChild!, 0);
    rows.setEnd(second!.firstChild!, 'LG 32GS95UV-B'.length);
    expect(selectedSource(rows)).toBe('ASUS XG32UCWMG (32")\t729\t789 € chez EasyLounge\nLG 32GS95UV-B');

    // Within one row, its row is not copied: its fields are still split.
    const fields = document.createRange();
    fields.setStart(first!.firstChild!, 5);
    fields.setEnd(block.querySelector('.md-bar-value')!.firstChild!, 2);
    expect(selectedSource(fields)).toBe('XG32UCWMG (32")\t72');

    // All of the block's contents is the whole block: its fence.
    const contents = document.createRange();
    contents.selectNodeContents(block);
    expect(selectedSource(contents)).toBe('```bars\n* ASUS XG32UCWMG (32") | 729 | 789 € chez EasyLounge\nLG 32GS95UV-B (32") | 760\n```');

    // From the text before into the block: that text, then the part of the block selected.
    const into = document.createRange();
    into.setStart(host.querySelector('p')!.firstChild!, 0);
    into.setEnd(first!.firstChild!, 'ASUS'.length);
    expect(selectedSource(into)).toBe('Prices.\n\nASUS');

    // A block in its Code view copies the part of the source selected, spaces included.
    block.querySelector<HTMLButtonElement>('[data-testid="diagram-toggle"]')!.click();
    const code = block.querySelector(':scope > pre code')!.firstChild!;
    const line = document.createRange();
    line.setStart(code, 1);
    line.setEnd(code, 2 + 'ASUS XG32UCWMG'.length + 1);
    expect(selectedSource(line)).toBe(' ASUS XG32UCWMG ');
  });
});
