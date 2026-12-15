import assert from 'node:assert/strict';
import { test } from 'node:test';

import { longestWay } from '../src/features/diagram/longest-way';

/** A graph from "a>b c" lines: a leads to b and c. */
function graph(lines: string[], days: Record<string, number>) {
  const edges = new Map(lines.map((line) => {
    const [from = '', to = ''] = line.split('>');
    return [from, to.split(' ').filter(Boolean)];
  }));
  return [(id: string) => edges.get(id) ?? [], (id: string) => days[id] ?? 0] as const;
}

test('the days of a straight way add up', () => {
  const [next, days] = graph(['start>a', 'a>b', 'b>end'], { a: 2, b: 3 });
  assert.equal(longestWay(['start'], next, days), 5);
});

test('after a choice the longer branch counts', () => {
  const [next, days] = graph(['start>choice', 'choice>short long', 'short>end', 'long>end'], { short: 1, long: 4 });
  assert.equal(longestWay(['start'], next, days), 4);
});

test('a way back is walked once', () => {
  const [next, days] = graph(['start>ask', 'ask>check', 'check>ask end'], { ask: 2, check: 1 });
  assert.equal(longestWay(['start'], next, days), 3);
});

test('nodes without days count as none, and no start means no way', () => {
  const [next, days] = graph(['start>a', 'a>end'], {});
  assert.equal(longestWay(['start'], next, days), 0);
  assert.equal(longestWay([], next, days), 0);
});
