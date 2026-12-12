/**
 * Idempotent calls of the fake agents, as the core's request receipts: a
 * `requestId` seen before returns its first result when its input is the same,
 * and is refused when the input differs.
 */
export class FakeReceipts {
  #receipts = new Map<string, { fingerprint: string; result: unknown }>();

  constructor(private readonly refuse: (message: string) => never) {}

  once<T>(requestId: string, value: unknown, run: () => T): T {
    if (!/^[A-Za-z0-9_-]{8,128}$/.test(requestId)) this.refuse('requestId: expected 8 to 128 letters, numbers, underscores or hyphens');
    const fingerprint = JSON.stringify(value);
    const previous = this.#receipts.get(requestId);
    if (previous) {
      if (previous.fingerprint !== fingerprint) this.refuse('requestId already used with different input');
      return structuredClone(previous.result) as T;
    }
    const result = run();
    this.#receipts.set(requestId, { fingerprint, result: structuredClone(result) });
    return result;
  }
}
