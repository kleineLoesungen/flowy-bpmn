/**
 * Reads a .bpmn file for the import and rewrites it as a draft of flowy
 * (issue #94, ADR 21): roles, data fields, catalog elements and called flows
 * as the person mapped them, conditions on sequence flows removed. What flowy
 * cannot run stays in and is listed; the check on deploy stays strict.
 */
import { FLOWY_NS } from '../diagram/flowy-moddle';
import { appendFlowyData, type DataEntry, type FieldInfo, flowyPrefix, fromStandard, toStandard } from '../diagram/standard-form';
import { BPMN_NS, children, descendants, isBpmn, parse, serialize } from '../diagram/xml-dom';
import {
  type FileFindings,
  type FoundField,
  type FoundRole,
  fieldKeyOf,
  fieldType,
  type ImportDecisions,
  roleKeyOf,
} from './import-plan';

const ROLE = 'Role_';
const PERFORMER = 'Performer_';
const FIELD = 'Field_';

/** What flowy runs or keeps without behaviour inside a process (`read.rs`, issue #92). */
const KNOWN_IN_PROCESS = new Set([
  'startEvent',
  'endEvent',
  'task',
  'userTask',
  'manualTask',
  'serviceTask',
  'sendTask',
  'callActivity',
  'exclusiveGateway',
  'parallelGateway',
  'sequenceFlow',
  'laneSet',
  'documentation',
  'extensionElements',
  'textAnnotation',
  'association',
  'group',
  'dataObject',
  'dataObjectReference',
  'dataStoreReference',
  'property',
]);

/** What the file holds; `undefined` if it is no BPMN file. */
export function readBpmnFile(xml: string): FileFindings | undefined {
  const document = parse(xml);
  const definitions = document?.documentElement;
  if (!definitions || !isBpmn(definitions, 'definitions')) {
    return undefined;
  }
  const processes = children(definitions, 'process');
  const process = processes[0];
  if (!process) {
    return { ...empty(), processes: 0 };
  }
  return {
    name: processName(definitions, process),
    processId: process.id,
    processes: processes.length,
    roles: rolesOf(definitions, process),
    fields: fieldsOf(definitions, process),
    elements: unique(
      descendants(process)
        .map((element) => element.getAttributeNS(FLOWY_NS, 'element')?.trim() ?? '')
        .filter((key) => key !== ''),
    ),
    calls: unique(
      descendants(process)
        .filter((element) => isBpmn(element, 'callActivity'))
        .map((call) => calledFlow(call))
        .filter((key) => key !== ''),
    ),
    credentials: unique(credentialUsers(process).map((element) => element.getAttribute('credential')?.trim() ?? '')),
    conditions: children(process, 'sequenceFlow')
      .filter((flow) => children(flow, 'conditionExpression').length > 0)
      .map((flow) => flow.getAttribute('name')?.trim() || flow.id),
    unsupported: unsupportedIn(process),
  };
}

/** The file as a draft of flowy with the person's decisions, in the standard form. */
export function rewriteForImport(xml: string, decisions: ImportDecisions, fields: ReadonlyMap<string, FieldInfo>): string {
  const original = parse(xml)?.documentElement;
  const process = original ? children(original, 'process')[0] : undefined;
  // Roles, fields and resources of a flowy file in the form the editor works with.
  const normalized = fromStandard(xml);
  const document = parse(normalized);
  const draft = document ? children(document.documentElement, 'process')[0] : undefined;
  if (!original || !process || !document || !draft) {
    return xml;
  }
  const definitions = document.documentElement;
  const found = fieldsOf(original, process);
  mapLanes(definitions, draft, decisions);
  const removed = mapData(draft, found, decisions);
  mapReferences(draft, decisions);
  for (const flow of children(draft, 'sequenceFlow')) {
    // A choice by a person instead (ADR 12).
    children(flow, 'conditionExpression').forEach((condition) => condition.remove());
  }
  removeShapes(definitions, removed);
  return toStandard(serialize(document, normalized), fields);
}

function empty(): FileFindings {
  return {
    name: '',
    processId: '',
    processes: 0,
    roles: [],
    fields: [],
    elements: [],
    calls: [],
    credentials: [],
    conditions: [],
    unsupported: [],
  };
}

function unique(values: string[]): string[] {
  return [...new Set(values)];
}

function localId(reference: string | null): string {
  const value = reference?.trim() ?? '';
  return value.slice(value.lastIndexOf(':') + 1);
}

function processName(definitions: Element, process: Element): string {
  const pool = descendants(definitions).find(
    (element) => isBpmn(element, 'participant') && localId(element.getAttribute('processRef')) === process.id,
  );
  return pool?.getAttribute('name')?.trim() || process.getAttribute('name')?.trim() || '';
}

function calledFlow(call: Element): string {
  return (call.getAttribute('calledElement') ?? call.getAttributeNS(FLOWY_NS, 'process') ?? '').trim();
}

/* ---- roles ---- */

/** The role a lane names, or nothing for a performer or a lane without name and role. */
function laneRole(lane: Element, resources: ReadonlyMap<string, string>): FoundRole | undefined {
  const laneName = lane.getAttribute('name')?.trim() ?? '';
  const flowyRole = lane.getAttributeNS(FLOWY_NS, 'role')?.trim();
  const reference = localId(lane.getAttribute('partitionElementRef'));
  if (lane.getAttributeNS(FLOWY_NS, 'performer') || reference.startsWith(PERFORMER)) {
    return undefined;
  }
  const key = flowyRole || (reference.startsWith(ROLE) ? reference.slice(ROLE.length) : '');
  if (key) {
    return { ref: key, key, name: resources.get(`${ROLE}${key}`) || laneName || key };
  }
  // By name, so files of one import that name the same role share one decision.
  const name = (reference && resources.get(reference)) || laneName || reference;
  return name ? { ref: `role:${name}`, name } : undefined;
}

function resourceNames(definitions: Element): Map<string, string> {
  return new Map(children(definitions, 'resource').map((resource) => [resource.id, resource.getAttribute('name')?.trim() ?? '']));
}

function rolesOf(definitions: Element, process: Element): FoundRole[] {
  const resources = resourceNames(definitions);
  const roles = new Map<string, FoundRole>();
  for (const lane of descendants(process).filter((element) => isBpmn(element, 'lane'))) {
    const role = laneRole(lane, resources);
    if (role && !roles.has(role.ref)) {
      roles.set(role.ref, role);
    }
  }
  return [...roles.values()];
}

/** Lanes get the chosen role as `flowy:role`; resources of other tools go. */
function mapLanes(definitions: Element, process: Element, decisions: ImportDecisions): void {
  const resources = resourceNames(definitions);
  const prefix = flowyPrefix(definitions);
  const foreign = new Set<string>();
  for (const lane of descendants(process).filter((element) => isBpmn(element, 'lane'))) {
    const role = laneRole(lane, resources);
    if (!role) {
      continue;
    }
    const reference = localId(lane.getAttribute('partitionElementRef'));
    if (reference) {
      foreign.add(reference);
      lane.removeAttribute('partitionElementRef');
    }
    lane.removeAttributeNS(FLOWY_NS, 'role');
    const key = roleKeyOf(decisions.roles.get(role.ref), role.key);
    if (key) {
      lane.setAttributeNS(FLOWY_NS, `${prefix}:role`, key);
    }
  }
  for (const resource of children(definitions, 'resource').filter((element) => foreign.has(element.id))) {
    resource.remove();
  }
  for (const owner of descendants(process).filter((element) => isBpmn(element, 'potentialOwner'))) {
    const reference = localId(children(owner, 'resourceRef')[0]?.textContent ?? '');
    if (foreign.has(reference)) {
      owner.remove();
    }
  }
}

/* ---- data fields ---- */

/** The data object an association points to, through a data object reference. */
function dataObjectOf(process: Element, id: string): Element | undefined {
  const element = descendants(process).find((candidate) => candidate.id === id && candidate.namespaceURI === BPMN_NS);
  if (element && isBpmn(element, 'dataObjectReference')) {
    const target = localId(element.getAttribute('dataObjectRef'));
    return descendants(process).find((candidate) => candidate.id === target && isBpmn(candidate, 'dataObject')) ?? element;
  }
  return element && isBpmn(element, 'dataObject') ? element : undefined;
}

interface Association {
  element: Element;
  /** The id the association names: a data object or a reference to one. */
  target: string;
  input: boolean;
  port: string;
}

function associationsOf(task: Element): Association[] {
  return [...task.children]
    .filter((child) => isBpmn(child, 'dataInputAssociation') || isBpmn(child, 'dataOutputAssociation'))
    .map((element) => {
      const input = isBpmn(element, 'dataInputAssociation');
      const source = localId(children(element, 'sourceRef')[0]?.textContent ?? '');
      const target = localId(children(element, 'targetRef')[0]?.textContent ?? '');
      return { element, input, target: input ? source : target, port: input ? target : source };
    });
}

/** Modelers often name the reference in the diagram, not the object behind it. */
function fieldLabel(process: Element, object: Element, target: string): string {
  const reference = descendants(process).find((element) => element.id === target);
  return object.getAttribute('name')?.trim() || reference?.getAttribute('name')?.trim() || '';
}

/** By label, so files of one import that name the same field share one decision. */
function foreignFieldRef(process: Element, object: Element, target: string): string {
  return `field:${fieldLabel(process, object, target) || object.id}`;
}

function fieldsOf(definitions: Element, process: Element): FoundField[] {
  const items = new Map(children(definitions, 'itemDefinition').map((item) => [item.id, item]));
  const found = new Map<string, FoundField>();
  const add = (field: FoundField) => {
    if (!found.has(field.ref)) {
      found.set(field.ref, field);
    }
  };
  for (const task of descendants(process).filter((element) => element.namespaceURI === BPMN_NS)) {
    for (const entry of descendants(task).filter((element) => element.namespaceURI === FLOWY_NS && element.localName === 'data')) {
      const key = entry.getAttribute('field')?.trim() ?? '';
      if (key) {
        add({ ref: key, key, label: key, type: 'text' });
      }
    }
    for (const association of associationsOf(task)) {
      const object = dataObjectOf(process, association.target);
      if (!object) {
        continue;
      }
      const item = items.get(localId(object.getAttribute('itemSubjectRef')));
      const type = fieldType(item?.getAttribute('structureRef') ?? null, item?.getAttributeNS(FLOWY_NS, 'type') ?? null);
      const label = fieldLabel(process, object, association.target);
      if (object.id.startsWith(FIELD)) {
        const key = object.id.slice(FIELD.length);
        add({ ref: key, key, label: label || key, type });
      } else {
        add({ ref: foreignFieldRef(process, object, association.target), label: label || object.id, type });
      }
    }
  }
  return [...found.values()];
}

/**
 * Data fields of the tasks as `flowy:data` with the chosen keys; data objects
 * of other tools, their references and associations go. Returns the ids
 * whose shapes go too.
 */
function mapData(process: Element, found: FoundField[], decisions: ImportDecisions): Set<string> {
  const keyOf = (ref: string) => {
    const field = found.find((candidate) => candidate.ref === ref);
    return field ? fieldKeyOf(decisions.fields.get(ref), field) : ref;
  };
  const removed = new Set<string>();
  for (const entry of descendants(process).filter((element) => element.namespaceURI === FLOWY_NS && element.localName === 'data')) {
    entry.setAttribute('field', keyOf(entry.getAttribute('field')?.trim() ?? ''));
  }
  for (const task of descendants(process).filter((element) => element.namespaceURI === BPMN_NS)) {
    for (const id of associationsToFlowyData(process, task, keyOf)) {
      removed.add(id);
    }
  }
  for (const object of descendants(process).filter((element) => isBpmn(element, 'dataObject') || isBpmn(element, 'dataObjectReference'))) {
    removed.add(object.id);
    object.remove();
  }
  return removed;
}

/** Turns a task's associations with data objects into `flowy:data`; returns the ids of those associations. */
function associationsToFlowyData(process: Element, task: Element, keyOf: (ref: string) => string): string[] {
  const optional = new Set(
    descendants(task)
      .filter((element) => isBpmn(element, 'optionalOutputRefs'))
      .map((reference) => reference.textContent?.trim() ?? ''),
  );
  const data: DataEntry[] = [];
  const removed: string[] = [];
  for (const association of associationsOf(task)) {
    const object = dataObjectOf(process, association.target);
    if (!object) {
      continue;
    }
    data.push({
      field: keyOf(object.id.startsWith(FIELD) ? object.id.slice(FIELD.length) : foreignFieldRef(process, object, association.target)),
      use: association.input ? 'show' : 'enter',
      required: !association.input && !optional.has(association.port),
    });
    removed.push(association.element.id);
    association.element.remove();
    // Modelers point input associations at a property of the task, which has no other use.
    children(task, 'property')
      .filter((property) => property.id === association.port)
      .forEach((property) => property.remove());
  }
  if (data.length > 0) {
    children(task, 'ioSpecification').forEach((specification) => specification.remove());
    appendFlowyData(task, data);
  }
  return removed;
}

/* ---- elements and called flows ---- */

/** Elements of automatic tasks that name a credential, such as `flowy:webhook` (ADR 18). */
function credentialUsers(process: Element): Element[] {
  return descendants(process).filter((element) => element.namespaceURI === FLOWY_NS && element.hasAttribute('credential'));
}

function mapReferences(process: Element, decisions: ImportDecisions): void {
  const prefix = flowyPrefix(process.ownerDocument.documentElement);
  for (const user of credentialUsers(process)) {
    const choice = decisions.credentials.get(user.getAttribute('credential')?.trim() ?? '');
    if (choice?.kind === 'existing') {
      user.setAttribute('credential', choice.key);
    }
  }
  for (const task of descendants(process).filter((element) => element.hasAttributeNS(FLOWY_NS, 'element'))) {
    const choice = decisions.elements.get(task.getAttributeNS(FLOWY_NS, 'element')?.trim() ?? '');
    if (choice?.kind === 'existing') {
      task.setAttributeNS(FLOWY_NS, `${prefix}:element`, choice.key);
    } else if (choice?.kind === 'remove') {
      task.removeAttributeNS(FLOWY_NS, 'element');
    }
  }
  for (const call of descendants(process).filter((element) => isBpmn(element, 'callActivity'))) {
    const choice = decisions.calls.get(calledFlow(call));
    if (!choice) {
      continue;
    }
    call.removeAttributeNS(FLOWY_NS, 'process');
    if (choice.kind === 'existing') {
      call.setAttribute('calledElement', choice.key);
    } else {
      call.removeAttribute('calledElement');
    }
  }
}

/* ---- what flowy cannot run ---- */

function unsupportedIn(process: Element): string[] {
  const types: string[] = [];
  for (const child of [...process.children].filter((element) => element.namespaceURI === BPMN_NS)) {
    if (!KNOWN_IN_PROCESS.has(child.localName)) {
      types.push(child.localName);
    }
    if (isBpmn(child, 'startEvent') || isBpmn(child, 'endEvent')) {
      types.push(...[...child.children].map((part) => part.localName).filter((name) => name.endsWith('EventDefinition')));
    }
  }
  return unique(types);
}

/** Shapes and edges of elements that are gone. */
function removeShapes(definitions: Element, removed: ReadonlySet<string>): void {
  for (const shape of descendants(definitions).filter(
    (element) => (element.localName === 'BPMNShape' || element.localName === 'BPMNEdge') && removed.has(localId(element.getAttribute('bpmnElement'))),
  )) {
    shape.remove();
  }
}
