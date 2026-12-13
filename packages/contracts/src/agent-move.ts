/** A short sample for the move dialog. Unnamed threads still count in left.threads. */
export function moveThreadTitles(titles: Iterable<string>): string[] {
  const sample: string[] = [];
  for (const title of titles) {
    const name = title.trim();
    if (name) sample.push(name);
    if (sample.length === 3) break;
  }
  return sample;
}
