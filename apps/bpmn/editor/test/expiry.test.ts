import assert from 'node:assert/strict';
import { test } from 'node:test';

import { addDays, hasExpired, lastDay, today } from '../src/features/api-keys/expiry';

test('today is the local calendar day', () => {
  assert.equal(today(new Date(2026, 11, 15, 23, 59)), '2026-12-15');
  assert.equal(today(new Date(2027, 0, 5, 0, 1)), '2027-01-05');
});

test('days are added across months, years and daylight saving', () => {
  assert.equal(addDays('2026-12-15', 30), '2027-01-14');
  assert.equal(addDays('2027-03-20', 10), '2027-03-30');
  assert.equal(addDays('2028-02-28', 1), '2028-02-29');
});

test('the last day follows the choice', () => {
  assert.equal(lastDay('90', '2026-12-15'), '2027-03-15');
  assert.equal(lastDay('365', '2026-12-15'), '2027-12-15');
  assert.equal(lastDay('never', '2026-12-15'), null);
  assert.equal(lastDay('day', '2026-12-15', '2027-06-30'), '2027-06-30');
  assert.equal(lastDay('day', '2026-12-15', ''), null);
});

test('a key works through its last day', () => {
  assert.equal(hasExpired('2026-12-15', '2026-12-15'), false);
  assert.equal(hasExpired('2026-12-14', '2026-12-15'), true);
  assert.equal(hasExpired(null, '2099-01-01'), false);
});
