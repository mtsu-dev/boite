/** Capture belongs to this device, even when its conversation uses a remote core. */
/**
 * `rawAudio`: a model that accepts audio gets the recording itself instead of
 * its transcript, so it hears tone and emphasis as well as the words.
 */
interface VoicePrefs { enabled: boolean; microphoneId: string; rawAudio: boolean }
export const VOICE_STORAGE_KEY = 'boite.voice';

function read(): VoicePrefs {
  try {
    const value = JSON.parse(localStorage.getItem(VOICE_STORAGE_KEY) ?? 'null');
    return { enabled: value?.enabled !== false, microphoneId: typeof value?.microphoneId === 'string' ? value.microphoneId : '', rawAudio: value?.rawAudio !== false };
  } catch { return { enabled: true, microphoneId: '', rawAudio: true }; }
}

class Voice {
  current = $state<VoicePrefs>(read());

  load(): void { this.current = read(); }

  #save(patch: Partial<VoicePrefs>): void {
    this.current = { ...this.current, ...patch };
    try { localStorage.setItem(VOICE_STORAGE_KEY, JSON.stringify(this.current)); }
    catch { /* Keep the choice for this session when storage is unavailable. */ }
  }

  setEnabled(enabled: boolean): void { this.#save({ enabled }); }
  setMicrophone(microphoneId: string): void { this.#save({ microphoneId }); }
  setRawAudio(rawAudio: boolean): void { this.#save({ rawAudio }); }
}

export const voice = new Voice();
