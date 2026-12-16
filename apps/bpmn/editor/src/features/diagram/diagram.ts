import Modeler from 'bpmn-js/lib/Modeler';
import NavigatedViewer from 'bpmn-js/lib/NavigatedViewer';
import type Canvas from 'diagram-js/lib/core/Canvas';
import type ElementRegistry from 'diagram-js/lib/core/ElementRegistry';
import type EventBus from 'diagram-js/lib/core/EventBus';
import type Selection from 'diagram-js/lib/features/selection/Selection';
import type Modeling from 'bpmn-js/lib/features/modeling/Modeling';

import { allowedElementsModule } from './allowed-elements';
import { arrangeModule, type Arranger } from './arrange';
import { flowyModdle } from './flowy-moddle';
import { longestWay } from './longest-way';
import { describeExtensions } from './plain-text';
import { type FieldInfo, fromStandard, toStandard } from './standard-form';
import type { DataField } from '../../api/store';
import {
  type Duration,
  DEFAULT_DAY_MINUTES,
  durationAttribute,
  durationDays,
  durationText,
  parseDuration,
  workingTime,
} from './duration';

/** A selected lane with the key of its role or its performer, if it has one. */
export interface LaneSelection {
  id: string;
  role: string | undefined;
  /** Set instead of a role, e.g. `creator-supervisor` (ADR 10). */
  performer: string | undefined;
}

/** A selected task and the key of its catalog element, if it has one. */
export interface TaskSelection {
  id: string;
  element: string | undefined;
  /** Set for automatic tasks (ADR 18). */
  automation: AutomationKind | undefined;
  /** A call task: a person of the lane starts another flow (ADR 19). */
  call: boolean;
}

/** What a call task starts (ADR 19). */
export interface CallSettings {
  /** Id of the flow; empty while none is chosen. */
  process: string;
  /** Ids of document tasks whose documents go along. */
  documents: string[];
  /** Fields of this flow that go to other fields of the new instance (issue #72). */
  send: CallMapping[];
  /** Fields of the new instance that come back into fields of this flow. */
  receive: CallMapping[];
}

/** One data field handed over to a field with another key (issue #72). */
export interface CallMapping {
  from: string;
  to: string;
  /** Days for dates, a value for numbers and amounts; empty for none. */
  offset: string;
}

const MAPPING_TYPES = { send: 'flowy:Send', receive: 'flowy:Receive' } as const;

export type AutomationKind = 'webhook' | 'mail' | 'document';

/** Settings of an automatic task (ADR 18); texts may hold `{{placeholders}}`. */
export type AutomationSettings =
  | {
      kind: 'webhook';
      url: string;
      method: string;
      contentType: string;
      auth: 'none' | 'header' | 'hmac';
      credential: string;
      header: string;
      /** Id of a document task whose document is the body, or empty. */
      document: string;
      body: string;
    }
  | { kind: 'mail'; to: string; subject: string; attachments: string[]; body: string }
  | { kind: 'document'; name: string; body: string };

/** The moddle type of each kind's settings. */
const AUTOMATION_TYPES: Record<AutomationKind, string> = {
  webhook: 'flowy:Webhook',
  mail: 'flowy:Mail',
  document: 'flowy:Document',
};

/** How a task uses a data field (ADR 16). */
export interface DataUse {
  field: string;
  use: 'enter' | 'show';
  required: boolean;
}

/** A flow call tasks may start: named by key, picked by id (issue #98), as long as it takes (ADR 22). */
interface KnownFlow {
  id: string;
  key: string;
  throughput?: { days: number };
}

/** The flow's throughput time (ADR 22): its longest way in working days. */
export interface Throughput {
  days: number;
  /** Tasks and call tasks without a duration; they count as none. */
  without: number;
}

/** What every task of a flow does with data fields, for the data view (issue #99). */
export interface DataOverview {
  /** Tasks that use a field and call tasks, in the order the flow reaches them. */
  /** `duration` in words: as set, or for a call task what the flow it starts takes. */
  tasks: { id: string; name: string; data: DataUse[]; call?: CallSettings; duration?: string }[];
  /** Keys of the fields the process fixes once entered. */
  fixed: string[];
}

/** The parts of moddle objects read and created here (bpmn-js ships no types for them). */
interface ModdleObject {
  $type: string;
  get(name: string): unknown;
  set(name: string, value: unknown): void;
  values?: ModdleObject[];
}

interface Moddle {
  create(type: string, properties?: Record<string, unknown>): ModdleObject;
}

/** Who works in a lane: a role or a performer, and the name shown on the lane. */
export type LaneAssignment = { role: string; name: string } | { performer: string; name: string };

/** The part of bpmn-js' label editing used here (the package ships no types). */
interface DirectEditing {
  isActive(): boolean;
  complete(): void;
}

/** The command stack, for grouping several changes into one undo step. */
interface CommandStack {
  registerHandler(command: string, handler: new () => unknown): void;
  execute(command: string, context: unknown): void;
}

/** Runs `context.run`, whose modeling calls then undo and redo as one step. */
class BatchHandler {
  preExecute(context: { run: () => void }): void {
    context.run();
  }

  execute(): unknown[] {
    return [];
  }

  revert(): unknown[] {
    return [];
  }
}

/** A shape with its sequence flows, as bpmn-js keeps them. */
interface FlowNode {
  id: string;
  incoming?: { type?: string; source?: FlowNode }[];
  outgoing?: { type?: string; target?: FlowNode }[];
}

/** CSS class that marks elements with a problem (see style.css). */
const PROBLEM_MARKER = 'flowy-problem';
const PICKED_MARKER = 'flowy-picked';

/**
 * The diagram area: a modeler for drafts and a separate viewer for deployed
 * versions, which cannot be changed.
 */
export class Diagram {
  /** How long a working day is, as the admins set it (issue #151): hours become days with it. */
  dayMinutes = DEFAULT_DAY_MINUTES;
  private readonly modeler: Modeler;
  private readonly viewer: NavigatedViewer;
  private markedIds: string[] = [];
  /** The element clicked in the viewer. */
  private picked: string | undefined;
  /** Id and key of the flows call tasks may name (issue #98). */
  private flows: readonly KnownFlow[] = [];
  /** Labels and types of the data fields, for their standard form (issue #93). */
  private fieldInfo = new Map<string, FieldInfo>();
  private elementNames = new Map<string, string>();

  constructor(
    private readonly modelerContainer: HTMLElement,
    private readonly viewerContainer: HTMLElement,
    onChange: () => void,
    onLaneSelected: (lane: LaneSelection | undefined) => void,
    onTaskSelected: (task: TaskSelection | undefined) => void,
  ) {
    const moddleExtensions = { flowy: flowyModdle };
    this.modeler = new Modeler({
      container: modelerContainer,
      moddleExtensions,
      additionalModules: [allowedElementsModule, arrangeModule],
    });
    this.viewer = new NavigatedViewer({ container: viewerContainer, moddleExtensions });
    this.modeler.get<CommandStack>('commandStack').registerHandler('flowy.batch', BatchHandler);
    // Importing clears the stack, which is no change by the modeller.
    this.modeler.on('commandStack.changed', (event: { trigger?: string }) => {
      if (event.trigger !== 'clear') {
        onChange();
      }
    });
    const report = (selection: DiagramElement[]) => {
      const [only, ...others] = selection;
      const single = only && others.length === 0 ? only : undefined;
      onLaneSelected(single && laneOf(single));
      onTaskSelected(single && taskOf(single));
    };
    this.modeler.on('selection.changed', (event: { newSelection: DiagramElement[] }) =>
      report(event.newSelection),
    );
    // The pickers show the current role or element, also after undo or a rename.
    this.modeler.on('elements.changed', () =>
      report(this.modeler.get<Selection>('selection').get() as DiagramElement[]),
    );
    // The viewer has no selection: a click picks an element to look at (issue #69).
    this.viewer.on('element.click', (event: { element: DiagramElement }) => {
      const canvas = this.viewer.get<Canvas>('canvas');
      if (this.picked !== undefined) {
        canvas.removeMarker(this.picked, PICKED_MARKER);
      }
      const pickable = laneOf(event.element) !== undefined || taskOf(event.element) !== undefined;
      const picked = pickable ? event.element : undefined;
      this.picked = picked?.id;
      if (this.picked !== undefined) {
        canvas.addMarker(this.picked, PICKED_MARKER);
      }
      report(picked ? [picked] : []);
    });
  }

  /** The elements of what is shown: the draft in the modeler or a version in the viewer. */
  private registry(): ElementRegistry {
    return (this.viewerContainer.hidden ? this.modeler : this.viewer).get<ElementRegistry>('elementRegistry');
  }

  /** Nothing selected or picked any more, as after a click on empty canvas. */
  clearSelection(): void {
    this.modeler.get<Selection>('selection').select(null);
    // In the viewer a click on the background picks nothing, so do that.
    if (this.picked !== undefined) {
      const root = this.viewer.get<Canvas>('canvas').getRootElement();
      this.viewer.get<EventBus>('eventBus').fire('element.click', { element: root });
    }
  }

  /**
   * Names the flow's pool and process like the flow after a rename (issue
   * #110); the Store did the same to the saved draft. A version keeps its name.
   */
  nameFlow(name: string): void {
    if (!this.viewerContainer.hidden) {
      return;
    }
    const modeling = this.modeler.get<Modeling>('modeling');
    const pools = this.modeler
      .get<ElementRegistry>('elementRegistry')
      .filter((element) => element.type === 'bpmn:Participant');
    for (const pool of pools) {
      const process = (pool.businessObject as ModdleObject | undefined)?.get('processRef') as ModdleObject | undefined;
      if (process) {
        modeling.updateLabel(pool as Parameters<Modeling['updateLabel']>[0], name);
        process.set('name', name);
      }
    }
    const root = this.modeler.get<Canvas>('canvas').getRootElement() as DiagramElement;
    if (root.type === 'bpmn:Process') {
      (root.businessObject as ModdleObject | undefined)?.set('name', name);
    }
  }

  /** Gives a lane a role or a performer and shows its name; the other one is removed. */
  setLaneAssignment(laneId: string, assignment: LaneAssignment): void {
    const modeling = this.modeler.get<Modeling>('modeling');
    const lane = this.registry().get(laneId) as
      | Parameters<Modeling['updateProperties']>[0]
      | undefined;
    if (!lane) {
      return;
    }
    modeling.updateProperties(lane, {
      'flowy:role': 'role' in assignment ? assignment.role : undefined,
      'flowy:performer': 'performer' in assignment ? assignment.performer : undefined,
      name: assignment.name,
    });
  }

  /** Gives a task a catalog element: stores its key and shows its name. */
  setTaskElement(taskId: string, element: { key: string; name: string }): void {
    const task = this.registry().get(taskId) as
      | Parameters<Modeling['updateProperties']>[0]
      | undefined;
    if (!task) {
      return;
    }
    this.modeler.get<Modeling>('modeling').updateProperties(task, {
      'flowy:element': element.key,
      name: element.name,
    });
  }

  /** The data fields of a task, in the order of the diagram. */
  taskData(taskId: string): DataUse[] {
    const task = this.registry().get(taskId) as DiagramElement | undefined;
    return extensions(task?.businessObject as ModdleObject | undefined, 'flowy:Data').map((entry) => ({
      field: String(entry.get('field') ?? ''),
      use: entry.get('use') === 'show' ? 'show' : 'enter',
      required: entry.get('required') === true,
    }));
  }

  /** Replaces the data fields of a task, as one undoable step. */
  setTaskData(taskId: string, data: DataUse[]): void {
    const task = this.registry().get(taskId) as
      | (Parameters<Modeling['updateProperties']>[0] & DiagramElement)
      | undefined;
    if (!task) {
      return;
    }
    const entries = data.map((entry) =>
      this.moddle().create('flowy:Data', {
        field: entry.field,
        use: entry.use,
        required: entry.use === 'enter' && entry.required ? true : undefined,
      }),
    );
    this.modeler.get<Modeling>('modeling').updateProperties(task, {
      extensionElements: this.withExtensions(task.businessObject as ModdleObject, 'flowy:Data', entries),
    });
  }

  /** The settings of an automatic task, with defaults for what is not set yet. */
  automation(taskId: string): AutomationSettings | undefined {
    const task = this.registry().get(taskId) as DiagramElement | undefined;
    const kind = task && automationKind(task);
    if (!task || !kind) {
      return undefined;
    }
    const [entry] = extensions(task.businessObject as ModdleObject, AUTOMATION_TYPES[kind]);
    const text = (name: string, fallback = ''): string => {
      const value = entry?.get(name);
      return typeof value === 'string' && value !== '' ? value : fallback;
    };
    switch (kind) {
      case 'webhook': {
        const auth = text('auth', 'none');
        return {
          kind,
          url: text('url'),
          method: text('method', 'POST').toUpperCase(),
          contentType: text('contentType', 'application/json'),
          auth: auth === 'header' || auth === 'hmac' ? auth : 'none',
          credential: text('credential'),
          header: text('header'),
          document: text('document'),
          body: text('body'),
        };
      }
      case 'mail':
        return {
          kind,
          to: text('to'),
          subject: text('subject'),
          attachments: text('attachments').split(/\s+/u).filter((id) => id !== ''),
          body: text('body'),
        };
      case 'document':
        return { kind, name: text('name'), body: text('body') };
    }
  }

  /** Stores the settings of an automatic task, as one undoable step. */
  setAutomation(taskId: string, settings: AutomationSettings): void {
    const task = this.registry().get(taskId) as
      | (Parameters<Modeling['updateProperties']>[0] & DiagramElement)
      | undefined;
    if (!task) {
      return;
    }
    const empty = (value: string): string | undefined => (value.trim() === '' ? undefined : value);
    const attributes: Record<string, string | undefined> =
      settings.kind === 'webhook'
        ? {
            url: empty(settings.url),
            method: settings.method,
            contentType: settings.method === 'GET' || settings.document !== '' ? undefined : settings.contentType,
            auth: settings.auth === 'none' ? undefined : settings.auth,
            credential: settings.auth === 'none' ? undefined : empty(settings.credential),
            header: settings.auth === 'header' ? empty(settings.header) : undefined,
            document: settings.method === 'GET' ? undefined : empty(settings.document),
            body: settings.method === 'GET' || settings.document !== '' ? undefined : empty(settings.body),
          }
        : settings.kind === 'mail'
          ? {
              to: empty(settings.to),
              subject: empty(settings.subject),
              attachments: empty(settings.attachments.join(' ')),
              body: empty(settings.body),
            }
          : { name: empty(settings.name), body: empty(settings.body) };
    const entry = this.moddle().create(
      AUTOMATION_TYPES[settings.kind],
      Object.fromEntries(Object.entries(attributes).filter(([, value]) => value !== undefined)),
    );
    const business = task.businessObject as ModdleObject;
    const properties: Record<string, unknown> = {
      extensionElements: this.withExtensions(business, AUTOMATION_TYPES[settings.kind], [entry]),
    };
    if (settings.kind !== 'mail') {
      properties['flowy:action'] = settings.kind;
    }
    this.modeler.get<Modeling>('modeling').updateProperties(task, properties);
  }

  /** The catalog of data fields; the saved draft names their labels and types (issue #93). */
  knowDataFields(fields: readonly DataField[]): void {
    this.fieldInfo = new Map(
      fields.map((field) => [field.key, { label: field.label, type: field.type, options: field.options }]),
    );
  }

  /** Names of the catalog elements, for the plain-text descriptions (issue #100). */
  knowElements(elements: readonly { key: string; name: string }[]): void {
    this.elementNames = new Map(elements.map((element) => [element.key, element.name]));
  }

  /** The flows call tasks may start; they are named by key, the panels work with ids (issue #98). */
  knowFlows(flows: readonly KnownFlow[]): void {
    this.flows = flows;
  }

  /** The flow a call task starts and the documents it hands over (ADR 19). */
  callSettings(taskId: string): CallSettings | undefined {
    const task = this.registry().get(taskId) as DiagramElement | undefined;
    if (task?.type !== 'bpmn:CallActivity') {
      return undefined;
    }
    // A key no flow has stays as it is, so the panel can name it unknown.
    const called = task.businessObject?.get?.('calledElement');
    const process =
      typeof called === 'string' && called !== ''
        ? (this.flows.find((flow) => flow.key === called)?.id ?? called)
        : task.businessObject?.get?.('flowy:process');
    const documents = task.businessObject?.get?.('flowy:documents');
    const mappings = (type: string): CallMapping[] =>
      extensions(task.businessObject as ModdleObject | undefined, type).map((entry) => ({
        from: String(entry.get('from') ?? ''),
        to: String(entry.get('to') ?? ''),
        offset: String(entry.get('offset') ?? ''),
      }));
    return {
      process: typeof process === 'string' ? process : '',
      documents: typeof documents === 'string' ? documents.split(/\s+/u).filter((id) => id !== '') : [],
      send: mappings(MAPPING_TYPES.send),
      receive: mappings(MAPPING_TYPES.receive),
    };
  }

  setCall(taskId: string, settings: CallSettings, flowName?: string): void {
    const task = this.modeler.get<ElementRegistry>('elementRegistry').get(taskId) as
      | (Parameters<Modeling['updateProperties']>[0] & DiagramElement)
      | undefined;
    if (!task) {
      return;
    }
    // Only complete pairs are written; the panel keeps the others while they are filled in.
    const entries = (Object.keys(MAPPING_TYPES) as (keyof typeof MAPPING_TYPES)[]).flatMap((direction) =>
      settings[direction]
        .filter((mapping) => mapping.from !== '' && mapping.to !== '')
        .map((mapping) =>
          this.moddle().create(MAPPING_TYPES[direction], {
            from: mapping.from,
            to: mapping.to,
            offset: mapping.offset.trim() === '' ? undefined : mapping.offset.trim(),
          }),
        ),
    );
    const owner = task.businessObject as ModdleObject;
    const others = extensions(owner, undefined).filter(
      (entry) => entry.$type !== MAPPING_TYPES.send && entry.$type !== MAPPING_TYPES.receive,
    );
    const values = [...others, ...entries];
    // Without a name of its own the task is named after its flow, not shown by its id (issue #84).
    const name = flowName !== undefined && this.nameOf(taskId) === undefined ? { name: flowName } : {};
    this.modeler.get<Modeling>('modeling').updateProperties(task, {
      ...name,
      calledElement: this.keyOf(settings.process),
      'flowy:process': undefined,
      'flowy:documents': settings.documents.length === 0 ? undefined : settings.documents.join(' '),
      extensionElements: values.length === 0 ? undefined : this.moddle().create('bpmn:ExtensionElements', { values }),
    });
  }

  /** The key `calledElement` names a flow by; an unknown one stays as it is. */
  private keyOf(process: string): string | undefined {
    if (process === '') {
      return undefined;
    }
    return this.flows.find((flow) => flow.id === process)?.key ?? process;
  }

  /**
   * Call tasks from before keys name their flow by its Store id; saving
   * writes the standard `calledElement` instead (issue #98, ADR 21). Changed
   * in place, so it is no step to undo.
   */
  private nameCalledFlowsByKey(): void {
    for (const element of this.registry().filter((candidate) => candidate.type === 'bpmn:CallActivity')) {
      const business = element.businessObject as ModdleObject | undefined;
      const id = business?.get('flowy:process');
      const key = typeof id === 'string' ? this.flows.find((flow) => flow.id === id)?.key : undefined;
      if (business && key !== undefined && !business.get('calledElement')) {
        business.set('calledElement', key);
        business.set('flowy:process', undefined);
      }
    }
  }

  /** Document tasks of the draft, for attachments and webhook bodies. */
  documentTasks(): { id: string; name: string }[] {
    return this.modeler
      .get<ElementRegistry>('elementRegistry')
      .filter((element) => automationKind(element as DiagramElement) === 'document')
      .map((element) => ({ id: element.id, name: this.nameOf(element.id) ?? element.id }));
  }

  /** Keys of every data field some task of the draft uses; templates may use them. */
  usedDataFields(): string[] {
    const keys = new Set<string>();
    for (const element of this.registry().getAll()) {
      for (const entry of extensions(element.businessObject as ModdleObject | undefined, 'flowy:Data')) {
        const field = entry.get('field');
        if (typeof field === 'string' && field !== '') {
          keys.add(field);
        }
      }
    }
    return [...keys];
  }

  /** Keys of the data fields fixed in this process once entered (`flowy:fixed`). */
  fixedFields(): string[] {
    return extensions(this.process(), 'flowy:Fixed')
      .map((entry) => String(entry.get('field') ?? ''))
      .filter((key) => key !== '');
  }

  /** Fixes a data field in the whole process, or frees it again; one undoable step. */
  setFixed(key: string, fixed: boolean, fromTaskId?: string): void {
    this.modeler.get<CommandStack>('commandStack').execute('flowy.batch', {
      run: () => {
        this.writeFixed(key, fixed);
        // Once fixed, later tasks can only show it (issue #69).
        if (fixed && fromTaskId !== undefined) {
          for (const id of this.reachable(fromTaskId, 'outgoing')) {
            const data = this.taskData(id);
            if (data.some((use) => use.field === key && use.use === 'enter')) {
              this.setTaskData(
                id,
                data.map((use) => (use.field === key ? { ...use, use: 'show' as const, required: false } : use)),
              );
            }
          }
        }
      },
    });
  }

  /**
   * Working days a task takes (ADR 22): a call task as long as the flow it
   * starts, any other its own duration; none if not known.
   */
  daysOf(taskId: string): number | undefined {
    const call = this.callSettings(taskId);
    if (call) {
      return this.flows.find((flow) => flow.id === call.process)?.throughput?.days;
    }
    const duration = this.duration(taskId);
    return duration && durationDays(duration, this.dayMinutes);
  }

  /** A task's duration in words: as set, or what the flow a call task starts takes. */
  durationTextOf(taskId: string): string | undefined {
    const duration = this.duration(taskId);
    if (duration) {
      return durationText(duration);
    }
    const days = this.daysOf(taskId);
    return days === undefined ? undefined : workingTime(days, this.dayMinutes);
  }

  /** How long a person has for a task (ADR 22, issue #151); none if not set or invalid. */
  duration(taskId: string): Duration | undefined {
    const value: unknown = this.registry().get(taskId)?.businessObject?.get?.('flowy:duration');
    return typeof value === 'string' ? parseDuration(value) : undefined;
  }

  /** Sets or clears the duration of a task, as one undoable step. */
  setDuration(taskId: string, duration: Duration | undefined): void {
    const task = this.modeler.get<ElementRegistry>('elementRegistry').get(taskId) as
      | Parameters<Modeling['updateProperties']>[0]
      | undefined;
    if (task) {
      this.modeler
        .get<Modeling>('modeling')
        .updateProperties(task, { 'flowy:duration': duration && durationAttribute(duration) });
    }
  }

  /**
   * The longest way from the start in working days (ADR 22): after a choice
   * the longer branch counts, and a way back is walked once. Undefined while
   * no task has a duration.
   */
  throughput(): Throughput | undefined {
    const all = this.registry().getAll() as (FlowNode & { type?: string })[];
    const people = all.filter((element) => {
      const task = taskOf(element as DiagramElement);
      return task !== undefined && task.automation === undefined;
    });
    const weights = new Map(people.map((task) => [task.id, this.daysOf(task.id)]));
    if ([...weights.values()].every((days) => days === undefined)) {
      return undefined;
    }
    const nodes = new Map(all.map((element) => [element.id, element]));
    const next = (id: string): string[] =>
      (nodes.get(id)?.outgoing ?? [])
        .filter((connection) => connection.type === 'bpmn:SequenceFlow')
        .flatMap((connection) => (connection.target ? [connection.target.id] : []));
    const starts = all.filter((element) => element.type === 'bpmn:StartEvent').map((element) => element.id);
    return {
      days: Math.round(longestWay(starts, next, (id) => weights.get(id) ?? 0) * 100) / 100,
      without: [...weights.values()].filter((days) => days === undefined).length,
    };
  }

  /**
   * The tasks of the shown diagram that use data fields, the call tasks, which
   * hand fields over even without fields of their own (issue #120), and the
   * fixed fields.
   */
  dataOverview(): DataOverview {
    const tasks = this.inFlowOrder()
      .map((id) => ({
        id,
        name: this.nameOf(id) ?? id,
        data: this.taskData(id),
        call: this.callSettings(id),
        duration: this.durationTextOf(id),
      }))
      .filter((task) => task.data.length > 0 || task.call !== undefined);
    return { tasks, fixed: this.fixedFields() };
  }

  /**
   * Ids of all elements: those reached from the start events first, breadth
   * first along sequence flows, so parallel branches stay side by side; then
   * the rest in the diagram's order.
   */
  private inFlowOrder(): string[] {
    const all = this.registry().getAll() as (FlowNode & { type?: string })[];
    const order: string[] = [];
    const seen = new Set<string>();
    for (const start of all.filter((element) => element.type === 'bpmn:StartEvent')) {
      if (!seen.has(start.id)) {
        seen.add(start.id);
        order.push(start.id);
      }
      for (const id of this.reachable(start.id, 'outgoing')) {
        if (!seen.has(id)) {
          seen.add(id);
          order.push(id);
        }
      }
    }
    return [...order, ...all.map((element) => element.id).filter((id) => !seen.has(id))];
  }

  /**
   * Fixed fields that a task before `taskId` enters, with that task's name:
   * here they can only be shown (issue #69).
   */
  fixedEarlier(taskId: string): Map<string, string> {
    const fixed = new Set(this.fixedFields());
    const earlier = new Map<string, string>();
    for (const id of this.reachable(taskId, 'incoming')) {
      for (const use of this.taskData(id)) {
        if (use.use === 'enter' && fixed.has(use.field) && !earlier.has(use.field)) {
          earlier.set(use.field, this.nameOf(id) ?? id);
        }
      }
    }
    return earlier;
  }

  /** Ids of the elements before (`incoming`) or after (`outgoing`) one, along sequence flows; not itself. */
  private reachable(startId: string, direction: 'incoming' | 'outgoing'): string[] {
    const start = this.registry().get(startId) as FlowNode | undefined;
    const seen = new Set<string>([startId]);
    const found: string[] = [];
    const queue: FlowNode[] = start ? [start] : [];
    while (queue.length > 0) {
      const node = queue.shift() as FlowNode;
      for (const connection of node[direction] ?? []) {
        if (connection.type !== 'bpmn:SequenceFlow') {
          continue;
        }
        const next = direction === 'incoming' ? (connection as { source?: FlowNode }).source : (connection as { target?: FlowNode }).target;
        if (next && !seen.has(next.id)) {
          seen.add(next.id);
          found.push(next.id);
          queue.push(next);
        }
      }
    }
    return found;
  }

  private writeFixed(key: string, fixed: boolean): void {
    const process = this.process();
    const root = this.modeler.get<Canvas>('canvas').getRootElement() as Parameters<
      Modeling['updateModdleProperties']
    >[0];
    if (!process) {
      return;
    }
    const keys = this.fixedFields().filter((candidate) => candidate !== key);
    if (fixed) {
      keys.push(key);
    }
    const entries = keys.map((field) => this.moddle().create('flowy:Fixed', { field }));
    this.modeler.get<Modeling>('modeling').updateModdleProperties(root, process as never, {
      extensionElements: this.withExtensions(process, 'flowy:Fixed', entries),
    });
  }

  private moddle(): Moddle {
    return this.modeler.get<Moddle>('moddle');
  }

  /** The process of the diagram: the root itself, or the process of its single pool. */
  private process(): ModdleObject | undefined {
    const shown = this.viewerContainer.hidden ? this.modeler : this.viewer;
    const root = shown.get<Canvas>('canvas').getRootElement() as DiagramElement | undefined;
    const business = root?.businessObject as ModdleObject | undefined;
    if (business?.$type === 'bpmn:Process') {
      return business;
    }
    const participants = (business?.get('participants') as ModdleObject[] | undefined) ?? [];
    return participants.map((participant) => participant.get('processRef') as ModdleObject | undefined).find(Boolean);
  }

  /** New extension elements: the others kept, those of `type` replaced by `entries`. */
  private withExtensions(owner: ModdleObject, type: string, entries: ModdleObject[]): ModdleObject | undefined {
    const others = extensions(owner, undefined).filter((entry) => entry.$type !== type);
    const values = [...others, ...entries];
    return values.length === 0 ? undefined : this.moddle().create('bpmn:ExtensionElements', { values });
  }

  /**
   * Arranges the draft (issue #33) as one undoable step and fits it into view;
   * false if the diagram has more than one pool.
   */
  arrange(): boolean {
    const directEditing = this.modeler.get<DirectEditing>('directEditing');
    if (directEditing.isActive()) {
      directEditing.complete();
    }
    if (!this.modeler.get<Arranger>('flowyArranger').arrange()) {
      return false;
    }
    this.fit(this.modeler);
    return true;
  }

  /** Shows `xml` in the modeler for editing. */
  async edit(xml: string): Promise<void> {
    this.show('edit');
    // Roles and data fields are edited in their flowy form (ADR 21).
    await this.modeler.importXML(fromStandard(xml));
    this.fit(this.modeler);
  }

  /** Shows `xml` read-only. */
  async view(xml: string): Promise<void> {
    this.show('view');
    this.picked = undefined;
    await this.viewer.importXML(fromStandard(xml));
    this.fit(this.viewer);
  }

  hide(): void {
    this.show('none');
  }

  /** The diagram being edited as SVG, for the Store to keep with a version (ADR 25). */
  async svg(): Promise<string> {
    const { svg } = await this.modeler.saveSVG();
    return svg;
  }

  /** The current draft as BPMN XML, including a label that is still being typed. */
  async xml(): Promise<string> {
    const directEditing = this.modeler.get<DirectEditing>('directEditing');
    if (directEditing.isActive()) {
      directEditing.complete();
    }
    this.nameCalledFlowsByKey();
    const { xml } = await this.modeler.saveXML({ format: true });
    if (xml === undefined) {
      throw new Error('bpmn-js returned no XML');
    }
    return describeExtensions(toStandard(xml, this.fieldInfo), {
      fields: this.fieldInfo,
      elements: this.elementNames,
    });
  }

  /** Marks the elements with problems; ids not in the diagram are ignored. */
  markProblems(elementIds: string[]): void {
    this.clearProblems();
    const canvas = this.modeler.get<Canvas>('canvas');
    const registry = this.registry();
    this.markedIds = elementIds.filter((id) => registry.get(id) !== undefined);
    for (const id of this.markedIds) {
      canvas.addMarker(id, PROBLEM_MARKER);
    }
  }

  clearProblems(): void {
    const canvas = this.modeler.get<Canvas>('canvas');
    for (const id of this.markedIds) {
      canvas.removeMarker(id, PROBLEM_MARKER);
    }
    this.markedIds = [];
  }

  /** Selects an element and scrolls it into view. */
  focus(elementId: string): void {
    const element = this.registry().get(elementId);
    if (!element) {
      return;
    }
    this.modeler.get<Selection>('selection').select(element);
    this.modeler.get<Canvas>('canvas').scrollToElement(element);
  }

  /** The name of an element as shown in the diagram, if it has one. */
  nameOf(elementId: string): string | undefined {
    const element = this.registry().get(elementId);
    const name: unknown = element?.businessObject?.name;
    return typeof name === 'string' && name.trim() !== '' ? name : undefined;
  }

  /** Lanes of the shown draft with their role or performer keys. */
  lanes(): LaneSelection[] {
    return this.modeler
      .get<ElementRegistry>('elementRegistry')
      .filter((element) => laneOf(element as DiagramElement) !== undefined)
      .map((element) => laneOf(element as DiagramElement))
      .filter((lane): lane is LaneSelection => lane !== undefined);
  }

  private show(mode: 'edit' | 'view' | 'none'): void {
    this.modelerContainer.hidden = mode !== 'edit';
    this.viewerContainer.hidden = mode !== 'view';
  }

  /**
   * Fits the diagram into view, never larger than 100 %, and keeps it clear of
   * the modeler's palette on the left and the context pad on the right.
   */
  private fit(diagram: Modeler | NavigatedViewer): void {
    const canvas = diagram.get<Canvas>('canvas');
    const { inner, outer } = canvas.viewbox();
    const palette = canvas.getContainer().querySelector('.djs-palette');
    const left = (palette instanceof HTMLElement ? palette.offsetLeft + palette.offsetWidth : 0) + FIT_MARGIN;
    if (inner.width === 0 || inner.height === 0) {
      canvas.zoom('fit-viewport');
      return;
    }
    const scale = Math.min(
      (outer.width - left - FIT_RIGHT) / inner.width,
      (outer.height - 2 * FIT_MARGIN) / inner.height,
      1,
    );
    canvas.viewbox({
      x: inner.x - left / scale,
      y: inner.y - FIT_MARGIN / scale,
      width: outer.width / scale,
      height: outer.height / scale,
    });
  }
}

/** Space around a fitted diagram, in screen pixels. */
const FIT_MARGIN = 24;
/** On the right, room for the context pad of a selected element. */
const FIT_RIGHT = 64;

/** The part of a diagram element read here. */
interface DiagramElement {
  id: string;
  type?: string;
  businessObject?: { get?: (name: string) => unknown };
}

/** The extension elements of a moddle object, all or those of one type. */
function extensions(owner: ModdleObject | undefined, type: string | undefined): ModdleObject[] {
  const container = owner?.get('extensionElements') as ModdleObject | undefined;
  const values = container?.get('values') as ModdleObject[] | undefined;
  return (values ?? []).filter((entry) => type === undefined || entry.$type === type);
}

/** Tasks done by people (ADR 3): plain, user and manual tasks. */
const TASK_TYPES = new Set(['bpmn:Task', 'bpmn:UserTask', 'bpmn:ManualTask']);

function taskOf(element: DiagramElement): TaskSelection | undefined {
  const automation = automationKind(element);
  const call = element.type === 'bpmn:CallActivity';
  if (!TASK_TYPES.has(element.type ?? '') && automation === undefined && !call) {
    return undefined;
  }
  const key = element.businessObject?.get?.('flowy:element');
  return {
    id: element.id,
    element: automation === undefined && !call && typeof key === 'string' && key !== '' ? key : undefined,
    automation,
    call,
  };
}

/** Automatic tasks (ADR 18): a send task mails, a service task calls a webhook or writes a document. */
function automationKind(element: DiagramElement): AutomationKind | undefined {
  if (element.type === 'bpmn:SendTask') {
    return 'mail';
  }
  if (element.type === 'bpmn:ServiceTask') {
    return element.businessObject?.get?.('flowy:action') === 'document' ? 'document' : 'webhook';
  }
  return undefined;
}

function laneOf(element: DiagramElement): LaneSelection | undefined {
  if (element.type !== 'bpmn:Lane') {
    return undefined;
  }
  const text = (name: string): string | undefined => {
    const value = element.businessObject?.get?.(name);
    return typeof value === 'string' && value !== '' ? value : undefined;
  };
  return { id: element.id, role: text('flowy:role'), performer: text('flowy:performer') };
}
