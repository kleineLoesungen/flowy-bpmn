/**
 * The standard BPMN form of roles and data fields (issues #93, #97, ADR 21),
 * as `apps/bpmn/model` (`standard`) reads it: lanes name a resource
 * (`Role_<key>` or `Performer_<key>`) and their tasks have it as potential
 * owner; a task enters a field through a data output and shows it through a
 * data input, both associated with the data object `Field_<key>`.
 *
 * While a draft is edited, roles and fields live in `flowy:role`,
 * `flowy:performer` and `flowy:data`, which the panels and their undo steps
 * work with. Saving writes only the standard form, opening turns it back.
 */
import type { FieldType } from '../../api/store';
import { FLOWY_NS } from './flowy-moddle';

const BPMN_NS = 'http://www.omg.org/spec/BPMN/20100524/MODEL';
const XSD_NS = 'http://www.w3.org/2001/XMLSchema';
const XMLNS_NS = 'http://www.w3.org/2000/xmlns/';

const FIELD = 'Field_';
const ITEM = 'Item_';
const ROLE = 'Role_';
const PERFORMER = 'Performer_';

/** Tasks a person of the lane works on or starts. */
const PEOPLE_TASKS = new Set(['task', 'userTask', 'manualTask', 'callActivity']);

/** XML Schema types of the field types; the rest says `flowy:type`. */
const XSD_TYPES: Record<FieldType, string> = {
  text: 'string',
  'long-text': 'string',
  number: 'decimal',
  amount: 'decimal',
  date: 'date',
  choice: 'string',
  'yes-no': 'boolean',
};
const PLAIN_TYPES = new Set<FieldType>(['text', 'number', 'date', 'yes-no']);

/**
 * Children of an activity in the order BPMN wants them; what is not listed
 * comes before (documentation, extension elements, incoming, outgoing).
 */
const ACTIVITY_ORDER = ['ioSpecification', 'property', 'dataInputAssociation', 'dataOutputAssociation', 'potentialOwner'];

export interface FieldInfo {
  label: string;
  type: FieldType;
}

interface DataEntry {
  field: string;
  use: 'enter' | 'show';
  required: boolean;
}

/** The draft as saved: roles and data fields in their standard form. */
export function toStandard(xml: string, fields: ReadonlyMap<string, FieldInfo>): string {
  const document = parse(xml);
  if (!document) {
    return xml;
  }
  const definitions = document.documentElement;
  for (const process of children(definitions, 'process')) {
    const used = new Map<string, FieldInfo>();
    for (const task of descendants(process).filter((element) => element.namespaceURI === BPMN_NS)) {
      const data = takeFlowyData(task);
      if (data.length > 0) {
        writeTaskData(task, data);
        for (const entry of data) {
          used.set(entry.field, fields.get(entry.field) ?? { label: entry.field, type: 'text' });
        }
      }
    }
    writeDataObjects(process, used);
    for (const lane of descendants(process).filter((element) => isBpmn(element, 'lane'))) {
      writeLaneOwner(document, lane);
    }
  }
  return serialize(document, xml);
}

/** The draft to edit: standard roles and data fields as `flowy:*` again. */
export function fromStandard(xml: string): string {
  const document = parse(xml);
  if (!document) {
    return xml;
  }
  const definitions = document.documentElement;
  let changed = false;
  for (const process of children(definitions, 'process')) {
    for (const task of descendants(process).filter((element) => element.namespaceURI === BPMN_NS)) {
      changed = readTaskData(task) || changed;
      for (const owner of children(task, 'potentialOwner').filter((element) => ownsByPrefix(element))) {
        owner.remove();
        changed = true;
      }
    }
    for (const lane of descendants(process).filter((element) => isBpmn(element, 'lane'))) {
      changed = readLaneOwner(lane) || changed;
    }
    for (const object of children(process, 'dataObject').filter((element) => element.id.startsWith(FIELD))) {
      object.remove();
      changed = true;
    }
  }
  for (const root of [...children(definitions, 'itemDefinition'), ...children(definitions, 'resource')]) {
    if ([ITEM, ROLE, PERFORMER].some((prefix) => root.id.startsWith(prefix))) {
      root.remove();
      changed = true;
    }
  }
  return changed ? serialize(document, xml) : xml;
}

/* ---- data fields ---- */

function takeFlowyData(task: Element): DataEntry[] {
  const extensions = children(task, 'extensionElements')[0];
  if (!extensions) {
    return [];
  }
  const entries = [...extensions.children].filter(
    (child) => child.namespaceURI === FLOWY_NS && child.localName === 'data',
  );
  const data = entries
    .map((entry) => ({
      field: entry.getAttribute('field')?.trim() ?? '',
      use: entry.getAttribute('use') === 'show' ? ('show' as const) : ('enter' as const),
      required: entry.getAttribute('required') === 'true',
    }))
    .filter((entry) => entry.field !== '');
  for (const entry of entries) {
    entry.remove();
  }
  if (extensions.children.length === 0) {
    extensions.remove();
  }
  return data;
}

function writeTaskData(task: Element, data: DataEntry[]): void {
  const shown = data.filter((entry) => entry.use === 'show');
  const entered = data.filter((entry) => entry.use === 'enter');
  const id = task.id;
  const port = (entry: DataEntry): string => `${id}_${entry.use}_${entry.field}`;
  const specification = create(task, 'ioSpecification', { id: `${id}_io` });
  for (const entry of shown) {
    specification.append(create(task, 'dataInput', { id: port(entry), itemSubjectRef: `${ITEM}${entry.field}` }));
  }
  for (const entry of entered) {
    specification.append(create(task, 'dataOutput', { id: port(entry), itemSubjectRef: `${ITEM}${entry.field}` }));
  }
  const inputs = create(task, 'inputSet', { id: `${id}_inputs` });
  inputs.append(...shown.map((entry) => text(task, 'dataInputRefs', port(entry))));
  const outputs = create(task, 'outputSet', { id: `${id}_outputs` });
  outputs.append(...entered.map((entry) => text(task, 'dataOutputRefs', port(entry))));
  // BPMN reads an output as required unless it is optional.
  outputs.append(...entered.filter((entry) => !entry.required).map((entry) => text(task, 'optionalOutputRefs', port(entry))));
  specification.append(inputs, outputs);
  insertInOrder(task, specification);
  for (const entry of shown) {
    const association = create(task, 'dataInputAssociation', { id: `${id}_from_${entry.field}` });
    association.append(text(task, 'sourceRef', `${FIELD}${entry.field}`), text(task, 'targetRef', port(entry)));
    insertInOrder(task, association);
  }
  for (const entry of entered) {
    const association = create(task, 'dataOutputAssociation', { id: `${id}_to_${entry.field}` });
    association.append(text(task, 'sourceRef', port(entry)), text(task, 'targetRef', `${FIELD}${entry.field}`));
    insertInOrder(task, association);
  }
}

/** A data object per used field, after the lanes; its type on `definitions`. */
function writeDataObjects(process: Element, used: Map<string, FieldInfo>): void {
  const definitions = process.parentElement as Element;
  // Flow elements follow documentation, extensions, properties and lanes.
  const before = new Set(['documentation', 'extensionElements', 'auditing', 'monitoring', 'property', 'laneSet']);
  let after: Element | undefined = [...process.children].filter((child) => before.has(child.localName)).at(-1);
  for (const [key, info] of [...used].sort(([a], [b]) => a.localeCompare(b))) {
    const object = create(process, 'dataObject', { id: `${FIELD}${key}`, name: info.label, itemSubjectRef: `${ITEM}${key}` });
    if (after) {
      after.after(object);
    } else {
      process.prepend(object);
    }
    after = object;
    if (!children(definitions, 'itemDefinition').some((item) => item.id === `${ITEM}${key}`)) {
      ensureXsdPrefix(definitions);
      const item = create(definitions, 'itemDefinition', { id: `${ITEM}${key}`, structureRef: `xsd:${XSD_TYPES[info.type]}` });
      if (!PLAIN_TYPES.has(info.type)) {
        item.setAttributeNS(FLOWY_NS, `${flowyPrefix(definitions)}:type`, info.type);
      }
      insertRoot(definitions, item);
    }
  }
}

/** `flowy:data` from the associations of a task with data objects of fields. */
function readTaskData(task: Element): boolean {
  const optional = new Set(
    children(task, 'ioSpecification')
      .flatMap((specification) => children(specification, 'outputSet'))
      .flatMap((set) => children(set, 'optionalOutputRefs'))
      .map((reference) => reference.textContent?.trim() ?? ''),
  );
  const data: DataEntry[] = [];
  const ports = new Set<string>();
  for (const association of [...task.children]) {
    const input = isBpmn(association, 'dataInputAssociation');
    if (!input && !isBpmn(association, 'dataOutputAssociation')) {
      continue;
    }
    const source = children(association, 'sourceRef')[0]?.textContent?.trim() ?? '';
    const target = children(association, 'targetRef')[0]?.textContent?.trim() ?? '';
    const [object, port] = input ? [source, target] : [target, source];
    if (!object.startsWith(FIELD)) {
      continue;
    }
    data.push({ field: object.slice(FIELD.length), use: input ? 'show' : 'enter', required: !input && !optional.has(port) });
    ports.add(port);
    association.remove();
  }
  if (data.length === 0) {
    return false;
  }
  for (const specification of children(task, 'ioSpecification')) {
    const own = [...specification.children].every(
      (child) => !(isBpmn(child, 'dataInput') || isBpmn(child, 'dataOutput')) || ports.has(child.id),
    );
    if (own) {
      specification.remove();
    }
  }
  appendFlowyData(task, data);
  return true;
}

function appendFlowyData(task: Element, data: DataEntry[]): void {
  let extensions = children(task, 'extensionElements')[0];
  if (!extensions) {
    extensions = create(task, 'extensionElements', {});
    const documentation = children(task, 'documentation').at(-1);
    if (documentation) {
      documentation.after(extensions);
    } else {
      task.prepend(extensions);
    }
  }
  const prefix = flowyPrefix(task.ownerDocument.documentElement);
  for (const entry of data) {
    const element = task.ownerDocument.createElementNS(FLOWY_NS, `${prefix}:data`);
    element.setAttribute('field', entry.field);
    element.setAttribute('use', entry.use);
    if (entry.required) {
      element.setAttribute('required', 'true');
    }
    extensions.append(element);
  }
}

/* ---- roles ---- */

/** `partitionElementRef` to a resource of the role or performer, which its tasks have as potential owner. */
function writeLaneOwner(document: Document, lane: Element): void {
  const role = lane.getAttributeNS(FLOWY_NS, 'role')?.trim();
  const performer = lane.getAttributeNS(FLOWY_NS, 'performer')?.trim();
  const resource = role ? `${ROLE}${role}` : performer ? `${PERFORMER}${performer}` : undefined;
  lane.removeAttributeNS(FLOWY_NS, 'role');
  lane.removeAttributeNS(FLOWY_NS, 'performer');
  if (!resource) {
    return;
  }
  lane.setAttribute('partitionElementRef', resource);
  const definitions = document.documentElement;
  if (!children(definitions, 'resource').some((element) => element.id === resource)) {
    insertRoot(definitions, create(definitions, 'resource', { id: resource, name: lane.getAttribute('name') ?? resource }));
  }
  let process: Element = lane;
  while (process.parentElement && !isBpmn(process, 'process')) {
    process = process.parentElement;
  }
  for (const reference of children(lane, 'flowNodeRef')) {
    const id = reference.textContent?.trim() ?? '';
    const task = descendants(process).find((element) => element.id === id && PEOPLE_TASKS.has(element.localName));
    if (task && task.namespaceURI === BPMN_NS) {
      const owner = create(task, 'potentialOwner', { id: `${id}_owner` });
      owner.append(text(task, 'resourceRef', resource));
      insertInOrder(task, owner);
    }
  }
}

function readLaneOwner(lane: Element): boolean {
  const reference = lane.getAttribute('partitionElementRef')?.trim() ?? '';
  const local = reference.slice(reference.lastIndexOf(':') + 1);
  const prefix = flowyPrefix(lane.ownerDocument.documentElement);
  if (local.startsWith(ROLE) && local.length > ROLE.length) {
    lane.setAttributeNS(FLOWY_NS, `${prefix}:role`, local.slice(ROLE.length));
  } else if (local.startsWith(PERFORMER) && local.length > PERFORMER.length) {
    lane.setAttributeNS(FLOWY_NS, `${prefix}:performer`, local.slice(PERFORMER.length));
  } else {
    return false;
  }
  lane.removeAttribute('partitionElementRef');
  return true;
}

function ownsByPrefix(owner: Element): boolean {
  const reference = children(owner, 'resourceRef')[0]?.textContent?.trim() ?? '';
  return reference.startsWith(ROLE) || reference.startsWith(PERFORMER);
}

/* ---- XML helpers ---- */

function parse(xml: string): Document | undefined {
  const document = new DOMParser().parseFromString(xml, 'application/xml');
  return document.getElementsByTagName('parsererror').length > 0 ? undefined : document;
}

function serialize(document: Document, original: string): string {
  const body = new XMLSerializer().serializeToString(document).replace(/^<\?xml[^>]*\?>\s*/u, '');
  const declaration = /^<\?xml[^>]*\?>/u.exec(original)?.[0];
  return declaration ? `${declaration}\n${body}` : body;
}

function isBpmn(element: Element, name: string): boolean {
  return element.namespaceURI === BPMN_NS && element.localName === name;
}

function children(element: Element, name: string): Element[] {
  return [...element.children].filter((child) => isBpmn(child, name));
}

function descendants(element: Element): Element[] {
  return [...element.getElementsByTagNameNS('*', '*')];
}

/** A BPMN element with the prefix the document already uses for BPMN. */
function create(near: Element, name: string, attributes: Record<string, string>): Element {
  const prefix = near.ownerDocument.documentElement.lookupPrefix(BPMN_NS);
  const element = near.ownerDocument.createElementNS(BPMN_NS, prefix ? `${prefix}:${name}` : name);
  for (const [key, value] of Object.entries(attributes)) {
    element.setAttribute(key, value);
  }
  return element;
}

function text(near: Element, name: string, value: string): Element {
  const element = create(near, name, {});
  element.textContent = value;
  return element;
}

function insertInOrder(task: Element, element: Element): void {
  const rank = ACTIVITY_ORDER.indexOf(element.localName);
  const next = [...task.children].find((child) => {
    const other = ACTIVITY_ORDER.indexOf(child.localName);
    return child.namespaceURI === BPMN_NS && (other > rank || (other === -1 && AFTER_ACTIVITY_PARTS.has(child.localName)));
  });
  if (next) {
    next.before(element);
  } else {
    task.append(element);
  }
}

/** What follows the parts above in an activity. */
const AFTER_ACTIVITY_PARTS = new Set(['humanPerformer', 'performer', 'multiInstanceLoopCharacteristics', 'standardLoopCharacteristics']);

/** Root elements come before the diagram. */
function insertRoot(definitions: Element, element: Element): void {
  const diagram = [...definitions.children].find((child) => child.localName === 'BPMNDiagram');
  if (diagram) {
    diagram.before(element);
  } else {
    definitions.append(element);
  }
}

function ensureXsdPrefix(definitions: Element): void {
  if (definitions.lookupNamespaceURI('xsd') !== XSD_NS) {
    definitions.setAttributeNS(XMLNS_NS, 'xmlns:xsd', XSD_NS);
  }
}

function flowyPrefix(definitions: Element): string {
  const prefix = definitions.lookupPrefix(FLOWY_NS);
  if (prefix) {
    return prefix;
  }
  definitions.setAttributeNS(XMLNS_NS, 'xmlns:flowy', FLOWY_NS);
  return 'flowy';
}
