import assert from 'node:assert/strict';
import { test } from 'node:test';

import { missingStartRole, viewFromQuery } from '../src/features/processes/start-link';

const ID = '0a4e3d1c-61f6-4c2b-9c55-0f4b5d1a2e33';

test('a link with a flow opens it, with its start form if asked', () => {
  assert.equal(viewFromQuery(`?flow=${ID}`), `processes?id=${ID}`);
  assert.equal(viewFromQuery(`?flow=${ID}&start=1`), `processes?id=${ID}&start=1`);
  assert.equal(viewFromQuery(`?start=1&flow=${ID.toUpperCase()}`), `processes?id=${ID.toUpperCase()}&start=1`);
});

test('anything else is no flow link', () => {
  for (const search of ['', '?start=1', '?flow=', '?flow=abc', `?flow=${ID}x`, `?flow=../${ID}`, '?flow=%3Cscript%3E']) {
    assert.equal(viewFromQuery(search), null, search);
  }
});

test('only members of the start role may start', () => {
  assert.equal(missingStartRole('staff', ['everyone', 'staff']), null);
  assert.equal(missingStartRole('everyone', ['everyone']), null);
  assert.equal(missingStartRole('staff', ['everyone', 'team-leads']), 'staff');
  // Unknown, as without a version: the engine decides.
  assert.equal(missingStartRole(undefined, ['everyone']), null);
});
