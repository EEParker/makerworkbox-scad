import { expect, test } from 'vitest';
import { angleStep, snappedAngle, turn } from '../src/viewport/ring.ts';

test('rotation changes resolution with radius and Shift', () => {
  expect([0.5, 1, 1.3].map((r) => angleStep(r, false))).toEqual([45, 5, 1]);
  expect(angleStep(0.5, true)).toBe(0.1);
  expect(snappedAngle(22, 0.2, 45)).toBe(22);
  expect(snappedAngle(-22, -26, 45)).toBe(-45);
});
test('the dial unwraps through zero while an edge-on drag stays linear', () => {
  expect(turn(179, -179, false)).toBeCloseTo(181);
  expect(turn(-539, 179, false)).toBeCloseTo(-541);
  expect(turn(0, 250, true)).toBe(250);
});
