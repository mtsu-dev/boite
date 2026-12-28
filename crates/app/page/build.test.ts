import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { bindgen, pageOf } from './build.ts';

const root = join(import.meta.dir, '..', '..', '..');

test('the page asks for the program that was built with it, under the name of its bytes', () => {
  const html = readFileSync(join(import.meta.dir, 'window.html'), 'utf8');
  const files = pageOf(html, "new URL('window_bg.wasm', import.meta.url)", new Uint8Array([1]));
  const program = Object.keys(files).find((name) => name.endsWith('_bg.wasm'))!;
  const script = program.replace('_bg.wasm', '.js');
  expect(files['window.html']).toContain(`./${program}`);
  expect(files['window.html']).toContain(`./${script}`);
  expect(files['window.html']).not.toContain('__NAME__');
  expect(files[script]).toContain(`'${program.replace('assets/', '')}'`);
  expect(Object.keys(pageOf(html, '', new Uint8Array([2])))).not.toContain(program);
});

test('the lock names the wasm-bindgen that the page takes', () => {
  expect(bindgen(readFileSync(join(root, 'Cargo.lock'), 'utf8'))).toMatch(/^0\.2\.\d+$/);
});
