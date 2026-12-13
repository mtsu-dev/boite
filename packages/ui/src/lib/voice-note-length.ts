// Keep the length with the name so a reloaded timeline can show it without fetching the audio.
export function noteLength(file: { name?: string | null; mimeType: string }): number | null {
  const match = /^voice-note-\d+-(\d+)\.(?:webm|ogg|m4a|wav)$/.exec(file.name ?? '');
  return match && file.mimeType.startsWith('audio/') ? Number(match[1]) / 1000 : null;
}
