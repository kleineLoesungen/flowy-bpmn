import Modeler from 'bpmn-js/lib/Modeler';
import NavigatedViewer from 'bpmn-js/lib/NavigatedViewer';
import type Canvas from 'diagram-js/lib/core/Canvas';
import type ElementRegistry from 'diagram-js/lib/core/ElementRegistry';
import type Selection from 'diagram-js/lib/features/selection/Selection';
import type Modeling from 'bpmn-js/lib/features/modeling/Modeling';

import { allowedElementsModule } from './allowed-elements';
import { arrangeModule, type Arranger } from './arrange';
import { flowyModdle } from './flowy-moddle';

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
}

/** How a task uses a data field (ADR 16). */
export interface DataUse {
  field: string;
  use: 'enter' | 'show';
  required: boolean;
}

/** The parts of moddle objects read and created here (bpmn-js ships no types for them). */
interface ModdleObject {
  $type: string;
  get(name: string): unknown;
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

/** CSS class that marks elements with a problem (see style.css). */
const PROBLEM_MARKER = 'flowy-problem';

/**
 * The diagram area: a modeler for drafts and a separate viewer for deployed
 * versions, which cannot be changed.
 */
export class Diagram {
  private readonly modeler: Modeler;
  private readonly viewer: NavigatedViewer;
  private markedIds: string[] = [];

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
  }

  /** Gives a lane a role or a performer and shows its name; the other one is removed. */
  setLaneAssignment(laneId: string, assignment: LaneAssignment): void {
    const modeling = this.modeler.get<Modeling>('modeling');
    const lane = this.modeler.get<ElementRegistry>('elementRegistry').get(laneId) as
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
    const task = this.modeler.get<ElementRegistry>('elementRegistry').get(taskId) as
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
    const task = this.modeler.get<ElementRegistry>('elementRegistry').get(taskId) as DiagramElement | undefined;
    return extensions(task?.businessObject as ModdleObject | undefined, 'flowy:Data').map((entry) => ({
      field: String(entry.get('field') ?? ''),
      use: entry.get('use') === 'show' ? 'show' : 'enter',
      required: entry.get('required') === true,
    }));
  }

  /** Replaces the data fields of a task, as one undoable step. */
  setTaskData(taskId: string, data: DataUse[]): void {
    const task = this.modeler.get<ElementRegistry>('elementRegistry').get(taskId) as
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

  /** Keys of the data fields fixed in this process once entered (`flowy:fixed`). */
  fixedFields(): string[] {
    return extensions(this.process(), 'flowy:Fixed')
      .map((entry) => String(entry.get('field') ?? ''))
      .filter((key) => key !== '');
  }

  /** Fixes a data field in the whole process, or frees it again; one undoable step. */
  setFixed(key: string, fixed: boolean): void {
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
    const root = this.modeler.get<Canvas>('canvas').getRootElement() as DiagramElement | undefined;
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
    await this.modeler.importXML(xml);
    this.fit(this.modeler);
  }

  /** Shows `xml` read-only. */
  async view(xml: string): Promise<void> {
    this.show('view');
    await this.viewer.importXML(xml);
    this.fit(this.viewer);
  }

  hide(): void {
    this.show('none');
  }

  /** The current draft as BPMN XML, including a label that is still being typed. */
  async xml(): Promise<string> {
    const directEditing = this.modeler.get<DirectEditing>('directEditing');
    if (directEditing.isActive()) {
      directEditing.complete();
    }
    const { xml } = await this.modeler.saveXML({ format: true });
    if (xml === undefined) {
      throw new Error('bpmn-js returned no XML');
    }
    return xml;
  }

  /** Marks the elements with problems; ids not in the diagram are ignored. */
  markProblems(elementIds: string[]): void {
    this.clearProblems();
    const canvas = this.modeler.get<Canvas>('canvas');
    const registry = this.modeler.get<ElementRegistry>('elementRegistry');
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
    const element = this.modeler.get<ElementRegistry>('elementRegistry').get(elementId);
    if (!element) {
      return;
    }
    this.modeler.get<Selection>('selection').select(element);
    this.modeler.get<Canvas>('canvas').scrollToElement(element);
  }

  /** The name of an element as shown in the diagram, if it has one. */
  nameOf(elementId: string): string | undefined {
    const element = this.modeler.get<ElementRegistry>('elementRegistry').get(elementId);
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
  if (!TASK_TYPES.has(element.type ?? '')) {
    return undefined;
  }
  const key = element.businessObject?.get?.('flowy:element');
  return { id: element.id, element: typeof key === 'string' && key !== '' ? key : undefined };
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
