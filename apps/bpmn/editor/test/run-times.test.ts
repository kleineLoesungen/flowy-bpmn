import assert from 'node:assert/strict';
import { test } from 'node:test';

import type { RunTimes } from '../src/api/store';
import { flowAverageText, taskAverageLine } from '../src/features/processes/run-times';
import { useLanguage } from '../src/messages';

const runTimes: RunTimes = {
  instances: { days: 3.5, count: 12 },
  tasks: { Review: { days: 1, count: 1 }, Book: { days: 0, count: 3 } },
};

test('averages read in working days with how many they come from', () => {
  assert.equal(flowAverageText(runTimes), 'im Schnitt 3,5 Arbeitstage (aus 12 Vorgängen)');
  assert.equal(flowAverageText({ instances: { days: 1, count: 1 }, tasks: {} }), 'im Schnitt 1 Arbeitstag (aus 1 Vorgang)');
  assert.equal(taskAverageLine(runTimes, 'Review'), 'Im Schnitt 1 Arbeitstag, aus 1 Durchlauf.');
  assert.equal(taskAverageLine(runTimes, 'Book'), 'Im Schnitt 0 Arbeitstage, aus 3 Durchläufen.');
});

test('nothing is said before anything is done', () => {
  assert.equal(flowAverageText(undefined), undefined);
  assert.equal(flowAverageText({ tasks: {} }), undefined);
  assert.equal(taskAverageLine(runTimes, 'Unknown'), undefined);
  assert.equal(taskAverageLine(undefined, 'Review'), undefined);
});

test('in English with a decimal point', () => {
  useLanguage('en');
  try {
    assert.equal(flowAverageText(runTimes), 'on average 3.5 working days (from 12 cases)');
    assert.equal(taskAverageLine(runTimes, 'Book'), 'On average 0 working days, from 3 passes.');
  } finally {
    useLanguage('de');
  }
});
