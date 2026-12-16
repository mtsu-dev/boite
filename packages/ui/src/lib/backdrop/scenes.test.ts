import { expect, test } from 'vitest';
import { layout, mix, neutral, rng, wrap } from './drawing';
import { BACKDROP_SCENES, scenes } from './scenes';
import { strings } from '../strings';

test('every illustration in the draw has a labelled picker tile and its own factory', async () => {
  expect(BACKDROP_SCENES).toEqual(Object.keys(strings.settings.backdropScenes));
  const factories = await Promise.all(BACKDROP_SCENES.map(async (id) => (await scenes[id]()).default));
  expect(new Set(factories).size).toBe(BACKDROP_SCENES.length);
  for (const create of factories) expect(typeof create).toBe('function');
});

test('both compositions start with the pointer at rest in their own centre and no inherited taps', () => {
  for (const phone of [true, false]) {
    const options = layout(phone);
    const fresh = () => neutral(options);
    const input = fresh();
    input.taps.push({ x: 1, y: 1, age: 0 });
    expect(fresh()).toEqual({ x: options.w / 2, y: options.h / 2, dx: 0, dy: 0, power: 0, gesture: 0, taps: [] });
  }
});

test('the same seed rebuilds identical details and negative offsets stay on the loop', () => {
  const first = rng(42), next = rng(42);
  for (let i = 0; i < 100; i++) expect(first()).toBe(next());
  expect(wrap(-3, 10)).toBe(7);
  expect(wrap(17, 10)).toBe(7);
});

test('mix clamps to the two endpoints and adds no hue to grey tones', () => {
  expect(mix([10, 10, 10], [240, 240, 240], 0.5)).toEqual([125, 125, 125]);
  expect(mix([10, 10, 10], [0, 80, 200], -1)).toEqual([10, 10, 10]);
  expect(mix([10, 10, 10], [0, 80, 200], 2)).toEqual([0, 80, 200]);
});
