import Modeler from 'bpmn-js/lib/Modeler';
import NavigatedViewer from 'bpmn-js/lib/NavigatedViewer';
import type Canvas from 'diagram-js/lib/core/Canvas';
import type ElementRegistry from 'diagram-js/lib/core/ElementRegistry';
import type Selection from 'diagram-js/lib/features/selection/Selection';
import type Modeling from 'bpmn-js/lib/features/modeling/Modeling';

import { allowedElementsModule } from './allowed-elements';
import { flowyModdle } from './flowy-moddle';

/** A selected lane with the key of its role or its performer, if it has one. */
export interface LaneSelection {
  id: string;
  role: string | undefined;
  /** Set instead of a role, e.g. `creator-supervisor` (ADR 10). */
  performer: string | undefined;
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
  ) {
    const moddleExtensions = { flowy: flowyModdle };
    this.modeler = new Modeler({
      container: modelerContainer,
      moddleExtensions,
      additionalModules: [allowedElementsModule],
    });
    this.viewer = new NavigatedViewer({ container: viewerContainer, moddleExtensions });
    this.modeler.on('commandStack.changed', onChange);
    this.modeler.on('selection.changed', (event: { newSelection: DiagramElement[] }) => {
      const [only, ...others] = event.newSelection;
      onLaneSelected(only && others.length === 0 ? laneOf(only) : undefined);
    });
    // The role picker shows the lane's current role, also after undo or a rename.
    this.modeler.on('elements.changed', () => {
      const selected = this.modeler.get<Selection>('selection').get();
      const [only, ...others] = selected as DiagramElement[];
      onLaneSelected(only && others.length === 0 ? laneOf(only) : undefined);
    });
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

  private fit(diagram: Modeler | NavigatedViewer): void {
    diagram.get<Canvas>('canvas').zoom('fit-viewport');
  }
}

/** The part of a diagram element read here. */
interface DiagramElement {
  id: string;
  type?: string;
  businessObject?: { get?: (name: string) => unknown };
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
