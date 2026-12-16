import assert from 'node:assert/strict';
import { test } from 'node:test';

import { formatValue } from '../src/features/tasks/field-form';
import { currentLanguage, inLanguage, locale, messages, pickLanguage, useLanguage } from '../src/messages';
import { de } from '../src/messages/de';
import { en } from '../src/messages/en';

test('the pick wins, then the browser, then German', () => {
  assert.equal(pickLanguage('en', ['de-DE']), 'en');
  assert.equal(pickLanguage('de', ['en-US']), 'de');
  assert.equal(pickLanguage(null, ['fr-FR', 'en-US', 'de']), 'en');
  assert.equal(pickLanguage(undefined, ['de-AT']), 'de');
  assert.equal(pickLanguage(null, ['EN-gb']), 'en');
  assert.equal(pickLanguage(null, ['fr', 'it']), 'de');
  assert.equal(pickLanguage(null, []), 'de');
  // A pick flowy does not know (an older or newer flowy) falls back like no pick.
  assert.equal(pickLanguage('fr', ['en-US']), 'en');
});

test('switching the language switches every text and format', () => {
  useLanguage('en');
  try {
    assert.equal(currentLanguage(), 'en');
    assert.equal(messages.instances, en.instances);
    assert.equal(messages.errors.forbidden, en.errors.forbidden);
    assert.equal(locale(['en-US']), 'en-US');
    assert.equal(locale(['de-DE', 'fr']), 'en-GB');
    assert.equal(formatValue('yes-no', true), en.yes);
    // What the server wrote in every language comes in the reader's; older entries in German.
    assert.equal(inLanguage({ de: 'Mails sind nicht eingerichtet.', en: 'Mail is not set up.' }, 'x'), 'Mail is not set up.');
    assert.equal(inLanguage(undefined, 'Mails sind nicht eingerichtet.'), 'Mails sind nicht eingerichtet.');
  } finally {
    useLanguage('de');
  }
  assert.equal(messages.instances, de.instances);
  assert.equal(locale(['en-US']), 'de-DE');
  assert.equal(formatValue('date', '2026-12-24'), '24.12.2026');
});

test('every English text is filled and differs where German has words of its own', () => {
  const missing: string[] = [];
  const walk = (german: object, english: object, path: string): void => {
    for (const [key, value] of Object.entries(german)) {
      const other = (english as Record<string, unknown>)[key];
      const where = `${path}${key}`;
      if (typeof value === 'object' && value !== null) {
        walk(value as object, other as object, `${where}.`);
      } else if (typeof value === 'string' && (typeof other !== 'string' || other.trim() === '')) {
        missing.push(where);
      } else if (typeof value === 'string' && /[äöüß]/i.test(value) && other === value) {
        missing.push(`${where} (still German)`);
      }
    }
  };
  walk(de, en, '');
  assert.deepEqual(missing, []);
});
