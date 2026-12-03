import BpmnModeler from 'bpmn-js/lib/Modeler';
import 'bpmn-js/dist/assets/diagram-js.css';
import 'bpmn-js/dist/assets/bpmn-js.css';
import 'bpmn-js/dist/assets/bpmn-font/css/bpmn.css';
import './style.css';

import { EMPTY_DIAGRAM } from './empty-diagram';
import { messages } from './messages';

function requireElement(id: string): HTMLElement {
  const element = document.getElementById(id);
  if (!element) {
    throw new Error(`Element #${id} is missing in index.html`);
  }
  return element;
}

function showError(text: string): void {
  const error = requireElement('error');
  error.textContent = text;
  error.hidden = false;
}

async function start(): Promise<void> {
  const modeler = new BpmnModeler({ container: requireElement('canvas') });
  try {
    await modeler.importXML(EMPTY_DIAGRAM);
  } catch (reason) {
    console.error('Importing the BPMN diagram failed', reason);
    showError(messages.diagramLoadFailed);
  }
}

void start();
