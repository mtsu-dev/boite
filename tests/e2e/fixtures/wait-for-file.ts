// Waits until the file its argument names exists, so an echo `[spawn:bun …]` step lasts until the test ends it.
import { existsSync } from 'node:fs';

const path = process.argv[2];
if (!path) throw new Error('wait-for-file: expected the path of the file to wait for');
while (!existsSync(path)) await Bun.sleep(20);
