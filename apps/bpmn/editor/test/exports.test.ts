import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { ExportTarget } from '../src/api/exporter';
import { databaseTitle, failures, looksLikeNotionPage, statusParts } from '../src/features/exports/status';

const target: ExportTarget = {
  id: 't1',
  kind: 'notion',
  name: 'Team-Wiki',
  enabled: true,
  settings: { credentialKey: 'notion', parentPage: '1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d' },
  createdAt: '2026-12-15T09:58:00Z',
  lastRunAt: null,
  lastError: null,
  refresh: false,
  exported: 0,
  failed: 0,
};
const at = (time: string) => `um ${time}`;

test('the status says what the target is doing', () => {
  assert.deepEqual(statusParts(target, at), ['Erster Export startet gleich', 'noch kein Flow exportiert']);
  const ran = { ...target, lastRunAt: 'T', exported: 1 };
  assert.deepEqual(statusParts(ran, at), ['zuletzt abgeglichen um T', '1 Flow exportiert']);
  assert.deepEqual(statusParts({ ...ran, exported: 12, failed: 2 }, at), [
    'zuletzt abgeglichen um T',
    '12 Flows exportiert',
    '2 mit Fehler',
  ]);
  assert.equal(statusParts({ ...ran, refresh: true }, at)[0], 'Wird gerade neu exportiert');
  assert.equal(statusParts({ ...ran, refresh: true, enabled: false }, at)[0], 'Pausiert');
});

test('failures are named and sorted; flows no longer known keep their id', () => {
  const flows = [
    { processId: 'a', shown: 'full' as const, exportedAt: 'T', error: null },
    { processId: 'b', shown: null, exportedAt: null, error: 'Notion: 400' },
    { processId: 'c', shown: 'name' as const, exportedAt: 'T', error: 'Notion: 502' },
    { processId: 'gone', shown: null, exportedAt: null, error: 'Notion: 500' },
  ];
  const names = new Map([
    ['a', 'Urlaub'],
    ['b', 'Zeugnis'],
    ['c', 'Abrechnung'],
  ]);
  assert.deepEqual(failures(flows, names), [
    { name: 'Abrechnung', error: 'Notion: 502' },
    { name: 'gone', error: 'Notion: 500' },
    { name: 'Zeugnis', error: 'Notion: 400' },
  ]);
});

test('a Notion page is a link or an id ending in 32 hex digits', () => {
  const id = '1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d';
  for (const page of [
    id,
    '1a2b3c4d-5e6f-7a8b-9c0d-1e2f3a4b5c6d',
    `https://www.notion.so/team/Ablaeufe-${id}?pvs=4`,
    `https://www.notion.so/team/Ablaeufe-${id}/`,
    ` https://www.notion.so/${id}#abc `,
  ]) {
    assert.ok(looksLikeNotionPage(page), page);
  }
  for (const page of ['', 'https://www.notion.so/team/Ablaeufe', 'meine Seite', id.slice(1)]) {
    assert.ok(!looksLikeNotionPage(page), page);
  }
});

test('the database has its own name or flowy\'s in the language of the export', () => {
  assert.equal(databaseTitle(target.settings), 'flowy – Abläufe');
  assert.equal(databaseTitle({ ...target.settings, language: 'en' }), 'flowy – Flows');
  assert.equal(databaseTitle({ ...target.settings, databaseName: 'Prozesse' }), 'Prozesse');
});
