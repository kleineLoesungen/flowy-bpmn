import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Role } from '../src/api/directory';
import { allFlowsFileName, bpmnFileName } from '../src/features/import/download';
import {
  type Catalogs,
  combine,
  type FileFindings,
  fieldKeyOf,
  fieldsToCreate,
  fieldType,
  flowName,
  isDecided,
  roleKeyOf,
  rolesToCreate,
  suggest,
} from '../src/features/import/import-plan';
import { createZip, looksLikeZip, readZip } from '../src/features/import/zip';

const role = (key: string, name: string, builtIn = false): Role => ({
  key,
  name,
  builtIn,
  memberCount: 1,
  deletedAt: null,
});

const catalogs: Catalogs = {
  roles: [role('everyone', 'everyone', true), role('antragsteller', 'Antragsteller'), role('hr', 'Personalabteilung')],
  fields: [{ key: 'beginn', label: 'Erster Urlaubstag', type: 'date' }],
  elements: [{ key: 'antrag-stellen', name: 'Antrag stellen' }],
  flows: [{ key: 'urlaub', name: 'Urlaub' }],
  credentials: [{ key: 'hr-api', name: 'Personal-API' }],
};

const findings: FileFindings = {
  name: '',
  processId: 'Process_1',
  processes: 1,
  roles: [
    { ref: 'antragsteller', key: 'antragsteller', name: 'Staff' },
    { ref: 'role:personalabteilung', name: 'personalabteilung' },
    { ref: 'role:Einkauf', name: 'Einkauf' },
  ],
  fields: [
    { ref: 'beginn', key: 'beginn', label: 'Beginn', type: 'date' },
    { ref: 'field:erster urlaubstag', label: 'erster urlaubstag', type: 'text' },
    { ref: 'field:Betrag', label: 'Betrag', type: 'number' },
  ],
  elements: ['antrag-stellen', 'pruefen'],
  calls: ['urlaub', 'Urlaub', 'reise'],
  credentials: ['hr-api', 'personal-api', 'mail-server'],
  conditions: ['ja'],
  unsupported: [],
};

test('known keys go in unchanged, the rest by name or anew', () => {
  const decisions = suggest(findings, catalogs, true);
  assert.equal(decisions.roles.has('antragsteller'), false);
  assert.deepEqual(decisions.roles.get('role:personalabteilung'), { kind: 'existing', key: 'hr' });
  assert.deepEqual(decisions.roles.get('role:Einkauf'), { kind: 'create', key: 'einkauf', name: 'Einkauf' });
  assert.equal(decisions.fields.has('beginn'), false);
  assert.deepEqual(decisions.fields.get('field:erster urlaubstag'), { kind: 'existing', key: 'beginn' });
  assert.deepEqual(decisions.fields.get('field:Betrag'), {
    kind: 'create',
    field: { key: 'betrag', label: 'Betrag', type: 'number' },
  });
  assert.deepEqual([...decisions.elements], [['pruefen', { kind: 'remove' }]]);
  assert.deepEqual([...decisions.calls], [
    ['Urlaub', { kind: 'existing', key: 'urlaub' }],
    ['reise', { kind: 'remove' }],
  ]);
  assert.deepEqual([...decisions.credentials], [
    ['personal-api', { kind: 'existing', key: 'hr-api' }],
    ['mail-server', { kind: 'keep' }],
  ]);
  assert.deepEqual(rolesToCreate(decisions), [{ key: 'einkauf', name: 'Einkauf' }]);
  assert.deepEqual(fieldsToCreate(decisions), [{ key: 'betrag', label: 'Betrag', type: 'number' }]);
  assert.equal(isDecided(decisions), true);
});

test('only admins create roles; others must pick before importing', () => {
  const decisions = suggest(findings, catalogs, false);
  assert.deepEqual(decisions.roles.get('role:Einkauf'), { kind: 'open' });
  assert.equal(isDecided(decisions), false);
  assert.deepEqual(rolesToCreate(decisions), []);
});

test('new fields get a key no other field has', () => {
  const taken: Catalogs = { ...catalogs, fields: [...catalogs.fields, { key: 'betrag', label: 'Summe', type: 'amount' }] };
  const decisions = suggest(findings, taken, true);
  const choice = decisions.fields.get('field:Betrag');
  assert.equal(choice?.kind === 'create' && choice.field.key, 'betrag-2');
});

test('lanes and tasks get the keys the person chose', () => {
  assert.equal(roleKeyOf(undefined, 'antragsteller'), 'antragsteller');
  assert.equal(roleKeyOf({ kind: 'existing', key: 'hr' }), 'hr');
  assert.equal(roleKeyOf({ kind: 'none' }, 'antragsteller'), undefined);
  const field = { ref: 'field:Betrag', label: 'Betrag', type: 'number' as const };
  assert.equal(fieldKeyOf(undefined, { ...field, key: 'betrag' }), 'betrag');
  assert.equal(fieldKeyOf({ kind: 'existing', key: 'summe' }, field), 'summe');
});

test('types come from XML Schema unless flowy says more', () => {
  assert.equal(fieldType('xsd:decimal', null), 'number');
  assert.equal(fieldType('xs:dateTime', null), 'date');
  assert.equal(fieldType('xsd:boolean', null), 'yes-no');
  assert.equal(fieldType('xsd:decimal', 'amount'), 'amount');
  assert.equal(fieldType(null, 'nonsense'), 'text');
});

test('the flow is named after its process or the file', () => {
  assert.equal(flowName({ ...findings, name: ' Reisekosten ' }, 'x.bpmn'), 'Reisekosten');
  assert.equal(flowName(findings, 'Einkauf.BPMN'), 'Einkauf');
  assert.equal(bpmnFileName('urlaub'), 'urlaub.bpmn');
  assert.equal(bpmnFileName('urlaub', 3), 'urlaub-v3.bpmn');
});

test('files of one import share their decisions and may call each other', () => {
  const reise: FileFindings = {
    ...findings,
    name: 'Reise',
    processId: 'reise',
    roles: [{ ref: 'role:Einkauf', name: 'Einkauf' }],
    calls: ['urlaub'],
    conditions: ['nein'],
  };
  const both = combine([findings, reise]);
  assert.equal(both.processes, 2);
  assert.deepEqual(
    both.roles.map((role) => role.ref),
    ['antragsteller', 'role:personalabteilung', 'role:Einkauf'],
  );
  assert.deepEqual(both.calls, ['urlaub', 'Urlaub'], 'reise is one of the files');
  assert.deepEqual(both.conditions, ['ja', 'nein']);
});

test('archives keep their files, also deflated ones from other tools', async () => {
  const encoder = new TextEncoder();
  const zip = createZip([
    { name: 'urlaub.bpmn', data: encoder.encode('<definitions/>') },
    { name: 'reise.bpmn', data: encoder.encode('<definitions>ä</definitions>') },
  ]);
  assert.equal(looksLikeZip(zip), true);
  assert.equal(looksLikeZip(encoder.encode('<xml/>')), false);
  const entries = await readZip(zip);
  assert.deepEqual(
    entries.map((entry) => [entry.name, new TextDecoder().decode(entry.data)]),
    [
      ['urlaub.bpmn', '<definitions/>'],
      ['reise.bpmn', '<definitions>ä</definitions>'],
    ],
  );

  // The same archive with its first entry deflated, as other tools write them.
  const plain = encoder.encode('<definitions/>');
  const packed = new Uint8Array(
    await new Response(new Blob([plain]).stream().pipeThrough(new CompressionStream('deflate-raw'))).arrayBuffer(),
  );
  const deflated = createZip([{ name: 'urlaub.bpmn', data: packed }]);
  const view = new DataView(deflated.buffer);
  const central = deflated.length - 22 - 46 - 'urlaub.bpmn'.length;
  view.setUint16(8, 8, true);
  view.setUint16(central + 10, 8, true);
  const [entry] = await readZip(deflated);
  assert.equal(new TextDecoder().decode(entry?.data), '<definitions/>');
  await assert.rejects(readZip(encoder.encode('no archive')));
});

test('the archive of all flows is named after the day', () => {
  assert.equal(allFlowsFileName(new Date(2026, 11, 7)), 'flowy-flows-2026-12-07.zip');
});
