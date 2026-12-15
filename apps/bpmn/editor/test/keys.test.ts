import assert from 'node:assert/strict';
import { test } from 'node:test';

import { fieldKeyFromLabel, optionsFrom } from '../src/features/data/new-data-field';
import { keyFromName } from '../src/features/roles/roles-page';

test('a role key spells German letters out', () => {
  assert.equal(keyFromName('Teamleitung Süd'), 'teamleitung-sued');
  assert.equal(keyFromName('  Größe & Maße '), 'groesse-masse');
});

test('accents are dropped, not turned into hyphens', () => {
  assert.equal(keyFromName('Crème brûlée'), 'creme-brulee');
  assert.equal(keyFromName('Café'), 'cafe');
});

test('a data field key starts with a letter and has at most 40 characters', () => {
  assert.equal(fieldKeyFromLabel('Beginn am'), 'beginn-am');
  assert.equal(fieldKeyFromLabel('2. Unterschrift'), 'feld-2-unterschrift');
  assert.ok(fieldKeyFromLabel('Ein sehr langer Name für ein Datenfeld mit vielen Wörtern').length <= 40);
});

test('choice options are split at commas, trimmed, empty ones dropped', () => {
  assert.deepEqual(optionsFrom(' Urlaub, Sonderurlaub ,, Krank '), ['Urlaub', 'Sonderurlaub', 'Krank']);
});
