/** Writes `value` in `node` from the first letter that differs: a selection in what stays is not lost, as it is when the whole text is set again. */
function write(node: Text, value: string): void {
  const old = node.data;
  let same = 0;
  if (value.startsWith(old)) same = old.length;
  else while (same < value.length && old[same] === value[same]) same += 1;
  if (same < old.length || same < value.length) node.replaceData(same, old.length - same, value.slice(same));
}

/** The element of a closed span (`DraftParts`), without its marks: code, or words in italics, in bold or in both, with the code among them. */
function span(piece: string): Element {
  if (piece.startsWith('`')) return Object.assign(document.createElement('code'), { textContent: piece.slice(1, -1) });
  const marks = piece.lastIndexOf('*', 2) + 1;
  const words = piece.slice(marks, -marks).split(/(`[^`]+`)/).map((part, at) => at % 2 ? span(part) : part);
  const outer = document.createElement(marks === 2 ? 'strong' : 'em');
  const inner = marks === 3 ? outer.appendChild(document.createElement('strong')) : outer;
  inner.append(...words);
  return outer;
}

/** What each drawn span was written as. */
const written = new WeakMap<Node, string>();

/**
 * The text of an element an agent is still writing, cut at its closed spans,
 * the odd pieces: each word changes the end of the last one alone.
 */
export function writtenText(node: HTMLElement, pieces: readonly string[]): { update(pieces: readonly string[]): void } {
  const update = (next: readonly string[]) => {
    for (const [at, piece] of next.entries()) {
      const drawn = node.childNodes[at];
      if (at % 2 === 0) {
        if (drawn) write(drawn as Text, piece);
        else node.append(piece);
      } else if (!drawn || written.get(drawn) !== piece) {
        const made = span(piece);
        written.set(made, piece);
        if (drawn) drawn.replaceWith(made);
        else node.append(made);
      }
    }
    while (node.childNodes.length > next.length) node.lastChild!.remove();
  };
  update(pieces);
  return { update };
}
