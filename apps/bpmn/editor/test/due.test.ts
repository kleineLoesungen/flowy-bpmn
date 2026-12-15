import assert from 'node:assert/strict';
import { test } from 'node:test';

import { dueState, shortDay } from '../src/features/tasks/due';

const monday = new Date(2026, 11, 14);

test('a due day after today is later, today is today, before is overdue', () => {
  assert.equal(dueState('2026-12-15', monday), 'later');
  assert.equal(dueState('2026-12-14', monday), 'today');
  assert.equal(dueState('2026-12-11', monday), 'overdue');
});

test('a due day reads as weekday and date', () => {
  assert.equal(shortDay('2026-12-17'), 'Do., 17.12.');
});
