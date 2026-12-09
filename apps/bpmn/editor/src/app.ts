import { type Me, type Role, directory } from './api/directory';
import { engine } from './api/engine';
import { ApiError } from './api/http';
import { type Element, type Problem, type Process, type VersionSummary, problemsOf, store } from './api/store';
import { create, formatDateTime, formatTime } from './dom';
import { emptyDiagram } from './empty-diagram';
import { Diagram, type LaneSelection, type TaskSelection } from './features/diagram/diagram';
import { CREATOR_SUPERVISOR } from './features/diagram/flowy-moddle';
import { ProblemPanel } from './features/problems/problem-panel';
import { ProcessList } from './features/processes/process-list';
import { keyFromName } from './features/roles/roles-page';
import { messages } from './messages';

/** Elements of index.html the app works with. */
export interface Ui {
  user: HTMLElement;
  newProcessButton: HTMLButtonElement;
  newProcessForm: HTMLFormElement;
  newProcessName: HTMLInputElement;
  newProcessOwner: HTMLSelectElement;
  newProcessCancel: HTMLButtonElement;
  noRoleHint: HTMLElement;
  processList: HTMLElement;
  toolbar: HTMLElement;
  processName: HTMLElement;
  ownerLabel: HTMLElement;
  ownerField: HTMLElement;
  ownerSelect: HTMLSelectElement;
  versionSelect: HTMLSelectElement;
  status: HTMLElement;
  checkButton: HTMLButtonElement;
  saveButton: HTMLButtonElement;
  deployButton: HTMLButtonElement;
  deleteButton: HTMLButtonElement;
  startButton: HTMLButtonElement;
  laneBar: HTMLElement;
  laneRoleSelect: HTMLSelectElement;
  taskBar: HTMLElement;
  taskElementSelect: HTMLSelectElement;
  newElementButton: HTMLButtonElement;
  newElementForm: HTMLFormElement;
  newElementName: HTMLInputElement;
  newElementDescription: HTMLInputElement;
  newElementCancel: HTMLButtonElement;
  processSearch: HTMLInputElement;
  roleFilter: HTMLSelectElement;
  notice: HTMLElement;
  empty: HTMLElement;
  modeler: HTMLElement;
  viewer: HTMLElement;
  problems: HTMLElement;
  problemsTitle: HTMLElement;
  problemList: HTMLElement;
}

/** Marks performer values in the lane picker; role keys cannot contain a colon. */
const PERFORMER_PREFIX = 'performer:';

/** What is shown of the open process: the editable draft or a deployed version. */
type View = { kind: 'draft' } | { kind: 'version'; number: number } | { kind: 'none' };

interface OpenProcess {
  process: Process;
  versions: VersionSummary[];
  view: View;
}

type NoticeKind = 'info' | 'success' | 'error';

/** The editor application: process list, diagram, toolbar and problems. */
export class App {
  private readonly diagram: Diagram;
  private readonly processList: ProcessList;
  private readonly problemPanel: ProblemPanel;
  private processes: Process[] = [];
  /** All roles, `everyone` first: for names, the owner and the lane picker. */
  private roles: Role[] = [];
  private open: OpenProcess | undefined;
  private dirty = false;
  /** The lane whose role the lane picker shows. */
  private selectedLane: LaneSelection | undefined;
  /** The catalog, sorted by name: for the task picker and the filter. */
  private elements: Element[] = [];
  /** The task whose element the task picker shows. */
  private selectedTask: TaskSelection | undefined;

  constructor(
    private readonly me: Me,
    private readonly ui: Ui,
  ) {
    this.diagram = new Diagram(
      ui.modeler,
      ui.viewer,
      () => this.setDirty(true),
      (lane) => this.showLanePicker(lane),
      (task) => this.showTaskPicker(task),
    );
    this.processList = new ProcessList(ui.processList, (id) => void this.run(() => this.openProcess(id)));
    this.problemPanel = new ProblemPanel(ui.problems, ui.problemsTitle, ui.problemList, (id) =>
      this.diagram.focus(id),
    );
  }

  async start(): Promise<void> {
    this.ui.user.textContent = this.me.name ?? this.me.email ?? this.me.userId;
    this.bindEvents();
    await this.run(async () => {
      await this.loadRoles();
      await this.loadElements();
      await this.loadProcesses();
    });
  }

  /** Reloads roles and catalog, e.g. after they were changed on another page. */
  async refreshCatalog(): Promise<void> {
    await this.run(async () => {
      await this.loadRoles();
      await this.loadElements();
      this.renderToolbar();
      this.renderFilters();
      this.renderProcessList();
    });
  }

  private async loadElements(): Promise<void> {
    this.elements = await store.listElements();
    this.renderFilters();
  }

  private async loadRoles(): Promise<void> {
    this.roles = await directory.listRoles();
    const mayCreate = this.ownableRoles().length > 0;
    this.ui.newProcessButton.hidden = !mayCreate || !this.ui.newProcessForm.hidden;
    this.ui.noRoleHint.hidden = mayCreate;
  }

  private bindEvents(): void {
    const { ui } = this;
    ui.newProcessButton.addEventListener('click', () => this.toggleNewProcessForm(true));
    ui.newProcessCancel.addEventListener('click', () => this.toggleNewProcessForm(false));
    ui.newProcessForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.createProcess(ui.newProcessName.value, ui.newProcessOwner.value));
    });
    ui.deleteButton.addEventListener('click', () => void this.run(() => this.removeProcess()));
    ui.startButton.addEventListener('click', () => void this.run(() => this.startInstance()));
    ui.ownerSelect.addEventListener('change', () => void this.run(() => this.changeOwner(ui.ownerSelect.value)));
    ui.laneRoleSelect.addEventListener('change', () => this.assignLaneRole(ui.laneRoleSelect.value));
    ui.taskElementSelect.addEventListener('change', () => this.assignTaskElement(ui.taskElementSelect.value));
    ui.newElementButton.addEventListener('click', () => this.toggleNewElementForm(true));
    ui.newElementCancel.addEventListener('click', () => this.toggleNewElementForm(false));
    ui.newElementForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.createElementForTask());
    });
    for (const filter of [ui.processSearch, ui.roleFilter]) {
      filter.addEventListener('input', () => this.renderProcessList());
    }
    ui.versionSelect.addEventListener('change', () => void this.run(() => this.switchView()));
    ui.checkButton.addEventListener('click', () => void this.run(() => this.check()));
    ui.saveButton.addEventListener('click', () => void this.run(() => this.save()));
    ui.deployButton.addEventListener('click', () => void this.run(() => this.deploy()));
    // Capture phase: bpmn-js stops key events while an element or label is being edited.
    document.addEventListener(
      'keydown',
      (event) => {
        if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 's' && this.isEditing()) {
          event.preventDefault();
          void this.run(() => this.save());
        }
      },
      { capture: true },
    );
    window.addEventListener('beforeunload', (event) => {
      if (this.dirty) {
        event.preventDefault();
      }
    });
  }

  private async loadProcesses(): Promise<void> {
    this.processes = await store.listProcesses();
    this.renderProcessList();
  }

  private async createProcess(name: string, ownerRole: string): Promise<void> {
    if (!this.confirmDiscard()) {
      return;
    }
    const process = await store.createProcess(name.trim(), ownerRole);
    this.toggleNewProcessForm(false);
    await this.loadProcesses();
    await this.openProcess(process.id);
  }

  private async openProcess(processId: string): Promise<void> {
    if (this.open?.process.id !== processId && !this.confirmDiscard()) {
      return;
    }
    const process = this.processes.find((candidate) => candidate.id === processId);
    if (!process) {
      return;
    }
    const versions = await store.listVersions(processId);
    const latest = versions.at(-1);
    const view: View = process.canEdit
      ? { kind: 'draft' }
      : latest
        ? { kind: 'version', number: latest.number }
        : { kind: 'none' };
    this.open = { process, versions, view };
    this.renderProcessList();
    await this.showView();
  }

  private async switchView(): Promise<void> {
    if (!this.open) {
      return;
    }
    const value = this.ui.versionSelect.value;
    const next: View = value === 'draft' ? { kind: 'draft' } : { kind: 'version', number: Number(value) };
    if (this.open.view.kind === 'draft' && next.kind !== 'draft' && !this.confirmDiscard()) {
      this.ui.versionSelect.value = 'draft';
      return;
    }
    this.open.view = next;
    await this.showView();
  }

  /** Loads and shows what the current view asks for. */
  private async showView(): Promise<void> {
    const open = this.open;
    if (!open) {
      return;
    }
    this.hideNotice();
    this.problemPanel.hide();
    this.showLanePicker(undefined);
    this.showTaskPicker(undefined);
    this.ui.empty.hidden = true;

    if (open.view.kind === 'draft') {
      const xml = await this.draftOrStartingPoint(open);
      await this.diagram.edit(xml);
      this.setDirty(false);
    } else if (open.view.kind === 'version') {
      const version = await store.getVersion(open.process.id, open.view.number);
      await this.diagram.view(version.xml);
      this.setDirty(false);
      this.showNotice('info', messages.readOnly);
    } else {
      this.diagram.hide();
      this.showNotice('info', messages.noVersionYet);
    }
    this.renderToolbar();
  }

  /** The saved draft, else the latest version, else an empty process. */
  private async draftOrStartingPoint(open: OpenProcess): Promise<string> {
    const draft = await store.getDraft(open.process.id);
    if (draft !== null) {
      return draft;
    }
    const latest = open.versions.at(-1);
    if (latest) {
      return (await store.getVersion(open.process.id, latest.number)).xml;
    }
    const owner = open.process.ownerRole;
    return emptyDiagram(
      open.process.name,
      owner === null ? undefined : { key: owner, name: this.roleName(owner) },
    );
  }

  /**
   * Deletes a process that was never deployed, archives a deployed one.
   * Asks first, with the consequence spelled out.
   */
  private async removeProcess(): Promise<void> {
    const open = this.open;
    if (!open?.process.canEdit) {
      return;
    }
    const deployed = open.process.latestVersion !== null;
    const question = deployed
      ? messages.confirmArchive(open.process.name)
      : messages.confirmDelete(open.process.name);
    if (!window.confirm(question)) {
      return;
    }
    const { outcome } = await store.removeProcess(open.process.id);
    this.dirty = false;
    this.open = undefined;
    this.diagram.hide();
    this.clearProblems();
    this.showLanePicker(undefined);
    this.showTaskPicker(undefined);
    this.renderToolbar();
    this.ui.empty.hidden = false;
    await this.loadProcesses();
    this.showNotice(
      'success',
      outcome === 'archived' ? messages.archived(open.process.name) : messages.deleted(open.process.name),
    );
  }

  /** Shows the role picker for a selected lane while editing; hides it otherwise. */
  private showLanePicker(lane: LaneSelection | undefined): void {
    this.selectedLane = this.isEditing() ? lane : undefined;
    const { laneBar, laneRoleSelect } = this.ui;
    laneBar.hidden = this.selectedLane === undefined;
    if (!this.selectedLane) {
      return;
    }
    const choose = create('option', { text: messages.chooseLaneAssignee });
    choose.value = '';
    choose.disabled = true;
    const roleOptions = this.roles.map((role) => {
      const option = create('option', { text: this.roleName(role.key) });
      option.value = role.key;
      return option;
    });
    const { role, performer } = this.selectedLane;
    // A role that no longer exists stays visible, so the lane does not silently change.
    if (role !== undefined && !this.roles.some((candidate) => candidate.key === role)) {
      const missing = create('option', { text: messages.unknownRoleOption(role) });
      missing.value = role;
      roleOptions.push(missing);
    }
    const supervisor = create('option', { text: messages.creatorSupervisor });
    supervisor.value = PERFORMER_PREFIX + CREATOR_SUPERVISOR;
    const roles = create('optgroup', {}, roleOptions);
    roles.label = messages.laneRoles;
    const persons = create('optgroup', {}, [supervisor]);
    persons.label = messages.lanePersons;
    laneRoleSelect.replaceChildren(choose, roles, persons);
    laneRoleSelect.value = performer !== undefined ? PERFORMER_PREFIX + performer : (role ?? '');
  }

  /** `value` is a role key or, with {@link PERFORMER_PREFIX}, a performer. */
  private assignLaneRole(value: string): void {
    const lane = this.selectedLane;
    if (!lane || value === '') {
      return;
    }
    if (value.startsWith(PERFORMER_PREFIX)) {
      this.diagram.setLaneAssignment(lane.id, {
        performer: value.slice(PERFORMER_PREFIX.length),
        name: messages.creatorSupervisorLane,
      });
    } else {
      this.diagram.setLaneAssignment(lane.id, { role: value, name: this.roleName(value) });
    }
  }

  /** Starts the latest deployed version; the first tasks appear under "Aufgaben". */
  private async startInstance(): Promise<void> {
    const open = this.open;
    if (!open) {
      return;
    }
    const instance = await engine.start(open.process.id);
    const next = instance.tasks.map((task) => task.name).join(', ');
    this.showNotice(
      'success',
      instance.completedAt !== null ? messages.instanceStartedAndDone : messages.instanceStarted(next),
    );
  }

  /** Shows the element picker for a selected task while the draft is edited. */
  private showTaskPicker(task: TaskSelection | undefined): void {
    const previous = this.selectedTask;
    this.selectedTask = this.isEditing() ? task : undefined;
    const { taskBar, taskElementSelect } = this.ui;
    taskBar.hidden = this.selectedTask === undefined;
    if (this.selectedTask?.id !== previous?.id) {
      this.toggleNewElementForm(false);
    }
    if (!this.selectedTask) {
      return;
    }
    const choose = create('option', { text: messages.chooseElement });
    choose.value = '';
    choose.disabled = true;
    const options = this.elements.map((element) => {
      const option = create('option', { text: element.name });
      option.value = element.key;
      option.title = element.description;
      return option;
    });
    const current = this.selectedTask.element;
    // An element missing from the catalog stays visible, so the task does not silently change.
    if (current !== undefined && !this.elements.some((element) => element.key === current)) {
      const missing = create('option', { text: messages.unknownElementOption(current) });
      missing.value = current;
      options.push(missing);
    }
    taskElementSelect.replaceChildren(choose, ...options);
    taskElementSelect.value = current ?? '';
  }

  private assignTaskElement(key: string): void {
    const task = this.selectedTask;
    const element = this.elements.find((candidate) => candidate.key === key);
    if (task && element) {
      this.diagram.setTaskElement(task.id, element);
    }
  }

  private toggleNewElementForm(visible: boolean): void {
    const { newElementForm, newElementButton, newElementName, newElementDescription } = this.ui;
    newElementForm.hidden = !visible;
    newElementButton.hidden = visible;
    if (visible) {
      newElementName.value = '';
      newElementDescription.value = '';
      newElementName.focus();
    }
  }

  /** The exception: adds an element to the catalog and gives it to the selected task. */
  private async createElementForTask(): Promise<void> {
    const task = this.selectedTask;
    const name = this.ui.newElementName.value.trim();
    const key = keyFromName(name);
    if (!task || key === '') {
      this.showNotice('error', messages.errors.invalid_element_key ?? messages.unknownError);
      return;
    }
    const element = await store.createElement({
      key,
      name,
      description: this.ui.newElementDescription.value.trim(),
    });
    await this.loadElements();
    this.diagram.setTaskElement(task.id, element);
    this.toggleNewElementForm(false);
    this.showNotice('success', messages.elementCreated(element.name));
  }

  /** Options of the process filters; a chosen value stays while it exists. */
  private renderFilters(): void {
    const fill = (select: HTMLSelectElement, all: string, entries: { value: string; text: string }[]) => {
      const previous = select.value;
      const first = create('option', { text: all });
      first.value = '';
      select.replaceChildren(
        first,
        ...entries.map((entry) => {
          const option = create('option', { text: entry.text });
          option.value = entry.value;
          return option;
        }),
      );
      select.value = entries.some((entry) => entry.value === previous) ? previous : '';
    };
    fill(
      this.ui.roleFilter,
      messages.allRoles,
      this.roles.map((role) => ({ value: role.key, text: this.roleName(role.key) })),
    );
  }

  /** The process list with the filters applied: the text matches the name or an element's name. */
  private renderProcessList(): void {
    const { processSearch, roleFilter } = this.ui;
    const text = processSearch.value.trim().toLowerCase();
    const role = roleFilter.value;
    const elementNames = new Map(this.elements.map((element) => [element.key, element.name.toLowerCase()]));
    const matches = (process: Process) =>
      process.name.toLowerCase().includes(text) ||
      process.elements.some((key) => (elementNames.get(key) ?? key).includes(text));
    const filtered = this.processes.filter(
      (process) => (text === '' || matches(process)) && (role === '' || process.roles.includes(role)),
    );
    const filtering = text !== '' || role !== '';
    this.processList.render(filtered, this.open?.process.id, filtering ? messages.noMatches : messages.noProcesses);
  }

  /** Roles the caller may give a process to: own roles, or all for admins. */
  private ownableRoles(): Role[] {
    const candidates = this.me.isAdmin ? this.roles : this.me.roles;
    return candidates.filter((role) => !role.builtIn);
  }

  /** Display name of a role; `everyone` is shown as "Jeder". */
  private roleName(key: string): string {
    const role = this.roles.find((candidate) => candidate.key === key);
    if (role?.builtIn) {
      return messages.everyone;
    }
    return role?.name ?? key;
  }

  /** Saves the draft; returns whether it worked. */
  private async save(): Promise<boolean> {
    const open = this.open;
    if (!open || !this.isEditing()) {
      return false;
    }
    await store.saveDraft(open.process.id, await this.diagram.xml());
    this.setDirty(false);
    this.ui.status.textContent = messages.savedAt(formatTime(new Date()));
    await this.loadProcesses();
    open.process = this.processes.find((process) => process.id === open.process.id) ?? open.process;
    return true;
  }

  private async check(): Promise<void> {
    if (!this.isEditing()) {
      return;
    }
    const result = await store.validate(await this.diagram.xml());
    if (result.valid) {
      this.clearProblems();
      this.showNotice('success', messages.checkPassed);
    } else {
      this.hideNotice();
      this.showProblems(result.problems);
    }
  }

  private async deploy(): Promise<void> {
    const open = this.open;
    if (!open || !this.isEditing()) {
      return;
    }
    // Deploying takes the saved draft, so unsaved or never saved work is saved first.
    if ((this.dirty || open.process.draftUpdatedAt === null) && !(await this.save())) {
      return;
    }
    try {
      const version = await store.deploy(open.process.id);
      this.clearProblems();
      open.versions = await store.listVersions(open.process.id);
      await this.loadProcesses();
      this.renderToolbar();
      this.showNotice('success', messages.deployed(version.number));
    } catch (error) {
      const problems = problemsOf(error);
      if (problems.length > 0) {
        this.showNotice('error', messages.errors.invalid_bpmn ?? messages.unknownError);
        this.showProblems(problems);
        return;
      }
      throw error;
    }
  }

  private renderToolbar(): void {
    const open = this.open;
    const { ui } = this;
    ui.toolbar.hidden = open === undefined;
    if (!open) {
      return;
    }
    ui.processName.textContent = open.process.name;
    this.renderOwner(open.process);

    const options = open.versions
      .slice()
      .reverse()
      .map((version) => {
        const option = create('option', {
          text: `${messages.version(version.number)} · ${formatDateTime(version.createdAt)}`,
        });
        option.value = String(version.number);
        return option;
      });
    if (open.process.canEdit) {
      const draft = create('option', { text: messages.draft });
      draft.value = 'draft';
      options.unshift(draft);
    }
    ui.versionSelect.replaceChildren(...options);
    ui.versionSelect.hidden = options.length === 0;
    ui.versionSelect.value = open.view.kind === 'version' ? String(open.view.number) : 'draft';

    const editing = this.isEditing();
    for (const button of [ui.checkButton, ui.saveButton, ui.deployButton]) {
      button.hidden = !editing;
    }
    ui.deleteButton.hidden = !open.process.canEdit;
    // The engine checks the start lane's role; deployed and not archived is the precondition.
    ui.startButton.hidden = open.process.latestVersion === null || open.process.archivedAt !== null;
    this.renderStatus();
  }

  /** Owner as a picker for those who may hand the process over, else as text. */
  private renderOwner(process: Process): void {
    const { ui } = this;
    const owner = process.ownerRole;
    const candidates = process.canEdit ? this.ownableRoles() : [];
    const mayHandOver = candidates.length > 0;
    ui.ownerLabel.hidden = mayHandOver;
    ui.ownerField.hidden = !mayHandOver;
    if (!mayHandOver) {
      ui.ownerLabel.textContent =
        owner === null ? messages.noOwner : messages.ownedBy(this.roleName(owner));
      return;
    }
    const options = candidates.map((role) => {
      const option = create('option', { text: role.name });
      option.value = role.key;
      return option;
    });
    // An owner outside the choice (none yet, or a role that is gone) stays visible.
    if (!candidates.some((role) => role.key === owner)) {
      const current = create('option', {
        text: owner === null ? messages.noOwner : messages.unknownRoleOption(owner),
      });
      current.value = '';
      current.disabled = true;
      options.unshift(current);
    }
    ui.ownerSelect.replaceChildren(...options);
    ui.ownerSelect.value = candidates.some((role) => role.key === owner) ? (owner ?? '') : '';
  }

  /** Hands the open process over to another role. */
  private async changeOwner(ownerRole: string): Promise<void> {
    const open = this.open;
    if (!open || ownerRole === '' || ownerRole === open.process.ownerRole) {
      return;
    }
    try {
      open.process = await store.updateProcess(open.process.id, { ownerRole });
    } finally {
      this.renderToolbar();
    }
    await this.loadProcesses();
    this.showNotice('success', messages.ownerChanged(open.process.name, this.roleName(ownerRole)));
  }

  private renderStatus(): void {
    const draftUpdatedAt = this.open?.process.draftUpdatedAt;
    if (!this.isEditing()) {
      this.ui.status.textContent = '';
    } else if (this.dirty) {
      this.ui.status.textContent = messages.unsaved;
    } else if (draftUpdatedAt) {
      this.ui.status.textContent = messages.savedAt(formatDateTime(draftUpdatedAt));
    } else {
      this.ui.status.textContent = '';
    }
  }

  private showProblems(problems: Problem[]): void {
    const elementIds = problems.flatMap((problem) => (problem.elementId ? [problem.elementId] : []));
    this.diagram.markProblems(elementIds);
    this.problemPanel.show(problems, (id) => this.diagram.nameOf(id));
  }

  private clearProblems(): void {
    this.diagram.clearProblems();
    this.problemPanel.hide();
  }

  private setDirty(dirty: boolean): void {
    this.dirty = dirty;
    this.renderStatus();
  }

  private isEditing(): boolean {
    return this.open?.process.canEdit === true && this.open.view.kind === 'draft';
  }

  /** Asks before unsaved changes would be lost; true if it is fine to go on. */
  private confirmDiscard(): boolean {
    return !this.dirty || window.confirm(messages.discardChanges);
  }

  private toggleNewProcessForm(visible: boolean): void {
    const owners = this.ownableRoles();
    this.ui.newProcessForm.hidden = !visible;
    this.ui.newProcessButton.hidden = visible || owners.length === 0;
    if (visible) {
      this.ui.newProcessOwner.replaceChildren(
        ...owners.map((role) => {
          const option = create('option', { text: role.name });
          option.value = role.key;
          return option;
        }),
      );
      this.ui.newProcessName.value = '';
      this.ui.newProcessName.focus();
    }
  }

  private showNotice(kind: NoticeKind, text: string): void {
    this.ui.notice.textContent = text;
    this.ui.notice.dataset.kind = kind;
    this.ui.notice.hidden = false;
  }

  private hideNotice(): void {
    this.ui.notice.hidden = true;
  }

  /** Runs a user action and shows failures as a notice instead of losing them. */
  private async run(action: () => Promise<unknown>): Promise<void> {
    try {
      await action();
    } catch (error) {
      console.error('Action failed', error);
      this.showNotice('error', describeError(error));
    }
  }
}

/** German text for a failed request. */
export function describeError(error: unknown): string {
  return error instanceof ApiError
    ? (messages.errors[error.code] ?? messages.unknownError)
    : messages.unknownError;
}
