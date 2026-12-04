import Modeler from 'bpmn-js/lib/Modeler';
import NavigatedViewer from 'bpmn-js/lib/NavigatedViewer';
import type Canvas from 'diagram-js/lib/core/Canvas';
import type ElementRegistry from 'diagram-js/lib/core/ElementRegistry';
import type Selection from 'diagram-js/lib/features/selection/Selection';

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
  ) {
    this.modeler = new Modeler({ container: modelerContainer });
    this.viewer = new NavigatedViewer({ container: viewerContainer });
    this.modeler.on('commandStack.changed', onChange);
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

  private show(mode: 'edit' | 'view' | 'none'): void {
    this.modelerContainer.hidden = mode !== 'edit';
    this.viewerContainer.hidden = mode !== 'view';
  }

  private fit(diagram: Modeler | NavigatedViewer): void {
    diagram.get<Canvas>('canvas').zoom('fit-viewport');
  }
}
