import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { Role } from '../src/api/directory';
import { bpmnFileName } from '../src/features/import/download';
import {
  type Catalogs,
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
};

const findings: FileFindings = {
  name: '',
  processes: 1,
  roles: [
    { ref: 'antragsteller', key: 'antragsteller', name: 'Staff' },
    { ref: 'Resource_1', name: 'personalabteilung' },
    { ref: 'lane:Lane_2', name: 'Einkauf' },
  ],
  fields: [
    { ref: 'beginn', key: 'beginn', label: 'Beginn', type: 'date' },
    { ref: 'DataObject_1', label: 'erster urlaubstag', type: 'text' },
    { ref: 'DataObject_2', label: 'Betrag', type: 'number' },
  ],
  elements: ['antrag-stellen', 'pruefen'],
  calls: ['urlaub', 'Urlaub', 'reise'],
  conditions: ['ja'],
  unsupported: [],
};

test('known keys go in unchanged, the rest by name or anew', () => {
  const decisions = suggest(findings, catalogs, true);
  assert.equal(decisions.roles.has('antragsteller'), false);
  assert.deepEqual(decisions.roles.get('Resource_1'), { kind: 'existing', key: 'hr' });
  assert.deepEqual(decisions.roles.get('lane:Lane_2'), { kind: 'create', key: 'einkauf', name: 'Einkauf' });
  assert.equal(decisions.fields.has('beginn'), false);
  assert.deepEqual(decisions.fields.get('DataObject_1'), { kind: 'existing', key: 'beginn' });
  assert.deepEqual(decisions.fields.get('DataObject_2'), {
    kind: 'create',
    field: { key: 'betrag', label: 'Betrag', type: 'number' },
  });
  assert.deepEqual([...decisions.elements], [['pruefen', { kind: 'remove' }]]);
  assert.deepEqual([...decisions.calls], [
    ['Urlaub', { kind: 'existing', key: 'urlaub' }],
    ['reise', { kind: 'remove' }],
  ]);
  assert.deepEqual(rolesToCreate(decisions), [{ key: 'einkauf', name: 'Einkauf' }]);
  assert.deepEqual(fieldsToCreate(decisions), [{ key: 'betrag', label: 'Betrag', type: 'number' }]);
  assert.equal(isDecided(decisions), true);
});

test('only admins create roles; others must pick before importing', () => {
  const decisions = suggest(findings, catalogs, false);
  assert.deepEqual(decisions.roles.get('lane:Lane_2'), { kind: 'open' });
  assert.equal(isDecided(decisions), false);
  assert.deepEqual(rolesToCreate(decisions), []);
});

test('new fields get a key no other field has', () => {
  const taken: Catalogs = { ...catalogs, fields: [...catalogs.fields, { key: 'betrag', label: 'Summe', type: 'amount' }] };
  const decisions = suggest(findings, taken, true);
  const choice = decisions.fields.get('DataObject_2');
  assert.equal(choice?.kind === 'create' && choice.field.key, 'betrag-2');
});

test('lanes and tasks get the keys the person chose', () => {
  assert.equal(roleKeyOf(undefined, 'antragsteller'), 'antragsteller');
  assert.equal(roleKeyOf({ kind: 'existing', key: 'hr' }), 'hr');
  assert.equal(roleKeyOf({ kind: 'none' }, 'antragsteller'), undefined);
  const field = { ref: 'DataObject_2', label: 'Betrag', type: 'number' as const };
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
