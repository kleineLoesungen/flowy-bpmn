/**
 * Arranges a process from left to right while every element stays in its lane
 * and the lanes keep their order (issue #33). Pure: no bpmn-js, no DOM.
 *
 * 1. Back edges (loops) are found by a depth-first search from the start
 *    events; they do not count for the columns.
 * 2. Columns follow the longest path from a start. Edges that skip columns get
 *    waypoints ("dummies") so that nothing is drawn across an element.
 * 3. Inside a lane, elements of one column are stacked and pulled towards their
 *    neighbours in the same lane, so a split and its join line up and the
 *    branches spread evenly above and below.
 * 4. Lanes grow to fit; back edges run below the content of the lower lane.
 */

export type NodeKind = 'event' | 'task' | 'gateway' | 'other';

export interface LayoutNode {
  id: string;
  kind: NodeKind;
  width: number;
  height: number;
  /** Index of the lane, top to bottom; 0 without lanes. */
  lane: number;
  /** Height of the external label (below events, above gateways); 0 if none. */
  labelHeight: number;
  /** Current centre; used to keep the user's order where nothing else decides. */
  x: number;
  y: number;
}

export interface LayoutEdge {
  id: string;
  source: string;
  target: string;
}

export interface Point {
  x: number;
  y: number;
}

export interface Bounds extends Point {
  width: number;
  height: number;
}

export interface LayoutResult {
  /** New bounds (top left, size) per node. */
  nodes: Map<string, Bounds>;
  /** New waypoints per edge. */
  edges: Map<string, Point[]>;
  /** Top and height of every lane, top to bottom, starting at `origin.y`. */
  lanes: { y: number; height: number }[];
  /** Width of the content from `origin.x`, including the right margin. */
  width: number;
}

/** Standard sizes, the same as bpmn-js uses for new elements. */
export const SIZES: Record<Exclude<NodeKind, 'other'>, { width: number; height: number }> = {
  event: { width: 36, height: 36 },
  task: { width: 100, height: 80 },
  gateway: { width: 50, height: 50 },
};

/** Distance between the centres of two columns. */
const COLUMN = 160;
/** From the lane's left edge to the centre of the first column. */
const MARGIN = 80;
/** Free space between two elements stacked in one column. */
const GAP = 40;
/** Free space between an element and a passing edge. */
const EDGE_GAP = 30;
/** Space between the content and the lane border. */
const PADDING = 30;
const MIN_LANE_HEIGHT = 140;
/** Space below the content before the first back edge, and between back edges. */
const CHANNEL_OFFSET = 25;
const CHANNEL_STEP = 15;
/** Distance of an event's label below it, and of a gateway's label above it. */
const LABEL_OFFSET = 10;
export const GATEWAY_LABEL_OFFSET = 2;
const SWEEPS = 6;

/** A node or a waypoint of a long edge in one column of one lane. */
interface Item {
  id: string;
  lane: number;
  column: number;
  /** Extent above and below the centre. */
  above: number;
  below: number;
  y: number;
  /** Original y, for ties. */
  y0: number;
  neighbours: Item[];
}

/** Arranges `nodes` in `laneCount` lanes; coordinates start at `origin` (left top of the first lane). */
export function layout(
  nodes: LayoutNode[],
  edges: LayoutEdge[],
  laneCount: number,
  origin: Point,
): LayoutResult {
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const usable = edges.filter((edge) => byId.has(edge.source) && byId.has(edge.target));
  const back = backEdges(nodes, usable);
  const forward = usable.filter((edge) => !back.has(edge.id));
  const columns = columnsOf(nodes, forward);

  // Items: every node, plus one per column an edge skips (in the source's lane).
  const items = new Map<string, Item>();
  for (const node of nodes) {
    items.set(node.id, {
      id: node.id,
      lane: node.lane,
      column: columns.get(node.id) ?? 0,
      above: node.height / 2 + (node.kind === 'gateway' && node.labelHeight > 0 ? GATEWAY_LABEL_OFFSET + node.labelHeight : 0),
      below: node.height / 2 + (node.kind !== 'gateway' && node.labelHeight > 0 ? LABEL_OFFSET + node.labelHeight : 0),
      y: 0,
      y0: node.y,
      neighbours: [],
    });
  }
  const chains = new Map<string, Item[]>();
  for (const edge of forward) {
    const source = items.get(edge.source);
    const target = items.get(edge.target);
    if (!source || !target) {
      continue;
    }
    const chain = [source];
    for (let column = source.column + 1; column < target.column; column += 1) {
      const dummy: Item = {
        id: `${edge.id}#${column}`,
        lane: source.lane,
        column,
        above: 0,
        below: 0,
        y: 0,
        y0: source.y0 + ((target.y0 - source.y0) * (column - source.column)) / (target.column - source.column),
        neighbours: [],
      };
      items.set(dummy.id, dummy);
      chain.push(dummy);
    }
    chain.push(target);
    chains.set(edge.id, chain);
    for (const [index, right] of chain.entries()) {
      const left = chain[index - 1];
      if (left && left.lane === right.lane) {
        left.neighbours.push(right);
        right.neighbours.push(left);
      }
    }
  }

  placeInLanes([...items.values()]);

  // Lanes: height for the content and the back edges that run below it.
  const channelsPerLane = new Map<number, LayoutEdge[]>();
  const backList = usable
    .filter((edge) => back.has(edge.id))
    .sort((a, b) => span(a) - span(b) || a.id.localeCompare(b.id));
  function span(edge: LayoutEdge): number {
    return Math.abs((columns.get(edge.source) ?? 0) - (columns.get(edge.target) ?? 0));
  }
  for (const edge of backList) {
    const lane = Math.max(byId.get(edge.source)?.lane ?? 0, byId.get(edge.target)?.lane ?? 0);
    channelsPerLane.set(lane, [...(channelsPerLane.get(lane) ?? []), edge]);
  }
  const lanes: { y: number; height: number }[] = [];
  const laneShift: number[] = [];
  const channelY = new Map<string, number>();
  let top = origin.y;
  for (let lane = 0; lane < Math.max(laneCount, 1); lane += 1) {
    const inLane = [...items.values()].filter((item) => item.lane === lane);
    const contentTop = Math.min(0, ...inLane.map((item) => item.y - item.above));
    const contentBottom = Math.max(0, ...inLane.map((item) => item.y + item.below));
    const content = contentBottom - contentTop;
    const channels = channelsPerLane.get(lane) ?? [];
    // The last back edge keeps 10 px to the lane border.
    const reserve =
      channels.length > 0 ? Math.max(0, CHANNEL_OFFSET + (channels.length - 1) * CHANNEL_STEP + 10 - PADDING) : 0;
    const height = Math.max(MIN_LANE_HEIGHT, content + 2 * PADDING + reserve);
    // Content centred in the part above the back edges.
    const shift = top + (height - reserve - content) / 2 - contentTop;
    laneShift.push(shift);
    channels.forEach((edge, index) => {
      channelY.set(edge.id, shift + contentBottom + CHANNEL_OFFSET + index * CHANNEL_STEP);
    });
    lanes.push({ y: top, height });
    top += height;
  }

  const centre = (item: Item): Point => ({
    x: origin.x + MARGIN + item.column * COLUMN,
    y: (laneShift[item.lane] ?? origin.y) + item.y,
  });

  const result = new Map<string, Bounds>();
  for (const node of nodes) {
    const item = items.get(node.id);
    if (item) {
      const mid = centre(item);
      result.set(node.id, { x: mid.x - node.width / 2, y: mid.y - node.height / 2, width: node.width, height: node.height });
    }
  }

  const routes = new Map<string, Point[]>();
  for (const edge of usable) {
    const source = byId.get(edge.source);
    const target = byId.get(edge.target);
    const from = result.get(edge.source);
    const to = result.get(edge.target);
    if (!source || !target || !from || !to) {
      continue;
    }
    const chain = chains.get(edge.id);
    routes.set(
      edge.id,
      chain
        ? routeForward(source, from, chain.slice(1, -1).map(centre), target, to)
        : routeBack(edge, channelY.get(edge.id) ?? to.y + to.height + CHANNEL_OFFSET),
    );
  }

  /** True if a vertical line at `x` from `y1` to `y2` would cross another node or its label. */
  function blocked(x: number, y1: number, y2: number, except: string): boolean {
    const [low, high] = y1 < y2 ? [y1, y2] : [y2, y1];
    return nodes.some((node) => {
      const bounds = result.get(node.id);
      const item = items.get(node.id);
      if (!bounds || !item || node.id === except) {
        return false;
      }
      const middle = bounds.y + bounds.height / 2;
      return x >= bounds.x && x <= bounds.x + bounds.width && middle - item.above < high && middle + item.below > low;
    });
  }

  /**
   * Loops always run below: down from the source, left in the channel, up into
   * the target. Where the straight way down or up would cross another element,
   * the edge steps aside into the gap between two columns first.
   */
  function routeBack(edge: LayoutEdge, channel: number): Point[] {
    const from = result.get(edge.source) as Bounds;
    const to = result.get(edge.target) as Bounds;
    const self = edge.source === edge.target;
    const fromX = self ? from.x + (from.width * 3) / 4 : from.x + from.width / 2;
    const toX = self ? to.x + to.width / 4 : to.x + to.width / 2;
    const fromBottom = from.y + from.height;
    const toBottom = to.y + to.height;
    const y = Math.max(channel, fromBottom + CHANNEL_STEP, toBottom + CHANNEL_STEP);
    const clear = (id: string, bounds: Bounds) => bounds.y + bounds.height / 2 + (items.get(id)?.below ?? bounds.height / 2) + 15;
    const points: Point[] = [{ x: fromX, y: fromBottom }];
    if (blocked(fromX, fromBottom, y, edge.source)) {
      const aside = fromX - COLUMN / 2;
      const below = clear(edge.source, from);
      points.push({ x: fromX, y: below }, { x: aside, y: below }, { x: aside, y });
    } else {
      points.push({ x: fromX, y });
    }
    if (blocked(toX, toBottom, y, edge.target)) {
      const aside = toX + COLUMN / 2;
      const below = clear(edge.target, to);
      points.push({ x: aside, y }, { x: aside, y: below }, { x: toX, y: below });
    } else {
      points.push({ x: toX, y });
    }
    points.push({ x: toX, y: toBottom });
    return withoutRedundant(points);
  }

  const lastColumn = Math.max(0, ...columns.values());
  return { nodes: result, edges: routes, lanes, width: 2 * MARGIN + lastColumn * COLUMN };
}

/** Edges that close a loop, found by a depth-first search from the starts. */
function backEdges(nodes: LayoutNode[], edges: LayoutEdge[]): Set<string> {
  const outgoing = new Map<string, LayoutEdge[]>();
  const hasIncoming = new Set<string>();
  for (const edge of edges) {
    outgoing.set(edge.source, [...(outgoing.get(edge.source) ?? []), edge]);
    if (edge.source !== edge.target) {
      hasIncoming.add(edge.target);
    }
  }
  const byPosition = (a: LayoutNode, b: LayoutNode) => a.x - b.x || a.y - b.y;
  const roots = [
    ...nodes.filter((node) => !hasIncoming.has(node.id)).sort(byPosition),
    ...[...nodes].sort(byPosition),
  ];
  const state = new Map<string, 'open' | 'done'>();
  const back = new Set<string>();
  for (const root of roots) {
    if (state.has(root.id)) {
      continue;
    }
    // Iterative, so long processes do not overflow the stack.
    const stack: { id: string; next: number }[] = [{ id: root.id, next: 0 }];
    state.set(root.id, 'open');
    for (let frame = stack.at(-1); frame; frame = stack.at(-1)) {
      const edge = outgoing.get(frame.id)?.[frame.next];
      if (!edge) {
        state.set(frame.id, 'done');
        stack.pop();
        continue;
      }
      frame.next += 1;
      const seen = state.get(edge.target);
      if (seen === 'open') {
        back.add(edge.id);
      } else if (seen === undefined) {
        state.set(edge.target, 'open');
        stack.push({ id: edge.target, next: 0 });
      }
    }
  }
  return back;
}

/** Column of every node: the longest path from a node without predecessors. */
function columnsOf(nodes: LayoutNode[], forward: LayoutEdge[]): Map<string, number> {
  const incoming = new Map(nodes.map((node) => [node.id, 0]));
  const outgoing = new Map<string, string[]>();
  for (const edge of forward) {
    incoming.set(edge.target, (incoming.get(edge.target) ?? 0) + 1);
    outgoing.set(edge.source, [...(outgoing.get(edge.source) ?? []), edge.target]);
  }
  const columns = new Map(nodes.map((node) => [node.id, 0]));
  const queue = nodes.filter((node) => incoming.get(node.id) === 0).map((node) => node.id);
  while (queue.length > 0) {
    const id = queue.shift() as string;
    for (const target of outgoing.get(id) ?? []) {
      columns.set(target, Math.max(columns.get(target) ?? 0, (columns.get(id) ?? 0) + 1));
      const left = (incoming.get(target) ?? 0) - 1;
      incoming.set(target, left);
      if (left === 0) {
        queue.push(target);
      }
    }
  }
  return columns;
}

/**
 * Vertical positions inside each lane (relative to the lane's centre line):
 * cells of one lane and column keep a minimum distance, and every item is
 * pulled towards the mean of its neighbours in the same lane.
 */
function placeInLanes(items: Item[]): void {
  const cells = new Map<string, Item[]>();
  for (const item of items) {
    const key = `${item.lane}:${item.column}`;
    cells.set(key, [...(cells.get(key) ?? []), item]);
  }
  const lastColumn = Math.max(0, ...items.map((item) => item.column));
  const lanes = [...new Set(items.map((item) => item.lane))];
  const placed = new Set<Item>();
  const mean = (values: number[]): number => values.reduce((sum, value) => sum + value, 0) / values.length;

  const sweep = (order: number[], wanted: (item: Item) => number) => {
    for (const column of order) {
      for (const lane of lanes) {
        const cell = cells.get(`${lane}:${column}`);
        if (!cell) {
          continue;
        }
        const desired = new Map(cell.map((item) => [item, wanted(item)]));
        cell.sort((a, b) => (desired.get(a) ?? 0) - (desired.get(b) ?? 0) || a.y - b.y || a.y0 - b.y0);
        stack(cell, cell.map((item) => desired.get(item) ?? 0));
        cell.forEach((item) => placed.add(item));
      }
    }
  };

  const left = [...Array(lastColumn + 1).keys()];
  const right = [...left].reverse();
  // First from the left, only towards items already placed.
  sweep(left, (item) => {
    const known = item.neighbours.filter((other) => placed.has(other) && other.column < item.column);
    return known.length > 0 ? mean(known.map((other) => other.y)) : 0;
  });
  // Then both ways, towards all neighbours in the lane.
  const all = (item: Item) => (item.neighbours.length > 0 ? mean(item.neighbours.map((other) => other.y)) : item.y);
  for (let round = 0; round < SWEEPS; round += 1) {
    sweep(round % 2 === 0 ? right : left, all);
  }
  // Round to whole pixels so that straight lines stay straight.
  for (const item of items) {
    item.y = Math.round(item.y);
  }
}

/**
 * Puts the items of one cell (already sorted) as close to their wanted
 * positions as the minimum distances allow: isotonic regression on the
 * positions minus the cumulative distances (pool adjacent violators).
 */
function stack(cell: Item[], wanted: number[]): void {
  const offsets: number[] = [];
  let offset = 0;
  cell.forEach((item, index) => {
    const previous = cell[index - 1];
    if (previous) {
      const gap = previous.above + previous.below === 0 || item.above + item.below === 0 ? EDGE_GAP : GAP;
      offset += previous.below + gap + item.above;
    }
    offsets.push(offset);
  });
  const blocks: { sum: number; count: number }[] = [];
  wanted.forEach((value, index) => {
    blocks.push({ sum: value - (offsets[index] ?? 0), count: 1 });
    for (let last = blocks.at(-1), before = blocks.at(-2); last && before; last = blocks.at(-1), before = blocks.at(-2)) {
      if (before.sum / before.count <= last.sum / last.count) {
        break;
      }
      blocks.pop();
      before.sum += last.sum;
      before.count += last.count;
    }
  });
  const levels = blocks.flatMap((block) => Array<number>(block.count).fill(block.sum / block.count));
  cell.forEach((item, index) => {
    item.y = (levels[index] ?? 0) + (offsets[index] ?? 0);
  });
}

/** Right angles from source to target through the waypoints of skipped columns. */
function routeForward(source: LayoutNode, from: Bounds, via: Point[], target: LayoutNode, to: Bounds): Point[] {
  const start = mid(from);
  const end = mid(to);
  const first = via[0] ?? end;
  const points: Point[] = [];
  let previous = start;
  if (source.kind === 'gateway' && first.y !== start.y) {
    // A branch leaves the gateway at its top or bottom corner.
    points.push({ x: start.x, y: first.y < start.y ? from.y : from.y + from.height }, { x: start.x, y: first.y });
    previous = { x: start.x, y: first.y };
  } else {
    points.push({ x: from.x + from.width, y: start.y });
  }
  for (const point of via) {
    if (point.y !== previous.y) {
      const bend = (previous.x + point.x) / 2;
      points.push({ x: bend, y: previous.y }, { x: bend, y: point.y });
    }
    previous = point;
  }
  if (target.kind === 'gateway' && previous.y !== end.y) {
    // A branch joins the gateway at its top or bottom corner.
    points.push({ x: end.x, y: previous.y }, { x: end.x, y: previous.y < end.y ? to.y : to.y + to.height });
  } else {
    if (previous.y !== end.y) {
      const bend = previous === start ? from.x + from.width + (to.x - from.x - from.width) / 2 : (previous.x + end.x) / 2;
      points.push({ x: bend, y: previous.y }, { x: bend, y: end.y });
    }
    points.push({ x: to.x, y: end.y });
  }
  return withoutRedundant(points);
}

function mid(bounds: Bounds): Point {
  return { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 };
}

/** Drops points that lie on a straight line between their neighbours. */
function withoutRedundant(points: Point[]): Point[] {
  const rounded = points.map((point) => ({ x: Math.round(point.x), y: Math.round(point.y) }));
  return rounded.filter((point, index) => {
    const before = rounded[index - 1];
    const after = rounded[index + 1];
    if (!before || !after) {
      return true;
    }
    const same = (a: Point, b: Point) => a.x === b.x && a.y === b.y;
    if (same(point, before)) {
      return false;
    }
    return !((before.x === point.x && point.x === after.x) || (before.y === point.y && point.y === after.y));
  });
}
