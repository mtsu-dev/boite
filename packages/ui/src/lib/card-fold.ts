/**
 * A project card stays short: it shows its rows in order down to the last one
 * with something to say (the user's turn, work, a failure, news, a pin, the
 * open thread), at least `keep` rows, and folds the quiet rows below under one
 * "N more" line. The shown part stays the top of the list, so no row is
 * missing between two shown ones and unfolding only adds rows at the foot.
 * One row is never folded alone: its line would take the row's place.
 */
export function foldQuiet<T>(rows: readonly T[], live: (row: T) => boolean, keep = 3): { shown: T[]; folded: T[] } {
  let end = keep;
  for (let index = rows.length - 1; index >= keep; index--) {
    if (live(rows[index]!)) { end = index + 1; break; }
  }
  return rows.length - end > 1 ? { shown: rows.slice(0, end), folded: rows.slice(end) } : { shown: [...rows], folded: [] };
}
