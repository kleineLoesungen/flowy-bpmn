import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  durationAttribute,
  durationDays,
  durationFromInput,
  durationText,
  parseDuration,
  workingTime,
} from '../src/features/diagram/duration';

test('durations are read like the model reads them (issue #151)', () => {
  assert.deepEqual(parseDuration(' 3 '), { unit: 'days', quarters: 12 });
  assert.deepEqual(parseDuration('1.5'), { unit: 'days', quarters: 6 });
  assert.deepEqual(parseDuration('0.25'), { unit: 'days', quarters: 1 });
  assert.deepEqual(parseDuration('PT4H'), { unit: 'hours', hours: 4 });
  for (const wrong of ['0', '1.3', '1,5', 'drei', '-2', '261', '1e2', 'PT0H', 'PT1.5H', 'PT2081H', 'P1D', '', null]) {
    assert.equal(parseDuration(wrong), undefined, String(wrong));
  }
});

test('what people type becomes the written form', () => {
  const written = (amount: string, unit: 'days' | 'hours') => {
    const duration = durationFromInput(amount, unit);
    return duration && durationAttribute(duration);
  };
  assert.equal(written('1,5', 'days'), '1.5');
  assert.equal(written('2', 'days'), '2');
  assert.equal(written('4', 'hours'), 'PT4H');
  assert.equal(durationFromInput('0.3', 'days'), undefined, 'quarters only');
  assert.equal(durationFromInput('2.5', 'hours'), undefined, 'whole hours only');
  assert.equal(durationFromInput('', 'days'), undefined, 'empty clears');
});

test('hours count with the working day, and short times read in hours', () => {
  assert.equal(durationDays({ unit: 'hours', hours: 4 }, 480), 0.5);
  assert.equal(durationDays({ unit: 'hours', hours: 3 }, 360), 0.5);
  assert.equal(durationText({ unit: 'days', quarters: 6 }), '1,5 Arbeitstage');
  assert.equal(durationText({ unit: 'hours', hours: 1 }), '1 Stunde');
  assert.equal(workingTime(0.5, 480), '4 Stunden');
  assert.equal(workingTime(2.25, 480), '2,25 Arbeitstage');
  assert.equal(workingTime(1, 480), '1 Arbeitstag');
});
