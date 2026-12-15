import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';

const alphabet = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-';

export default {
  preprocess: vitePreprocess(),
  compilerOptions: {
    runes: true,
    // Svelte returns an unsigned 32-bit hash in base 36. Six base-64 digits
    // keep all 32 bits and the top two bits always give a CSS-safe A to D.
    cssHash: ({ css, filename, hash }) => {
      let bits = Number.parseInt(hash(filename === '(unknown)' ? css : filename ?? css), 36);
      let scope = '';
      for (let i = 0; i < 6; i++) {
        scope = alphabet[bits & 63] + scope;
        bits >>>= 6;
      }
      return scope;
    }
  }
};
