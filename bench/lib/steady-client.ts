/**
 * The other client of a core that is measured, in a thread of its own so that nothing the measuring one does is counted
 * as a wait: it asks for the settings every so often, whether or not the answer before came, and keeps when it asked and
 * how long it waited. Its owner asks for that with any message.
 */
import { connect } from '../../packages/core/src/client.ts';

declare const self: Worker;

export interface Wait {
  /** When it was asked, as `Date.now` counts. */
  at: number;
  ms: number;
}

const EVERY = 10;
/** Later than this, the thread itself was held: what it measured then says nothing of the core. */
const LATE = 4;

const now = (): number => performance.timeOrigin + performance.now();

self.onmessage = async ({ data }: MessageEvent<{ url: string; token: string }>) => {
  const client = await connect(data.url, data.token, { requestTimeoutMs: 120_000 });
  let waits: Wait[] = [];
  let expected = now() + EVERY;
  const beat = setInterval(() => {
    const at = now();
    const isLate = at - expected > LATE;
    expected = at + EVERY;
    if (!isLate) void client.call('settings.get', {}).then(() => waits.push({ at, ms: now() - at }), () => {});
  }, EVERY);
  self.onmessage = ({ data: last }: MessageEvent<boolean>) => {
    if (last) {
      clearInterval(beat);
      client.close();
    }
    self.postMessage(waits);
    waits = [];
  };
  self.postMessage([]);
};
