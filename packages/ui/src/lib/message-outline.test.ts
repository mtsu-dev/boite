import { expect, test } from 'vitest';
import { MARK_STEP, markCount, markOf, promptAt } from './message-outline';

test('every prompt has its place on the rail, and marks that would touch are one', () => {
  for (const prompts of [2, 14, 70, 150, 1000]) {
    const height = Math.min((prompts - 1) * MARK_STEP, 560);
    const marks = markCount(prompts, height);
    const apart = height / (marks - 1);
    expect(apart).toBeGreaterThanOrEqual(5);
    expect(apart).toBeLessThanOrEqual(MARK_STEP);
    for (let prompt = 0; prompt < prompts; prompt++) {
      const place = height * prompt / (prompts - 1);
      expect(promptAt(place, height, prompts)).toBe(prompt);
      expect(Math.abs(markOf(prompt, prompts, marks) * apart - place)).toBeLessThanOrEqual(apart / 2 + 1e-6);
    }
    // Past an end it is the last one there.
    expect([promptAt(-9, height, prompts), promptAt(height + 9, height, prompts)]).toEqual([0, prompts - 1]);
  }
});
