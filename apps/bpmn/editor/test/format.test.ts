import assert from 'node:assert/strict';
import { test } from 'node:test';

import { initials } from '../src/dom';
import { inputValue, startOfDay } from '../src/features/deputies/deputies-page';
import { matches } from '../src/features/picker/search-picker';
import { formatValue } from '../src/features/tasks/field-form';

test('values read as in German', () => {
  assert.equal(formatValue('amount', 12.5), '12,50 €');
  assert.equal(formatValue('number', 1234.5), '1.234,5');
  assert.equal(formatValue('date', '2026-12-24'), '24.12.2026');
  assert.equal(formatValue('yes-no', true), 'Ja');
  assert.equal(formatValue('text', null), '–');
});

test('initials take the first letters of up to two words', () => {
  assert.equal(initials('Sebastian Vogel'), 'SV');
  assert.equal(initials('anna.berg@example.com'), 'AB');
  assert.equal(initials('  '), '');
});

test('a date input value stays the same local day', () => {
  assert.equal(inputValue(startOfDay('2026-03-29')), '2026-03-29');
});

test('every word of a search occurs in the label or the detail', () => {
  const option = { value: 'hr', label: 'Personal', detail: 'Teamleitung Süd' };
  assert.ok(matches(option, 'pers süd'));
  assert.ok(!matches(option, 'pers nord'));
  assert.ok(matches(option, '  '));
});
