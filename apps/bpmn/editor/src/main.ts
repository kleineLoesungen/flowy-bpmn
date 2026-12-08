import 'bpmn-js/dist/assets/diagram-js.css';
import 'bpmn-js/dist/assets/bpmn-js.css';
import 'bpmn-js/dist/assets/bpmn-font/css/bpmn.css';
import './style.css';

import { directory } from './api/directory';
import { App, describeError } from './app';
import { requireElement } from './dom';
import { RolesPage } from './features/roles/roles-page';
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
  requireElement<HTMLInputElement>('new-role-name').placeholder = messages.roleName;
  requireElement<HTMLInputElement>('new-role-key').placeholder = messages.roleKey;
}

/** Switches between the process view and the admin roles page. */
function setUpNavigation(app: App, rolesPage: RolesPage): void {
  const nav = requireElement('app-nav');
  const views: Record<string, HTMLElement> = {
    processes: requireElement('view-processes'),
    roles: requireElement('view-roles'),
  };
  nav.hidden = false;
  for (const button of nav.querySelectorAll<HTMLButtonElement>('button[data-view]')) {
    button.addEventListener('click', () => {
      const view = button.dataset.view ?? 'processes';
      for (const [name, element] of Object.entries(views)) {
        element.hidden = name !== view;
      }
      for (const other of nav.querySelectorAll('button[data-view]')) {
        if (other === button) {
          other.setAttribute('aria-current', 'page');
        } else {
          other.removeAttribute('aria-current');
        }
      }
      if (view === 'roles') {
        void rolesPage.show();
      } else {
        void app.refreshRoles();
      }
    });
  }
}

async function start(): Promise<void> {
  applyStaticTexts();
  const me = await directory.me();
  const app = new App(me, {
    user: requireElement('user'),
    newProcessButton: requireElement('new-process'),
    newProcessForm: requireElement('new-process-form'),
    newProcessName: requireElement('new-process-name'),
    newProcessOwner: requireElement('new-process-owner'),
    newProcessCancel: requireElement('new-process-cancel'),
    noRoleHint: requireElement('no-role-hint'),
    processList: requireElement('process-list'),
    toolbar: requireElement('toolbar'),
    processName: requireElement('process-name'),
    ownerLabel: requireElement('owner-label'),
    ownerField: requireElement('owner-field'),
    ownerSelect: requireElement('owner-select'),
    versionSelect: requireElement('version-select'),
    status: requireElement('status'),
    checkButton: requireElement('check'),
    saveButton: requireElement('save'),
    deployButton: requireElement('deploy'),
    deleteButton: requireElement('delete'),
    laneBar: requireElement('lane-bar'),
    laneRoleSelect: requireElement('lane-role'),
    notice: requireElement('notice'),
    empty: requireElement('empty'),
    modeler: requireElement('modeler'),
    viewer: requireElement('viewer'),
    problems: requireElement('problems'),
    problemsTitle: requireElement('problems-title'),
    problemList: requireElement('problem-list'),
  });
  await app.start();
  if (me.isAdmin) {
    setUpNavigation(
      app,
      new RolesPage(
        {
          newRoleForm: requireElement('new-role-form'),
          newRoleName: requireElement('new-role-name'),
          newRoleKey: requireElement('new-role-key'),
          roleList: requireElement('role-list'),
          userTable: requireElement('user-table'),
          notice: requireElement('roles-notice'),
        },
        describeError,
      ),
    );
  }
}

start().catch((error: unknown) => {
  console.error('Starting the editor failed', error);
  const box = requireElement('startup-error');
  box.textContent = describeError(error);
  box.hidden = false;
});
