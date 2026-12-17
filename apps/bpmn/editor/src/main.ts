import 'bpmn-js/dist/assets/diagram-js.css';
import 'bpmn-js/dist/assets/bpmn-js.css';
import 'bpmn-js/dist/assets/bpmn-font/css/bpmn.css';
import './style.css';

import { directory } from './api/directory';
import { store } from './api/store';
import { App, describeError } from './app';
import { avatar, requireElement } from './dom';
import { DeputiesPage } from './features/deputies/deputies-page';
import { DataFieldsPage } from './features/data/data-fields-page';
import { ElementsPage } from './features/elements/elements-page';
import { TagsPage } from './features/tags/tags-page';
import { ConflictsPage } from './features/conflicts/conflicts-page';
import { CredentialsPage } from './features/credentials/credentials-page';
import { ExportsPage } from './features/exports/exports-page';
import { viewFromQuery } from './features/processes/start-link';
import { ApiKeysPage } from './features/api-keys/api-keys-page';
import { TrashPage } from './features/trash/trash-page';
import { InstancePage } from './features/instance/instance-page';
import { InstancesPage } from './features/instances/instances-page';
import { TasksPage } from './features/tasks/tasks-page';
import { RolesPage } from './features/roles/roles-page';
import { AppearancePage, applyAccent, savedAccent } from './features/settings/appearance';
import { WorkingHoursPage } from './features/settings/working-hours';
import { NotificationsPage, registerServiceWorker } from './features/settings/notifications-page';
import { type Language, messages, pickLanguage, useLanguage } from './messages';

/** Fills every element with `data-message="key"` with that text from messages.ts. */
function applyStaticTexts(): void {
  for (const element of document.querySelectorAll<HTMLElement>('[data-message]')) {
    const text = (messages as Record<string, unknown>)[element.dataset.message ?? ''];
    if (typeof text === 'string') {
      element.textContent = text;
    }
  }
  // Icon buttons and groups without visible text are named and get a tooltip (issue #104).
  for (const element of document.querySelectorAll<HTMLElement>('[data-label]')) {
    const text = (messages as Record<string, unknown>)[element.dataset.label ?? ''];
    if (typeof text === 'string') {
      element.setAttribute('aria-label', text);
      element.title = text;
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
  requireElement<HTMLInputElement>('data-field-search').placeholder = messages.dataFieldSearch;
  requireElement<HTMLInputElement>('instance-search').placeholder = messages.searchInstances;
  requireElement<HTMLInputElement>('role-search').placeholder = messages.searchRoles;
  requireElement<HTMLInputElement>('user-search').placeholder = messages.searchUsers;
  requireElement<HTMLInputElement>('new-credential-name').placeholder = messages.credentialName;
  requireElement<HTMLInputElement>('new-credential-key').placeholder = messages.credentialKey;
  requireElement<HTMLInputElement>('new-credential-value').placeholder = messages.credentialValue;
  requireElement<HTMLInputElement>('export-name').placeholder = messages.exportName;
}

/** Views reached from "Mehr"; the bottom bar keeps "Mehr" marked while they are open. */
const MORE_VIEWS = new Set([
  'more',
  'notifications',
  'appearance',
  'elements',
  'data-fields',
  'tags',
  'trash',
  'credentials',
  'exports',
  'conflicts',
  'deputies',
  'api-keys',
  'roles',
  'working-hours',
]);

/** What the router keeps in a history entry (issue #61). */
interface NavigationState {
  /** The view this entry was opened from, with its query. */
  from?: string;
  /** Scroll position of the page when it was left. */
  scroll?: number;
}

/**
 * Switches views. Every element with `data-view` (bottom bar, menu, back
 * buttons) opens that view; the view is kept in the URL hash, so reloading
 * stays there. Tasks are the start page.
 *
 * Links push a history entry that remembers where they came from; the back
 * button of the new view then names that view and returns to it exactly,
 * with its filters and scroll position (issue #61). Without an origin, e.g.
 * after a reload or from a notification, the back button keeps its default.
 */
function setUpNavigation(pages: Record<string, ((params: URLSearchParams) => Promise<void>) | undefined>): void {
  const nav = requireElement('app-nav');
  const views = new Map(
    [
      'tasks',
      'instances',
      'instance',
      'processes',
      'more',
      'notifications',
      'appearance',
      'elements',
      'data-fields',
      'tags',
      'trash',
      'credentials',
      'exports',
      'conflicts',
      'deputies',
      'api-keys',
      'roles',
      'working-hours',
    ].map((name) => [
      name,
      requireElement(`view-${name}`),
    ]),
  );
  history.scrollRestoration = 'manual';
  let current = '';
  const state = (): NavigationState => (history.state as NavigationState | null) ?? {};
  const viewOf = (hash: string): string => hash.split('?')[0] ?? '';
  /** Remembers how far the visible page is scrolled, in its history entry. */
  const remember = (): void => {
    const page = views.get(viewOf(current));
    if (page && !page.hidden) {
      history.replaceState({ ...state(), scroll: page.scrollTop }, '');
    }
  };
  /** The back button of a view names where the user came from. */
  const labelBackButtons = (target: string): void => {
    const from = state().from;
    for (const button of views.get(target)?.querySelectorAll<HTMLButtonElement>('button.back[data-view]') ?? []) {
      button.dataset.defaultLabel ??= button.textContent;
      const name = from ? messages.viewNames[viewOf(from)] : undefined;
      button.textContent = name ? messages.backTo(name) : button.dataset.defaultLabel;
    }
  };
  const show = (hash: string): void => {
    const [view = '', query = ''] = hash.split('?');
    const target = views.has(view) && (view !== 'roles' || pages.roles) ? view : 'tasks';
    for (const [name, element] of views) {
      element.hidden = name !== target;
    }
    for (const button of nav.querySelectorAll<HTMLButtonElement>('button[data-view]')) {
      const isCurrent =
        button.dataset.view === target ||
        (button.dataset.view === 'more' && MORE_VIEWS.has(target)) ||
        (button.dataset.view === 'instances' && target === 'instance');
      if (isCurrent) {
        button.setAttribute('aria-current', 'page');
      } else {
        button.removeAttribute('aria-current');
      }
    }
    const normalized = target === view && query !== '' ? `${target}?${query}` : target;
    history.replaceState(history.state, '', `#${normalized}`);
    current = normalized;
    labelBackButtons(target);
    const page = views.get(target);
    const scroll = state().scroll;
    if (page) {
      page.scrollTop = 0;
    }
    void (pages[target]?.(new URLSearchParams(query)) ?? Promise.resolve()).then(() => {
      // Back where the user left: after the content is loaded, so the page is long enough again.
      if (page && scroll !== undefined && current === normalized) {
        page.scrollTop = scroll;
      }
    });
  };
  nav.hidden = false;
  // Before any in-app navigation: keep the scroll position of the page being left.
  document.addEventListener(
    'click',
    (event) => {
      const trigger = (event.target as Element | null)?.closest('a[href^="#"], button[data-view]');
      if (!trigger) {
        return;
      }
      // A back button returns to the entry it came from, with filters and scroll position.
      if (trigger.matches('button.back[data-view]') && state().from !== undefined) {
        event.stopPropagation();
        history.back();
        return;
      }
      remember();
    },
    true,
  );
  for (const button of document.querySelectorAll<HTMLButtonElement>('button[data-view]')) {
    // Admin pages: without a page the menu leaves them out.
    const view = button.dataset.view ?? '';
    if (['roles', 'credentials', 'exports', 'conflicts', 'working-hours'].includes(view)) {
      button.hidden = pages[view] === undefined;
    }
    button.addEventListener('click', () => {
      // Buttons reuse the entry for another view: nothing of the old view carries over.
      history.replaceState(null, '');
      show(button.dataset.view ?? 'tasks');
    });
  }
  // Links and the browser's back button change the hash.
  window.addEventListener('hashchange', () => {
    const previous = current;
    if (history.state === null && previous !== '') {
      // A link opened a new entry: it remembers where it came from.
      history.replaceState({ from: previous } satisfies NavigationState, '');
    }
    show(location.hash.slice(1));
  });
  show(location.hash.slice(1));
}

/** Shows flowy in `language`: its texts, formats and the page's `lang`. */
function speak(language: Language): void {
  useLanguage(language);
  document.documentElement.lang = language;
  applyStaticTexts();
}

async function start(): Promise<void> {
  // The browser's language until the person's pick is known, so even an error on start reads right.
  speak(pickLanguage(null, navigator.languages));
  // A link from outside names the flow in the query, which survives the login (issue #143).
  const linked = viewFromQuery(location.search);
  if (linked !== null) {
    history.replaceState(null, '', `${location.pathname}#${linked}`);
  }
  const me = await directory.me();
  speak(pickLanguage(me.language, navigator.languages));
  const app = new App(me, {
    user: requireElement('user'),
    newProcessButton: requireElement('new-process'),
    newProcessForm: requireElement('new-process-form'),
    newProcessName: requireElement('new-process-name'),
    newProcessOwner: requireElement('new-process-owner'),
    newProcessCancel: requireElement('new-process-cancel'),
    noRoleHint: requireElement('no-role-hint'),
    importButton: requireElement('import-process'),
    exportAllButton: requireElement('export-all'),
    importForm: {
      form: requireElement('import-form'),
      file: requireElement('import-file'),
      title: requireElement('import-title'),
      name: requireElement('import-name'),
      owner: requireElement('import-owner'),
      mappings: requireElement('import-mappings'),
      cancel: requireElement('import-cancel'),
    },
    downloadButton: requireElement('download-bpmn'),
    processList: requireElement('process-list'),
    layout: requireElement('view-processes'),
    backToList: requireElement('back-to-list'),
    desktopHint: requireElement('desktop-hint'),
    toolbar: requireElement('toolbar'),
    processName: requireElement('process-name'),
    processDescription: requireElement('process-description'),
    descriptionForm: requireElement('description-form'),
    descriptionInput: requireElement('description-input'),
    discardButton: requireElement('discard'),
    startForm: requireElement('start-form'),
    startName: requireElement('start-name'),
    startCancel: requireElement('start-cancel'),
    ownerLabel: requireElement('owner-label'),
    lockBadge: requireElement('lock-badge'),
    settingsToggle: requireElement('flow-settings-toggle'),
    settings: requireElement('flow-settings'),
    flowsSidebar: requireElement('flows-sidebar'),
    flowsPin: requireElement('flows-pin'),
    flowsEdge: requireElement('flows-edge'),
    flowsOpen: requireElement('flows-open'),
    panelPin: requireElement('panel-pin'),
    panelEdge: requireElement('panel-edge'),
    renameForm: requireElement('rename-form'),
    renameInput: requireElement('rename-input'),
    visibilityPublic: requireElement('visibility-public'),
    documentationOnly: requireElement('documentation-only'),
    documentationBadge: requireElement('documentation-badge'),
    visibilityLocked: requireElement('visibility-locked'),
    visibilitySecret: requireElement('visibility-secret'),
    deleteHint: requireElement('delete-hint'),
    readOnlyHint: requireElement('read-only-hint'),
    newProcessVisibility: requireElement('new-process-visibility'),
    ownerField: requireElement('owner-field'),
    ownerSelect: requireElement('owner-select'),
    versionSwitch: requireElement('version-switch'),
    viewDraft: requireElement('view-draft'),
    viewLatest: requireElement('view-latest'),
    viewLatestText: requireElement('view-latest-text'),
    versionHistory: requireElement('version-history'),
    modeSwitch: requireElement('mode-switch'),
    modeDiagram: requireElement('mode-diagram'),
    modeData: requireElement('mode-data'),
    dataView: requireElement('data-view'),
    durationBar: requireElement('duration-bar'),
    taskDuration: requireElement('task-duration'),
    taskDurationUnit: requireElement('task-duration-unit'),
    durationOwn: requireElement('duration-own'),
    durationHint: requireElement('duration-hint'),
    durationDerived: requireElement('duration-derived'),
    taskAverage: requireElement('task-average'),
    flowDuration: requireElement('flow-duration'),
    flowAverage: requireElement('flow-average'),
    status: requireElement('status'),
    arrangeButton: requireElement('arrange'),
    checkButton: requireElement('check'),
    saveButton: requireElement('save'),
    deployButton: requireElement('deploy'),
    deleteButton: requireElement('delete'),
    startButton: requireElement('start-instance'),
    instancesButton: requireElement('process-instances'),
    laneBar: requireElement('lane-bar'),
    laneRoleSelect: requireElement('lane-role'),
    taskBar: requireElement('task-bar'),
    taskDataBar: requireElement('task-data'),
    automationBar: requireElement('automation-bar'),
    callBar: requireElement('call-bar'),
    infoBar: requireElement('info-bar'),
    selectionBar: requireElement('selection-bar'),
    selectionHint: requireElement('selection-hint'),
    panelsToggle: requireElement('panels-toggle'),
    filterTags: requireElement('filter-tags'),
    flowTags: requireElement('flow-tags'),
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
  // Hours of durations turn into days with the working day (issue #151).
  void store
    .getWorkingHours()
    .then((hours) => app.setDayMinutes(hours.dayMinutes))
    .catch((error: unknown) => console.warn('working hours not loaded, 8 hours a day', error));
  const workingHoursPage = me.isAdmin
    ? new WorkingHoursPage(
        {
          form: requireElement('working-hours-form'),
          start: requireElement('working-hours-start'),
          end: requireElement('working-hours-end'),
          notice: requireElement('working-hours-notice'),
        },
        { get: store.getWorkingHours, set: store.setWorkingHours },
        (hours) => app.setDayMinutes(hours.dayMinutes),
        describeError,
      )
    : undefined;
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
          roleSearch: requireElement('role-search'),
          roleList: requireElement('role-list'),
          userSearch: requireElement('user-search'),
          userList: requireElement('user-list'),
          userDetail: requireElement('user-detail'),
          userDetailName: requireElement('user-detail-name'),
          userDetailMeta: requireElement('user-detail-meta'),
          userDetailClose: requireElement('user-detail-close'),
          userSupervisor: requireElement('user-supervisor'),
          userRoles: requireElement('user-roles'),
          userAddRole: requireElement('user-add-role'),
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
  const dataFieldsPage = new DataFieldsPage(
    me,
    {
      formSlot: requireElement('new-data-field'),
      search: requireElement('data-field-search'),
      list: requireElement('data-field-list'),
      notice: requireElement('data-fields-notice'),
    },
    describeError,
  );
  const tagsPage = new TagsPage(
    me,
    { list: requireElement('tag-list'), notice: requireElement('tags-notice') },
    describeError,
  );
  const credentialsPage = me.isAdmin
    ? new CredentialsPage(
        {
          form: requireElement('new-credential-form'),
          name: requireElement('new-credential-name'),
          key: requireElement('new-credential-key'),
          value: requireElement('new-credential-value'),
          list: requireElement('credential-list'),
          notice: requireElement('credentials-notice'),
        },
        describeError,
      )
    : undefined;
  const exportsPage = me.isAdmin
    ? new ExportsPage(
        {
          form: requireElement('new-export-form'),
          name: requireElement('export-name'),
          credential: requireElement('export-credential'),
          page: requireElement('export-page'),
          language: requireElement('export-language'),
          database: requireElement('export-database'),
          noCredential: requireElement('export-no-credential'),
          list: requireElement('export-list'),
          missing: requireElement('missing-diagrams'),
          missingText: requireElement('missing-diagrams-text'),
          draw: requireElement('draw-diagrams'),
          notice: requireElement('exports-notice'),
        },
        describeError,
      )
    : undefined;
  const apiKeysPage = new ApiKeysPage(
    me,
    {
      form: requireElement('new-api-key-form'),
      name: requireElement('api-key-name'),
      scopes: requireElement('api-key-scopes'),
      expiry: requireElement('api-key-expiry'),
      expiryDay: requireElement('api-key-day'),
      secretBox: requireElement('api-key-secret-box'),
      secret: requireElement('api-key-secret'),
      mcp: requireElement('api-key-mcp'),
      copy: requireElement('api-key-copy'),
      done: requireElement('api-key-done'),
      all: requireElement('api-keys-all'),
      allRow: requireElement('api-keys-all-row'),
      list: requireElement('api-key-list'),
      notice: requireElement('api-keys-notice'),
    },
    describeError,
  );
  const conflictsPage = me.isAdmin
    ? new ConflictsPage(
        {
          list: requireElement('conflict-list'),
          notice: requireElement('conflicts-notice'),
          badges: [requireElement('conflicts-nav-badge'), requireElement('conflicts-menu-badge')],
        },
        describeError,
      )
    : undefined;
  void conflictsPage?.refreshBadges();
  const trashPage = new TrashPage(
    me,
    {
      list: requireElement('trash-list'),
      notice: requireElement('trash-notice'),
      cleanupSection: requireElement('cleanup-section'),
      cleanupForm: requireElement('cleanup-form'),
      cleanupMonths: requireElement('cleanup-months'),
      cleanupCount: requireElement('cleanup-count'),
      cleanupSubmit: requireElement('cleanup-submit'),
    },
    describeError,
  );
  const tasksPage = new TasksPage(
    {
      taskList: requireElement('task-list'),
      filter: requireElement('task-filter'),
      upcomingList: requireElement('upcoming-list'),
      notice: requireElement('tasks-notice'),
    },
    describeError,
    { id: me.userId, name: me.name ?? me.userId },
  );
  const instancesPage = new InstancesPage(
    {
      scope: requireElement('instance-scope'),
      status: requireElement('instance-status'),
      search: requireElement('instance-search'),
      flow: requireElement('instance-flow'),
      version: requireElement('instance-version'),
      summary: requireElement('instance-summary'),
      list: requireElement('instance-list'),
      more: requireElement('instance-more'),
      notice: requireElement('instances-notice'),
    },
    describeError,
  );
  const instancePage = new InstancePage(
    {
      title: requireElement('instance-title'),
      meta: requireElement('instance-meta'),
      flow: requireElement('instance-flow-link'),
      rename: requireElement('instance-rename'),
      renameForm: requireElement('instance-rename-form'),
      renameInput: requireElement('instance-rename-input'),
      renameCancel: requireElement('instance-rename-cancel'),
      parent: requireElement('instance-parent'),
      status: requireElement('instance-state'),
      diagram: requireElement('instance-diagram'),
      open: requireElement('instance-open'),
      data: requireElement('instance-data'),
      dataSection: requireElement('instance-data-section'),
      documents: requireElement('instance-documents'),
      documentsSection: requireElement('instance-documents-section'),
      history: requireElement('instance-history'),
      notice: requireElement('instance-notice'),
      end: requireElement('instance-end'),
      endForm: requireElement('instance-end-form'),
      endComment: requireElement('instance-end-comment'),
      endConfirm: requireElement('instance-end-confirm'),
      endKeep: requireElement('instance-end-keep'),
      remove: requireElement('instance-delete'),
    },
    describeError,
    me.userId,
  );
  requireElement('more-user').textContent = me.name ?? me.email ?? me.userId;
  const userAvatar = requireElement('user-avatar');
  userAvatar.replaceWith(Object.assign(avatar(me.userId, me.name ?? me.email ?? me.userId), { id: 'user-avatar' }));
  const notificationsPage = new NotificationsPage(
    {
      notice: requireElement('notifications-notice'),
      deviceState: requireElement('push-device-state'),
      iosHint: requireElement('push-ios-hint'),
      deviceToggle: requireElement('push-device-toggle'),
      pushEnabled: requireElement('push-enabled'),
      mailOff: requireElement('mail-off'),
      mailDigest: requireElement('mail-digest'),
      mailDigestLabel: requireElement('mail-digest-label'),
      mailHint: requireElement('mail-hint'),
      testButton: requireElement('notify-test'),
    },
    describeError,
  );
  const appearancePage = new AppearancePage(
    { list: requireElement('accent-list'), languages: requireElement('language-list') },
    {
      picked: me.language,
      pick: async (language) => {
        try {
          await directory.setLanguage(language);
          // Every text follows at once; views built before keep theirs until rebuilt.
          location.reload();
        } catch (error) {
          console.error('Picking the language failed', error);
          window.alert(describeError(error));
        }
      },
    },
  );
  setUpNavigation({
    tasks: (params) => tasksPage.show(params),
    instances: (params) => instancesPage.show(params),
    instance: (params) => instancePage.show(params),
    processes: async (params) => {
      // A flow that became secret may have left calls behind.
      void conflictsPage?.refreshBadges();
      await app.refreshCatalog();
      // `id` opens a flow, e.g. from an instance (issue #83).
      const id = params.get('id');
      if (id !== null) {
        await app.openById(id, params.has('start'));
      }
    },
    more: conflictsPage && (() => conflictsPage.refreshBadges()),
    conflicts: conflictsPage && (() => conflictsPage.show()),
    elements: () => elementsPage.show(),
    'data-fields': () => dataFieldsPage.show(),
    tags: () => tagsPage.show(),
    trash: () => trashPage.show(),
    credentials: credentialsPage && (() => credentialsPage.show()),
    exports: exportsPage && (() => exportsPage.show()),
    deputies: () => deputiesPage.show(),
    'api-keys': () => apiKeysPage.show(),
    roles: rolesPage && (() => rolesPage.show()),
    notifications: () => notificationsPage.show(),
    appearance: () => appearancePage.show(),
    'working-hours': workingHoursPage && (() => workingHoursPage.show()),
  });
}

applyAccent(savedAccent());
registerServiceWorker();

start().catch((error: unknown) => {
  console.error('Starting the editor failed', error);
  const box = requireElement('startup-error');
  box.textContent = describeError(error);
  box.hidden = false;
});
