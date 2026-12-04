import 'bpmn-js/dist/assets/diagram-js.css';
import 'bpmn-js/dist/assets/bpmn-js.css';
import 'bpmn-js/dist/assets/bpmn-font/css/bpmn.css';
import './style.css';

import { StoreError, store } from './api/store';
import { App } from './app';
import { requireElement } from './dom';
import { messages } from './messages';

/** Fills every element with `data-message="key"` with that text from messages.ts. */
function applyStaticTexts(): void {
  for (const element of document.querySelectorAll<HTMLElement>('[data-message]')) {
    const text = (messages as Record<string, unknown>)[element.dataset.message ?? ''];
    if (typeof text === 'string') {
      element.textContent = text;
    }
  }
  requireElement<HTMLInputElement>('new-process-name').placeholder = messages.newProcessName;
}

async function start(): Promise<void> {
  applyStaticTexts();
  const me = await store.me();
  const app = new App(me, {
    user: requireElement('user'),
    newProcessButton: requireElement('new-process'),
    newProcessForm: requireElement('new-process-form'),
    newProcessName: requireElement('new-process-name'),
    newProcessCancel: requireElement('new-process-cancel'),
    processList: requireElement('process-list'),
    toolbar: requireElement('toolbar'),
    processName: requireElement('process-name'),
    versionSelect: requireElement('version-select'),
    status: requireElement('status'),
    checkButton: requireElement('check'),
    saveButton: requireElement('save'),
    deployButton: requireElement('deploy'),
    notice: requireElement('notice'),
    empty: requireElement('empty'),
    modeler: requireElement('modeler'),
    viewer: requireElement('viewer'),
    problems: requireElement('problems'),
    problemsTitle: requireElement('problems-title'),
    problemList: requireElement('problem-list'),
  });
  await app.start();
}

start().catch((error: unknown) => {
  console.error('Starting the editor failed', error);
  const text =
    error instanceof StoreError
      ? (messages.errors[error.code] ?? messages.unknownError)
      : messages.unknownError;
  const box = requireElement('startup-error');
  box.textContent = text;
  box.hidden = false;
});
