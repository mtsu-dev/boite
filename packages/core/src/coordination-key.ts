import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, sign } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

/** Lazily loads or creates this core's ed25519 coordination identity key. */
export class CoordinationKey {
  #key: ReturnType<typeof createPrivateKey> | null = null;
  #publicKey = '';
  #coreId = '';

  constructor(private readonly dataDir: string) {}

  #load(): void {
    if (this.#key) return;
    const file = join(this.dataDir, 'coordination-key.pem');
    if (!existsSync(file)) {
      const pair = generateKeyPairSync('ed25519');
      writeFileSync(file, pair.privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600, flag: 'wx' });
    }
    this.#key = createPrivateKey(readFileSync(file));
    this.#publicKey = createPublicKey(this.#key).export({ type: 'spki', format: 'pem' }).toString();
    this.#coreId = createHash('sha256').update(this.#publicKey).digest('hex');
  }

  get coreId(): string { return this.#coreId; }
  card(): { coreId: string; publicKey: string } { this.#load(); return { coreId: this.#coreId, publicKey: this.#publicKey }; }
  signature(input: Buffer): Buffer { this.#load(); return sign(null, input, this.#key!); }
}
