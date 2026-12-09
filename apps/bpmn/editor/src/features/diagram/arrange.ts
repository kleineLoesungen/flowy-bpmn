import { getDi, is } from 'bpmn-js/lib/util/ModelUtil';
import { getFlowLabelPosition, isLabel } from 'bpmn-js/lib/util/LabelUtil';

import { GATEWAY_LABEL_OFFSET, layout, SIZES, type Bounds, type LayoutNode, type NodeKind, type Point } from './layout';

/**
 * "Anordnen" (issue #33): applies `layout()` to the draft as one command, so a
 * single undo restores the previous diagram. The command sets positions only;
 * it bypasses the modeling behaviours on purpose, which would otherwise move
 * elements into other lanes while they pass over them.
 */

/** The part of a diagram-js element used here (bpmn-js ships loose types). */
interface Element {
  id: string;
  type: string;
  x: number;
  y: number;
  width: number;
  height: number;
  waypoints?: Point[];
  label?: Element;
  labels?: Element[];
  source?: Element;
  target?: Element;
  businessObject: ModdleObject;
}

interface ModdleObject {
  $type: string;
  flowNodeRef?: ModdleObject[];
  childLaneSet?: { lanes?: ModdleObject[] };
  label?: ModdleObject;
  bounds?: ModdleObject;
  set(name: string, value: unknown): void;
  [key: string]: unknown;
}

interface BpmnFactory {
  createDiBounds(): ModdleObject;
  createDiLabel(): ModdleObject;
  createDiWaypoints(points: Point[]): ModdleObject[];
}

interface ElementRegistry {
  getAll(): Element[];
}

interface CommandStack {
  registerHandler(command: string, handler: unknown): void;
  execute(command: string, context: unknown): void;
}

/** Where an element is, before or after the command. */
type Geometry = { bounds: Bounds } | { waypoints: Point[] };

interface Change {
  element: Element;
  before: Geometry;
  after: Geometry;
}

const COMMAND = 'flowy.arrange';
/** Width of the name strip of a pool or lane (bpmn-js). */
const HEADER = 30;
/** Distance of a label below its element. */
const LABEL_OFFSET = 10;

class ArrangeHandler {
  static $inject = ['bpmnFactory'];

  constructor(private readonly bpmnFactory: BpmnFactory) {}

  execute(context: { changes: Change[] }): Element[] {
    return context.changes.map((change) => this.apply(change.element, change.after));
  }

  revert(context: { changes: Change[] }): Element[] {
    return context.changes.map((change) => this.apply(change.element, change.before));
  }

  /** Sets the element and its DI to `geometry` (what BpmnUpdater does for moves). */
  private apply(element: Element, geometry: Geometry): Element {
    const di = getDi(element as never) as unknown as ModdleObject;
    if ('waypoints' in geometry) {
      element.waypoints = geometry.waypoints.map((point) => ({ ...point }));
      di.set('waypoint', this.bpmnFactory.createDiWaypoints(element.waypoints));
      return element;
    }
    Object.assign(element, geometry.bounds);
    let target = di;
    if (isLabel(element as never)) {
      if (!di.label) {
        di.label = this.bpmnFactory.createDiLabel();
      }
      target = di.label;
    }
    if (!target.bounds) {
      target.set('bounds', this.bpmnFactory.createDiBounds());
    }
    Object.assign(target.bounds as object, geometry.bounds);
    return element;
  }
}

/** The service behind the "Anordnen" button. */
export class Arranger {
  static $inject = ['elementRegistry', 'commandStack'];

  constructor(
    private readonly registry: ElementRegistry,
    private readonly commandStack: CommandStack,
  ) {
    commandStack.registerHandler(COMMAND, ArrangeHandler);
  }

  /** Arranges the diagram; false if it has more than one pool (not supported). */
  arrange(): boolean {
    const all = this.registry.getAll().filter((element) => !isLabel(element as never));
    const participants = all.filter((element) => is(element, 'bpmn:Participant'));
    if (participants.length > 1) {
      return false;
    }
    const participant = participants.at(0);
    const lanes = all.filter((element) => is(element, 'bpmn:Lane'));
    const leaves = lanes
      .filter((lane) => (lane.businessObject.childLaneSet?.lanes ?? []).length === 0)
      .sort((a, b) => a.y - b.y);
    const shapes = all.filter((element) => is(element, 'bpmn:FlowNode'));
    if (shapes.length === 0) {
      return true;
    }
    const flows = all.filter((element) => is(element, 'bpmn:SequenceFlow') && element.source && element.target);

    const nodes = shapes.map((shape) => toNode(shape, laneIndex(shape, leaves)));
    const origin = participant
      ? { x: Math.max(participant.x + HEADER, ...leaves.map((lane) => lane.x)), y: participant.y }
      : {
          x: Math.min(...shapes.map((shape) => shape.x)) - 62,
          y: Math.min(...shapes.map((shape) => shape.y)) - 50,
        };
    const result = layout(
      nodes,
      flows.map((flow) => ({ id: flow.id, source: flow.source?.id ?? '', target: flow.target?.id ?? '' })),
      leaves.length,
      origin,
    );

    const changes: Change[] = [];
    const move = (element: Element, bounds: Bounds) =>
      changes.push({ element, before: { bounds: boundsOf(element) }, after: { bounds } });
    const route = (element: Element, waypoints: Point[]) =>
      changes.push({
        element,
        before: { waypoints: (element.waypoints ?? []).map(({ x, y }) => ({ x, y })) },
        after: { waypoints },
      });

    const moved = new Map<string, Point>();
    for (const shape of shapes) {
      const bounds = result.nodes.get(shape.id);
      if (!bounds) {
        continue;
      }
      moved.set(shape.id, { x: centre(bounds).x - centre(shape).x, y: centre(bounds).y - centre(shape).y });
      move(shape, bounds);
      for (const label of labelsOf(shape)) {
        // Gateways: above and to the left, where no branch leaves or arrives.
        move(
          label,
          is(shape, 'bpmn:Gateway')
            ? {
                ...boundsOf(label),
                x: Math.round(centre(bounds).x - 8 - label.width),
                y: Math.round(bounds.y - GATEWAY_LABEL_OFFSET - label.height),
              }
            : around({ x: centre(bounds).x, y: bounds.y + bounds.height + LABEL_OFFSET }, label),
        );
      }
    }
    for (const flow of flows) {
      const waypoints = result.edges.get(flow.id);
      if (!waypoints) {
        continue;
      }
      route(flow, waypoints);
      for (const label of labelsOf(flow)) {
        move(label, is(flow.source as Element, 'bpmn:Gateway') ? branchLabel(waypoints, label) : around(getFlowLabelPosition(waypoints), label));
      }
    }

    // Notes move with the element they belong to.
    for (const association of all.filter((element) => is(element, 'bpmn:Association'))) {
      const [note, owner] = is(association.source as Element, 'bpmn:TextAnnotation')
        ? [association.source, association.target]
        : [association.target, association.source];
      const delta = owner && moved.get(owner.id);
      if (!note || !delta || !is(note, 'bpmn:TextAnnotation') || changes.some((change) => change.element === note)) {
        continue;
      }
      move(note, { ...boundsOf(note), x: note.x + delta.x, y: note.y + delta.y });
      route(
        association,
        (association.waypoints ?? []).map((point) => ({ x: point.x + delta.x, y: point.y + delta.y })),
      );
    }

    if (participant) {
      const height = result.lanes.reduce((sum, lane) => sum + lane.height, 0);
      const right = origin.x + result.width;
      move(participant, { x: participant.x, y: participant.y, width: right - participant.x, height });
      const leafBounds = new Map(leaves.map((lane, index) => [lane.businessObject, result.lanes[index]]));
      const span = (lane: ModdleObject): { y: number; height: number } | undefined => {
        const own = leafBounds.get(lane);
        if (own) {
          return own;
        }
        const parts = (lane.childLaneSet?.lanes ?? []).map(span).filter((part) => part !== undefined);
        if (parts.length === 0) {
          return undefined;
        }
        const top = Math.min(...parts.map((part) => part.y));
        return { y: top, height: Math.max(...parts.map((part) => part.y + part.height)) - top };
      };
      for (const lane of lanes) {
        const vertical = span(lane.businessObject);
        if (vertical) {
          move(lane, { x: lane.x, y: vertical.y, width: right - lane.x, height: vertical.height });
        }
      }
    }

    this.commandStack.execute(COMMAND, { changes });
    return true;
  }
}

/** bpmn-js module; pass it in `additionalModules` of the modeler. */
export const arrangeModule = {
  __init__: ['flowyArranger'],
  flowyArranger: ['type', Arranger],
};

function kindOf(element: Element): NodeKind {
  if (is(element, 'bpmn:Event')) {
    return 'event';
  }
  if (is(element, 'bpmn:Gateway')) {
    return 'gateway';
  }
  return is(element, 'bpmn:Task') ? 'task' : 'other';
}

function toNode(shape: Element, lane: number): LayoutNode {
  const kind = kindOf(shape);
  const size = kind === 'other' ? { width: shape.width, height: shape.height } : SIZES[kind];
  const label = labelsOf(shape).at(0);
  return { id: shape.id, kind, ...size, lane, labelHeight: label?.height ?? 0, ...centre(shape) };
}

/** Index of the leaf lane the node belongs to; by position if no lane lists it. */
function laneIndex(shape: Element, leaves: Element[]): number {
  const listed = leaves.findIndex((lane) => (lane.businessObject.flowNodeRef ?? []).includes(shape.businessObject));
  if (listed >= 0) {
    return listed;
  }
  const y = centre(shape).y;
  const inside = leaves.findIndex((lane) => y >= lane.y && y < lane.y + lane.height);
  return Math.max(inside, 0);
}

function labelsOf(element: Element): Element[] {
  return element.labels ?? (element.label ? [element.label] : []);
}

function boundsOf(element: Element): Bounds {
  return { x: element.x, y: element.y, width: element.width, height: element.height };
}

function centre(bounds: Bounds): Point {
  return { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 };
}

/**
 * A branch label ("ja", "nein") sits above the start of the branch's first
 * horizontal run, so branches that share a corner of the gateway get their
 * labels at different heights.
 */
function branchLabel(waypoints: Point[], label: Element): Bounds {
  const start = waypoints.findIndex((point, index) => {
    const next = waypoints[index + 1];
    return next !== undefined && next.y === point.y && next.x > point.x;
  });
  const point = waypoints[Math.max(start, 0)] ?? { x: 0, y: 0 };
  return { ...boundsOf(label), x: Math.round(point.x + 6), y: Math.round(point.y - 4 - label.height) };
}

/** Bounds of `label` with its size, centred on `mid`. */
function around(mid: Point, label: Element): Bounds {
  return {
    x: Math.round(mid.x - label.width / 2),
    y: Math.round(mid.y - label.height / 2),
    width: label.width,
    height: label.height,
  };
}
