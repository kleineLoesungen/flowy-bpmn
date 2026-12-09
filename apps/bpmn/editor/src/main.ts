import 'bpmn-js/dist/assets/diagram-js.css';
import 'bpmn-js/dist/assets/bpmn-js.css';
import 'bpmn-js/dist/assets/bpmn-font/css/bpmn.css';
import './style.css';

import { directory } from './api/directory';
import { App, describeError } from './app';
import { requireElement } from './dom';
import { DeputiesPage } from './features/deputies/deputies-page';
import { ElementsPage } from './features/elements/elements-page';
import { TasksPage } from './features/tasks/tasks-page';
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
  requireElement<HTMLInputElement>('process-search').placeholder = messages.searchProcesses;
  requireElement<HTMLInputElement>('new-element-name').placeholder = messages.elementName;
  requireElement<HTMLInputElement>('new-element-description').placeholder = messages.elementDescription;
  requireElement<HTMLInputElement>('catalog-name').placeholder = messages.elementName;
  requireElement<HTMLInputElement>('catalog-key').placeholder = messages.roleKey;
  requireElement<HTMLInputElement>('catalog-description').placeholder = messages.elementDescription;
  requireElement<HTMLInputElement>('catalog-search').placeholder = messages.searchElements;
}

/** Switches between processes, tasks, elements, deputies and (for admins) the roles page. */
function setUpNavigation(
  app: App,
  tasksPage: TasksPage,
  elementsPage: ElementsPage,
  deputiesPage: DeputiesPage,
  rolesPage: RolesPage | undefined,
): void {
  const nav = requireElement('app-nav');
  const views: Record<string, HTMLElement> = {
    processes: requireElement('view-processes'),
    tasks: requireElement('view-tasks'),
    elements: requireElement('view-elements'),
    deputies: requireElement('view-deputies'),
    roles: requireElement('view-roles'),
  };
  nav.hidden = false;
  for (const button of nav.querySelectorAll<HTMLButtonElement>('button[data-view]')) {
    const view = button.dataset.view ?? 'processes';
    if (view === 'roles') {
      button.hidden = rolesPage === undefined;
    }
    button.addEventListener('click', () => {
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
        void rolesPage?.show();
      } else if (view === 'deputies') {
        void deputiesPage.show();
      } else if (view === 'tasks') {
        void tasksPage.show();
      } else if (view === 'elements') {
        void elementsPage.show();
      } else {
        void app.refreshCatalog();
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
    startButton: requireElement('start-instance'),
    laneBar: requireElement('lane-bar'),
    laneRoleSelect: requireElement('lane-role'),
    taskBar: requireElement('task-bar'),
    taskElementSelect: requireElement('task-element'),
    newElementButton: requireElement('new-element'),
    newElementForm: requireElement('new-element-form'),
    newElementName: requireElement('new-element-name'),
    newElementDescription: requireElement('new-element-description'),
    newElementCancel: requireElement('new-element-cancel'),
    processSearch: requireElement('process-search'),
    roleFilter: requireElement('filter-role'),
    notice: requireElement('notice'),
    empty: requireElement('empty'),
    modeler: requireElement('modeler'),
    viewer: requireElement('viewer'),
    problems: requireElement('problems'),
    problemsTitle: requireElement('problems-title'),
    problemList: requireElement('problem-list'),
  });
  await app.start();
  const deputiesPage = new DeputiesPage(
    me,
    {
      supervisorInfo: requireElement('supervisor-info'),
      form: requireElement('new-deputy-form'),
      person: requireElement('deputy-person'),
      from: requireElement('deputy-from'),
      until: requireElement('deputy-until'),
      list: requireElement('deputy-list'),
      notice: requireElement('deputies-notice'),
    },
    describeError,
  );
  const rolesPage = me.isAdmin
    ? new RolesPage(
        {
          newRoleForm: requireElement('new-role-form'),
          newRoleName: requireElement('new-role-name'),
          newRoleKey: requireElement('new-role-key'),
          roleList: requireElement('role-list'),
          userTable: requireElement('user-table'),
          notice: requireElement('roles-notice'),
        },
        describeError,
      )
    : undefined;
  const elementsPage = new ElementsPage(
    me,
    {
      form: requireElement('new-catalog-element-form'),
      name: requireElement('catalog-name'),
      key: requireElement('catalog-key'),
      description: requireElement('catalog-description'),
      search: requireElement('catalog-search'),
      list: requireElement('element-list'),
      notice: requireElement('elements-notice'),
    },
    describeError,
  );
  const tasksPage = new TasksPage(
    {
      taskList: requireElement('task-list'),
      instanceList: requireElement('instance-list'),
      notice: requireElement('tasks-notice'),
    },
    describeError,
  );
  setUpNavigation(app, tasksPage, elementsPage, deputiesPage, rolesPage);
}

start().catch((error: unknown) => {
  console.error('Starting the editor failed', error);
  const box = requireElement('startup-error');
  box.textContent = describeError(error);
  box.hidden = false;
});
