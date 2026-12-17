import { type Me, type Role, directory } from './api/directory';
import { engine } from './api/engine';
import { ApiError } from './api/http';
import {
  type Credential,
  type DataFieldEntry,
  type Element,
  type Tag,
  type Problem,
  type Process,
  type RunTimes,
  type VersionSummary,
  type Visibility,
  problemsOf,
  store,
} from './api/store';
import { create, defaultInstanceName, formatDateTime, formatTime } from './dom';
import { emptyDiagram } from './empty-diagram';
import { Diagram, type LaneSelection, type TaskSelection } from './features/diagram/diagram';
import { durationAmount, durationFromInput, type DurationUnit, workingTime } from './features/diagram/duration';
import { TaskDataPanel } from './features/data/task-data-panel';
import { renderDataView } from './features/data/data-view';
import { AutomationPanel } from './features/automation/automation-panel';
import { CallPanel } from './features/automation/call-panel';
import { TaskInfoPanel } from './features/data/task-info-panel';
import { TagPicker } from './features/tags/tag-picker';
import { CREATOR_SUPERVISOR } from './features/diagram/flowy-moddle';
import { allFlowsFileName, bpmnFileName, saveBpmnFile, saveZipFile } from './features/import/download';
import { createZip, type ZipEntry } from './features/import/zip';
import { readBpmnFile } from './features/import/bpmn-file';
import { ImportForm, type ImportRequest, type ImportUi } from './features/import/import-form';
import { importFlows } from './features/import/import-flow';
import type { Catalogs } from './features/import/import-plan';
import { ProblemPanel } from './features/problems/problem-panel';
import { ProcessList } from './features/processes/process-list';
import { flowAverageText, taskAverage, taskAverageLine } from './features/processes/run-times';
import { missingStartRole } from './features/processes/start-link';
import { type PickerOption, SearchPicker } from './features/picker/search-picker';
import { keyFromName } from './keys';
import { messages } from './messages';

/** Elements of index.html the app works with. */
export interface Ui {
  user: HTMLElement;
  newProcessButton: HTMLButtonElement;
  newProcessForm: HTMLFormElement;
  newProcessName: HTMLInputElement;
  newProcessOwner: HTMLInputElement;
  newProcessCancel: HTMLButtonElement;
  noRoleHint: HTMLElement;
  importButton: HTMLButtonElement;
  importForm: ImportUi;
  exportAllButton: HTMLButtonElement;
  downloadButton: HTMLButtonElement;
  processList: HTMLElement;
  /** The flows view; `data-open` switches phones from the list to the open flow. */
  layout: HTMLElement;
  backToList: HTMLButtonElement;
  desktopHint: HTMLElement;
  toolbar: HTMLElement;
  processName: HTMLElement;
  processDescription: HTMLElement;
  descriptionForm: HTMLFormElement;
  descriptionInput: HTMLTextAreaElement;
  discardButton: HTMLButtonElement;
  startForm: HTMLFormElement;
  startName: HTMLInputElement;
  startCancel: HTMLButtonElement;
  ownerLabel: HTMLElement;
  /** "Gesperrt" next to the owner (ADR 14). */
  lockBadge: HTMLElement;
  /** Shows the settings of the flow: name, owner, visibility, delete (issue #111). */
  settingsToggle: HTMLButtonElement;
  settings: HTMLElement;
  /** Flow list and column pinned beside the diagram or floating over it (issue #111). */
  flowsSidebar: HTMLElement;
  flowsPin: HTMLButtonElement;
  flowsEdge: HTMLElement;
  flowsOpen: HTMLButtonElement;
  panelPin: HTMLButtonElement;
  panelEdge: HTMLElement;
  renameForm: HTMLFormElement;
  renameInput: HTMLInputElement;
  visibilityPublic: HTMLInputElement;
  documentationOnly: HTMLInputElement;
  documentationBadge: HTMLElement;
  visibilityLocked: HTMLInputElement;
  visibilitySecret: HTMLInputElement;
  deleteHint: HTMLElement;
  /** Shown instead of the draft actions while looking at a version. */
  readOnlyHint: HTMLElement;
  newProcessVisibility: HTMLSelectElement;
  ownerField: HTMLElement;
  ownerSelect: HTMLInputElement;
  /** Draft and latest version (issue #104). */
  versionSwitch: HTMLElement;
  viewDraft: HTMLInputElement;
  viewLatest: HTMLInputElement;
  viewLatestText: HTMLElement;
  /** Older versions, out of the way. */
  versionHistory: HTMLSelectElement;
  modeSwitch: HTMLElement;
  modeDiagram: HTMLInputElement;
  modeData: HTMLInputElement;
  dataView: HTMLElement;
  durationBar: HTMLElement;
  taskDuration: HTMLInputElement;
  taskDurationUnit: HTMLSelectElement;
  durationOwn: HTMLElement;
  durationHint: HTMLElement;
  durationDerived: HTMLElement;
  taskAverage: HTMLElement;
  flowDuration: HTMLElement;
  flowAverage: HTMLElement;
  status: HTMLElement;
  arrangeButton: HTMLButtonElement;
  checkButton: HTMLButtonElement;
  saveButton: HTMLButtonElement;
  deployButton: HTMLButtonElement;
  deleteButton: HTMLButtonElement;
  startButton: HTMLButtonElement;
  /** Opens "Vorgänge" filtered to the open flow (and version). */
  instancesButton: HTMLButtonElement;
  laneBar: HTMLElement;
  laneRoleSelect: HTMLInputElement;
  /** The data fields of the selected task (ADR 16). */
  taskDataBar: HTMLElement;
  /** The settings of the selected automatic task (ADR 18). */
  automationBar: HTMLElement;
  /** The settings of the selected call task (ADR 19). */
  callBar: HTMLElement;
  /** What a reader sees of a picked task or lane (issue #69). */
  infoBar: HTMLElement;
  /** Holds the bars above; folds them away to give the diagram room. */
  selectionBar: HTMLElement;
  selectionHint: HTMLElement;
  panelsToggle: HTMLButtonElement;
  /** Filter of the flow list by tags, and the tags of the open flow (issue #60). */
  filterTags: HTMLElement;
  flowTags: HTMLElement;
  taskBar: HTMLElement;
  taskElementSelect: HTMLInputElement;
  newElementButton: HTMLButtonElement;
  newElementForm: HTMLFormElement;
  newElementName: HTMLInputElement;
  newElementDescription: HTMLInputElement;
  newElementCancel: HTMLButtonElement;
  processSearch: HTMLInputElement;
  roleFilter: HTMLInputElement;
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
/**
 * What the diagram shows. A draft that equals the latest version is shown as
 * that version (`asVersion`) until the first change makes it the draft.
 */
type View = { kind: 'draft'; asVersion?: number } | { kind: 'version'; number: number } | { kind: 'none' };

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
  /** The data field catalog, for the task's data (ADR 16). */
  private dataFields: DataFieldEntry[] = [];
  /** The data view replaces the diagram while on (issue #99). */
  private showingData = false;
  /** How long the open flow and its tasks really take (issue #145); loaded beside it. */
  private runTimes: RunTimes | undefined;
  private readonly taskData: TaskDataPanel;
  private readonly automationPanel: AutomationPanel;
  private readonly infoPanel = new TaskInfoPanel();
  private readonly callPanel: CallPanel;
  /** Picked while only reading. */
  private readLane: LaneSelection | undefined;
  private readTask: TaskSelection | undefined;
  private panelsCollapsed = false;
  /** Credentials for webhooks, without values (ADR 18). */
  private credentials: Credential[] = [];
  /** The tag catalog (issue #60). */
  private tags: Tag[] = [];
  private readonly tagFilter: TagPicker;
  private readonly flowTags: TagPicker;
  private readonly newOwnerPicker: SearchPicker;
  private readonly importForm: ImportForm;
  private readonly ownerPicker: SearchPicker;
  private readonly lanePicker: SearchPicker;
  private readonly elementPicker: SearchPicker;
  private readonly roleFilterPicker: SearchPicker;

  constructor(
    private readonly me: Me,
    private readonly ui: Ui,
  ) {
    this.diagram = new Diagram(
      ui.modeler,
      ui.viewer,
      () => {
        this.setDirty(true);
        this.renderThroughput();
      },
      (lane) => this.showLanePicker(lane),
      (task) => this.showTaskPicker(task),
    );
    this.processList = new ProcessList(ui.processList, (id) => void this.run(() => this.openProcess(id)));
    this.taskData = new TaskDataPanel({
      change: (data) => {
        if (this.selectedTask) {
          this.diagram.setTaskData(this.selectedTask.id, data);
        }
      },
      setFixed: (key, fixed) => this.diagram.setFixed(key, fixed, this.selectedTask?.id),
      create: async (field) => {
        const created = await store.createDataField(field);
        this.dataFields = [...this.dataFields, created];
        this.diagram.knowDataFields(this.dataFields);
        return created;
      },
      run: (action) => this.run(action),
    });
    ui.taskDataBar.replaceChildren(this.taskData.element);
    this.automationPanel = new AutomationPanel((settings) => {
      if (this.selectedTask) {
        this.diagram.setAutomation(this.selectedTask.id, settings);
      }
    });
    ui.automationBar.replaceChildren(this.automationPanel.element);
    this.callPanel = new CallPanel((settings) => {
      if (this.selectedTask) {
        this.diagram.setCall(this.selectedTask.id, settings, this.flowName(settings.process));
      }
    });
    ui.callBar.replaceChildren(this.callPanel.element);
    ui.infoBar.replaceChildren(this.infoPanel.element);
    ui.panelsToggle.addEventListener('click', () => {
      this.panelsCollapsed = !this.panelsCollapsed;
      this.renderPanelsToggle();
    });
    this.tagFilter = new TagPicker({
      label: messages.filterTags,
      placeholder: messages.filterByTag,
      onChange: () => this.renderProcessList(),
      // Several tags narrow down, so offer only tags that still find a flow.
      allowed: (key) =>
        this.matchingProcesses({ tags: [...this.tagFilter.value, key] }).length > 0,
    });
    ui.filterTags.replaceChildren(this.tagFilter.element);
    const mayCreateTags = me.isAdmin || me.roles.some((role) => !role.builtIn);
    this.flowTags = new TagPicker({
      label: messages.tags,
      placeholder: messages.addTag,
      onChange: (keys) => void this.run(() => this.setTags(keys)),
      create: mayCreateTags
        ? async (tag) => {
            const created = await store.createTag(tag);
            this.tags = [...this.tags, created];
            return created;
          }
        : undefined,
    });
    ui.flowTags.replaceChildren(this.flowTags.element);
    this.problemPanel = new ProblemPanel(ui.problems, ui.problemsTitle, ui.problemList, (id) => {
      // A problem is shown where it is: in the diagram.
      this.setDataMode(false);
      this.diagram.focus(id);
    });
    const roleOptions = (keys: Role[]): PickerOption[] =>
      keys.map((role) => ({ value: role.key, label: this.roleName(role.key), detail: role.key }));
    this.newOwnerPicker = new SearchPicker({
      input: ui.newProcessOwner,
      placeholder: messages.searchRole,
      options: () => roleOptions(this.ownableRoles()),
      onPick: () => undefined,
    });
    this.importForm = new ImportForm(ui.importForm, {
      catalogs: () => this.importCatalogs(),
      owners: () => roleOptions(this.ownableRoles()),
      presetOwner: () => this.presetOwner(),
      mayCreateRoles: this.me.isAdmin,
      read: readBpmnFile,
      onImport: (request) => this.run(() => this.importProcess(request)),
      onError: (text) => this.showNotice('error', text),
      onToggle: (open) => {
        if (open) {
          this.ui.newProcessForm.hidden = true;
        }
        // A floating flow list stays while the import asks (issue #159).
        this.ui.flowsSidebar.classList.toggle('held', open);
        const mayCreate = this.ownableRoles().length > 0;
        this.ui.newProcessButton.hidden = open || !mayCreate || !this.ui.newProcessForm.hidden;
        this.ui.importButton.hidden = this.ui.newProcessButton.hidden;
      },
    });
    this.ownerPicker = new SearchPicker({
      input: ui.ownerSelect,
      placeholder: messages.searchRole,
      options: () => roleOptions(this.ownableRoles()),
      onPick: (option) => void this.run(() => this.changeOwner(option.value)),
    });
    this.lanePicker = new SearchPicker({
      input: ui.laneRoleSelect,
      placeholder: messages.chooseLaneAssignee,
      options: () => [
        {
          value: PERFORMER_PREFIX + CREATOR_SUPERVISOR,
          label: messages.creatorSupervisor,
          group: messages.lanePersons,
        },
        // A locked flow keeps "everyone" out (ADR 14).
        ...this.roles
          .filter(
            (role) => !role.deletedAt && !(role.builtIn && this.open !== undefined && this.open.process.visibility !== 'public'),
          )
          .map((role) => ({
          value: role.key,
          // In a lane, "everyone" starts; what comes back later is the creator's.
          label: role.builtIn ? messages.everyoneLane : this.roleName(role.key),
          detail: role.key,
          group: messages.laneRoles,
        })),
      ],
      onPick: (option) => this.assignLaneRole(option.value),
    });
    this.elementPicker = new SearchPicker({
      input: ui.taskElementSelect,
      placeholder: messages.chooseElement,
      // Deleted elements are hidden from the choice, but tasks that use them keep working (issue #66).
      options: () =>
        this.elements
          .filter((element) => element.deletedAt === null)
          .map((element) => ({ value: element.key, label: element.name, detail: element.description })),
      onPick: (option) => this.assignTaskElement(option.value),
    });
    this.roleFilterPicker = new SearchPicker({
      input: ui.roleFilter,
      placeholder: messages.allRoles,
      // Only roles that still exist and would find a flow with the other filters.
      options: () => {
        const candidates = this.matchingProcesses({ role: '' });
        const roles = this.roles.filter(
          (role) => !role.deletedAt && candidates.some((process) => process.roles.includes(role.key)),
        );
        return [{ value: '', label: messages.allRoles }, ...roleOptions(roles)];
      },
      onPick: () => this.renderProcessList(),
    });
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
  /**
   * Opens a flow of the list, e.g. linked from an instance (issue #83); with
   * `start`, as from the Notion export, also its start form (issue #143).
   */
  async openById(processId: string, start = false): Promise<void> {
    await this.run(async () => {
      if (!this.processes.some((process) => process.id === processId)) {
        await this.loadProcesses();
      }
      await this.openProcess(processId);
      if (start && this.open?.process.id === processId) {
        // Once offered, a reload shows the flow without opening the form again.
        history.replaceState(history.state, '', `#processes?id=${processId}`);
        this.offerStart();
      }
    });
  }

  /** The start form, or why not: no version yet, or a missing role (issue #143). */
  private offerStart(): void {
    const open = this.open;
    if (!open || open.process.archivedAt !== null) {
      return;
    }
    if (open.process.latestVersion === null) {
      this.showNotice('info', messages.noVersionYet);
      return;
    }
    if (open.process.documentationOnly) {
      this.showNotice('info', messages.documentationOnlyNotice);
      return;
    }
    const missing = missingStartRole(open.process.startRole, this.me.roles.map((role) => role.key));
    if (missing !== null) {
      this.showNotice('info', messages.mayNotStartFlow(this.roleName(missing)));
      return;
    }
    this.toggleStartForm(true);
  }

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
    [this.elements, this.dataFields, this.tags, this.credentials] = await Promise.all([
      store.listElements(),
      store.listDataFields(),
      store.listTags(),
      store.listCredentials(),
    ]);
    this.diagram.knowDataFields(this.dataFields);
    this.diagram.knowElements(this.elements);
    this.renderFilters();
  }

  private async loadRoles(): Promise<void> {
    this.roles = await directory.listRoles();
    const mayCreate = this.ownableRoles().length > 0;
    this.ui.newProcessButton.hidden = !mayCreate || !this.ui.newProcessForm.hidden;
    this.ui.importButton.hidden = this.ui.newProcessButton.hidden || !this.ui.importForm.form.hidden;
    this.ui.exportAllButton.hidden = !this.me.isAdmin;
    // Admins import many files, or ZIP archives of them, at once (issue #159).
    this.ui.importForm.file.multiple = this.me.isAdmin;
    this.ui.noRoleHint.hidden = mayCreate;
  }

  private bindEvents(): void {
    const { ui } = this;
    ui.newProcessButton.addEventListener('click', () => this.toggleNewProcessForm(true));
    ui.newProcessCancel.addEventListener('click', () => this.toggleNewProcessForm(false));
    ui.importButton.addEventListener('click', () => this.importForm.pick());
    ui.exportAllButton.addEventListener('click', () => void this.run(() => this.exportAll()));
    ui.downloadButton.addEventListener('click', () => void this.run(() => this.downloadShown()));
    ui.newProcessForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() =>
        this.createProcess(
          ui.newProcessName.value,
          this.newOwnerPicker.value ?? '',
          ui.newProcessVisibility.value as Visibility,
        ),
      );
    });
    ui.deleteButton.addEventListener('click', () => void this.run(() => this.removeProcess()));
    ui.settingsToggle.addEventListener('click', () => this.showSettings());
    this.wireFloatingBars();
    ui.renameForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.rename(ui.renameInput.value));
    });
    for (const radio of [ui.visibilityPublic, ui.visibilityLocked, ui.visibilitySecret]) {
      radio.addEventListener('change', () => void this.run(() => this.setVisibility(radio.value as Visibility)));
    }
    ui.documentationOnly.addEventListener(
      'change',
      () => void this.run(() => this.setDocumentationOnly(ui.documentationOnly.checked)),
    );
    ui.startButton.addEventListener('click', () => this.offerStart());
    ui.startCancel.addEventListener('click', () => this.toggleStartForm(false));
    ui.startForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.startInstance(ui.startName.value));
    });
    ui.descriptionForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.describe(ui.descriptionInput.value));
    });
    ui.discardButton.addEventListener('click', () => void this.run(() => this.discardDraft()));
    ui.instancesButton.addEventListener('click', () => this.showInstancesOfFlow());
    ui.newElementButton.addEventListener('click', () => this.toggleNewElementForm(true));
    ui.newElementCancel.addEventListener('click', () => this.toggleNewElementForm(false));
    ui.newElementForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.createElementForTask());
    });
    ui.processSearch.addEventListener('input', () => this.renderProcessList());
    ui.backToList.addEventListener('click', () => delete ui.layout.dataset.open);
    for (const radio of [ui.viewDraft, ui.viewLatest]) {
      radio.addEventListener('change', () => void this.run(() => this.switchView(this.chosenView())));
    }
    ui.versionHistory.addEventListener('change', () => void this.run(() => this.switchView(ui.versionHistory.value)));
    ui.taskDuration.addEventListener('change', () => this.changeDuration());
    ui.taskDurationUnit.addEventListener('change', () => this.changeDuration());
    for (const radio of [ui.modeDiagram, ui.modeData]) {
      radio.addEventListener('change', () => this.setDataMode(ui.modeData.checked));
    }
    ui.arrangeButton.addEventListener('click', () => this.arrange());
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
    // Title-only flows are kept for calling them, not listed (issue #105).
    this.processes = await store.listProcesses({ callable: true });
    this.diagram.knowFlows(this.processes);
    this.renderProcessList();
  }

  private async createProcess(name: string, ownerRole: string, visibility: Visibility): Promise<void> {
    if (ownerRole === '') {
      this.showNotice('error', messages.chooseOwner);
      this.newOwnerPicker.focus();
      return;
    }
    if (!this.confirmDiscard()) {
      return;
    }
    const process = await store.createProcess(name.trim(), ownerRole, visibility);
    this.toggleNewProcessForm(false);
    await this.loadProcesses();
    await this.openProcess(process.id);
  }

  /** What the import tells known from unknown by (issue #94). */
  private importCatalogs(): Catalogs {
    return {
      roles: this.roles,
      fields: this.dataFields.filter((field) => field.deletedAt === null),
      elements: this.elements.filter((element) => element.deletedAt === null),
      // Flows only documented cannot be called (issue #153).
      flows: this.processes.filter((process) => !process.documentationOnly),
      credentials: this.credentials,
    };
  }

  /**
   * Creates the flows from files, with the roles and fields asked for. One flow
   * opens with its draft checked, so the person sees what is left to do; many
   * stay in the list, which stays open (issue #159).
   */
  private async importProcess(request: ImportRequest): Promise<void> {
    if (!this.confirmDiscard()) {
      return;
    }
    const outcome = await importFlows(request, this.dataFields);
    this.importForm.close();
    await Promise.all([this.loadRoles(), this.loadElements()]);
    await this.loadProcesses();
    const failed = outcome.failed.map((failure) => `${failure.fileName} (${describeError(failure.error)})`).join(', ');
    const [only] = outcome.imported;
    if (only && outcome.imported.length === 1 && request.files.length === 1) {
      await this.openProcess(only.id);
      const ready = await this.check();
      this.showNotice(ready ? 'success' : 'error', ready ? messages.imported(only.name) : messages.importedWithProblems(only.name));
    } else {
      const text = [messages.importedMany(outcome.imported.length), failed ? messages.importFailed(failed) : ''];
      this.showNotice(failed ? 'error' : 'success', text.filter(Boolean).join(' '));
    }
    this.peek(this.ui.flowsSidebar);
  }

  /** Every flow as a .bpmn file in one ZIP archive, for admins (issue #159): the draft, else the newest version. */
  private async exportAll(): Promise<void> {
    const encoder = new TextEncoder();
    const entries: ZipEntry[] = [];
    for (const process of this.processes.filter((candidate) => !candidate.titleOnly)) {
      const draft = await store.getDraft(process.id);
      const xml =
        draft ?? (process.latestVersion === null ? null : (await store.getVersion(process.id, process.latestVersion)).xml);
      if (xml !== null) {
        entries.push({ name: bpmnFileName(process.key), data: encoder.encode(xml) });
      }
    }
    saveZipFile(allFlowsFileName(new Date()), createZip(entries));
    this.showNotice('success', messages.exportedAll(entries.length));
  }

  /** The flow as shown, as a .bpmn file: the draft with unsaved changes, or the version. */
  private async downloadShown(): Promise<void> {
    const open = this.open;
    if (!open) {
      return;
    }
    if (this.isEditing()) {
      // An unchanged draft is the latest version.
      const version = open.view.kind === 'draft' && !this.dirty ? open.view.asVersion : undefined;
      saveBpmnFile(bpmnFileName(open.process.key, version), await this.diagram.xml());
    } else if (open.view.kind === 'version') {
      const version = await store.getVersion(open.process.id, open.view.number);
      saveBpmnFile(bpmnFileName(open.process.key, version.number), version.xml);
    }
  }

  private async openProcess(processId: string): Promise<void> {
    if (this.open?.process.id !== processId && !this.confirmDiscard()) {
      return;
    }
    const process = this.processes.find((candidate) => candidate.id === processId);
    if (!process) {
      return;
    }
    // Of a locked flow others see only the title (issue #73).
    if (process.titleOnly) {
      this.showNotice('success', messages.titleOnlyFlow(process.name));
      return;
    }
    if (this.open?.process.id !== processId) {
      this.ui.startForm.hidden = true;
      // Another flow opens with its diagram.
      this.showingData = false;
    }
    // A floating flow list gives the room back once a flow is picked.
    this.closeFloating(this.ui.flowsSidebar);
    const versions = await store.listVersions(processId);
    const latest = versions.at(-1);
    let view: View = latest ? { kind: 'version', number: latest.number } : { kind: 'none' };
    let xml: string | undefined;
    if (process.canEdit) {
      const [draft, version] = await Promise.all([
        store.getDraft(processId),
        latest ? store.getVersion(processId, latest.number) : Promise.resolve(undefined),
      ]);
      // Without changes since the latest version, that version is what the flow is.
      const unchanged = version !== undefined && (draft === null || draft === version.xml);
      view = unchanged ? { kind: 'draft', asVersion: version.number } : { kind: 'draft' };
      xml = unchanged ? version.xml : (draft ?? undefined);
    }
    if (this.open?.process.id !== processId) {
      this.runTimes = undefined;
    }
    this.open = { process, versions, view };
    this.ui.layout.dataset.open = 'true';
    this.renderProcessList();
    void this.loadRunTimes(processId);
    await this.showView(xml);
  }

  /** The admins' working day changed or arrived (issue #151): throughput and durations count with it. */
  setDayMinutes(minutes: number): void {
    this.diagram.dayMinutes = minutes;
    this.renderThroughput();
    this.renderDataMode();
  }

  /**
   * Averages are extra: the flow works without them, so a missing engine only
   * leaves them out. They show once they arrive, if the flow is still open.
   */
  private async loadRunTimes(processId: string): Promise<void> {
    let runTimes: RunTimes;
    try {
      runTimes = await store.getRunTimes(processId);
    } catch (error) {
      console.warn('averages of the flow not loaded', error);
      return;
    }
    if (this.open?.process.id !== processId) {
      return;
    }
    this.runTimes = runTimes;
    this.renderThroughput();
    this.renderDataMode();
    this.renderInfo();
    if (this.selectedTask) {
      this.renderDuration(this.selectedTask.id);
    }
  }

  /** `draft` or the number of the latest version, as the switch says. */
  private chosenView(): string {
    const latest = this.open?.versions.at(-1)?.number;
    return this.ui.viewDraft.checked || latest === undefined ? 'draft' : String(latest);
  }

  private async switchView(value: string): Promise<void> {
    if (!this.open || value === '') {
      return;
    }
    const next: View = value === 'draft' ? { kind: 'draft' } : { kind: 'version', number: Number(value) };
    if (this.open.view.kind === 'draft' && next.kind !== 'draft' && !this.confirmDiscard()) {
      this.renderVersionChoice(this.open);
      return;
    }
    this.open.view = next;
    await this.showView();
  }

  /**
   * Draft and latest version are one click away; older versions wait in the
   * history list, which names the one shown (issue #104).
   */
  private renderVersionChoice(open: OpenProcess): void {
    const { ui } = this;
    const latest = open.versions.at(-1);
    const shown = open.view.kind === 'version' ? open.view.number : open.view.kind === 'draft' ? open.view.asVersion : undefined;
    ui.viewDraft.closest('label')?.toggleAttribute('hidden', !open.process.canEdit);
    ui.viewLatest.closest('label')?.toggleAttribute('hidden', latest === undefined);
    ui.viewLatestText.textContent = latest ? messages.version(latest.number) : '';
    ui.viewLatest.closest('label')?.setAttribute('title', latest ? formatDateTime(latest.createdAt) : '');
    ui.versionSwitch.hidden = !open.process.canEdit && latest === undefined;
    ui.viewDraft.checked = shown === undefined && open.process.canEdit;
    ui.viewLatest.checked = latest !== undefined && shown === latest.number;
    const older = open.versions.slice(0, -1).reverse();
    const placeholder = create('option', { text: messages.olderVersions });
    placeholder.value = '';
    ui.versionHistory.replaceChildren(
      placeholder,
      ...older.map((version) => {
        const option = create('option', {
          text: `${messages.version(version.number)} · ${formatDateTime(version.createdAt)}`,
        });
        option.value = String(version.number);
        return option;
      }),
    );
    ui.versionHistory.hidden = older.length === 0;
    ui.versionHistory.value = older.some((version) => version.number === shown) ? String(shown) : '';
  }

  /** Loads and shows what the current view asks for; `xml` if already loaded. */
  private async showView(xml?: string): Promise<void> {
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
      await this.diagram.edit(xml ?? (await this.draftOrStartingPoint(open)));
      this.setDirty(false);
    } else if (open.view.kind === 'version') {
      const version = await store.getVersion(open.process.id, open.view.number);
      await this.diagram.view(version.xml);
      this.setDirty(false);
    } else {
      this.diagram.hide();
      this.showNotice('info', messages.noVersionYet);
    }
    this.renderToolbar();
    this.renderThroughput();
    this.renderDataMode();
  }

  /** The flow's longest way in working days and how long its cases really took, beside its owner (ADR 22, issue #145). */
  private renderThroughput(): void {
    const { flowDuration, flowAverage } = this.ui;
    const throughput = this.open?.view.kind === 'none' ? undefined : this.diagram.throughput();
    flowDuration.hidden = throughput === undefined;
    if (throughput) {
      const days = workingTime(throughput.days, this.diagram.dayMinutes);
      flowDuration.textContent = messages.throughput(days, throughput.without);
      flowDuration.title = messages.throughputHint;
    }
    const average = flowAverageText(this.runTimes);
    flowAverage.hidden = average === undefined;
    flowAverage.textContent = average ?? '';
    flowAverage.title = messages.flowAverageHint;
  }

  /** A task's own working days to set, or how long the flow a call task starts takes (ADR 22). */
  private renderDuration(taskId: string): void {
    const { ui } = this;
    const average = taskAverageLine(this.runTimes, taskId);
    ui.taskAverage.hidden = average === undefined;
    ui.taskAverage.textContent = average ?? '';
    ui.taskAverage.title = messages.taskAverageHint;
    const call = this.diagram.callSettings(taskId);
    ui.durationOwn.hidden = call !== undefined;
    ui.durationHint.hidden = call !== undefined;
    ui.durationDerived.hidden = call === undefined;
    if (!call) {
      const duration = this.diagram.duration(taskId);
      ui.taskDuration.value = duration ? String(durationAmount(duration)) : '';
      this.showDurationUnit(duration?.unit ?? 'days');
      return;
    }
    const flow = this.flowName(call.process) ?? messages.unknownFlowOption;
    const text = this.diagram.durationTextOf(taskId);
    ui.durationDerived.textContent =
      text === undefined ? messages.calledWithoutDuration(flow) : messages.calledDuration(text, flow);
  }

  /** Days come in quarters, hours whole (issue #151). */
  private showDurationUnit(unit: DurationUnit): void {
    const { taskDuration, taskDurationUnit } = this.ui;
    taskDurationUnit.value = unit;
    taskDuration.step = unit === 'hours' ? '1' : '0.25';
    taskDuration.min = unit === 'hours' ? '1' : '0.25';
    taskDuration.max = unit === 'hours' ? '2080' : '260';
  }

  /** Takes the duration typed for the selected task; anything else clears it. */
  private changeDuration(): void {
    const task = this.selectedTask;
    if (!task) {
      return;
    }
    const unit: DurationUnit = this.ui.taskDurationUnit.value === 'hours' ? 'hours' : 'days';
    const duration = durationFromInput(this.ui.taskDuration.value, unit);
    this.diagram.setDuration(task.id, duration);
    this.ui.taskDuration.value = duration ? String(durationAmount(duration)) : '';
    this.showDurationUnit(unit);
  }

  /** Shows the data view (issue #99) in place of the diagram, or the diagram again. */
  private setDataMode(on: boolean): void {
    if (on) {
      // Nothing stays picked behind the table.
      this.diagram.clearSelection();
    }
    this.showingData = on;
    this.renderDataMode();
  }

  private renderDataMode(): void {
    const { ui } = this;
    const shown = this.open !== undefined && this.open.view.kind !== 'none';
    const on = shown && this.showingData;
    ui.modeSwitch.hidden = !shown;
    ui.modeData.checked = on;
    ui.modeDiagram.checked = !on;
    ui.dataView.hidden = !on;
    if (on) {
      renderDataView(ui.dataView, this.diagram.dataOverview(), this.dataFields, this.processes, this.runTimes);
    }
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
    this.renderDataMode();
    this.ui.empty.hidden = false;
    await this.loadProcesses();
    this.showNotice(
      'success',
      outcome === 'archived' ? messages.archived(open.process.name) : messages.deleted(open.process.name),
    );
  }

  /** Shows the role picker for a selected lane while editing; hides it otherwise. */
  private showLanePicker(lane: LaneSelection | undefined): void {
    this.updateLaneBar(lane);
    this.renderPanelsToggle();
  }

  private updateLaneBar(lane: LaneSelection | undefined): void {
    this.selectedLane = this.isEditing() ? lane : undefined;
    this.readLane = this.isEditing() ? undefined : lane;
    const { laneBar } = this.ui;
    laneBar.hidden = this.selectedLane === undefined;
    if (!this.selectedLane) {
      return;
    }
    const { role, performer } = this.selectedLane;
    // A role that no longer exists stays visible, so the lane does not silently change.
    if (performer !== undefined) {
      this.lanePicker.setValue(PERFORMER_PREFIX + performer, messages.creatorSupervisor);
    } else {
      this.lanePicker.setValue(role, role === undefined ? undefined : messages.unknownRoleOption(role));
    }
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

  private showInstancesOfFlow(): void {
    const open = this.open;
    if (!open) {
      return;
    }
    const params = new URLSearchParams({ process: open.process.id });
    if (open.view.kind === 'version') {
      params.set('version', String(open.view.number));
    }
    location.hash = `instances?${params.toString()}`;
  }

  /**
   * Starts the latest deployed version and goes on with it (issue #69): to the
   * starter's first task, else to the instance, so they see who is next.
   */
  /** Asks for the instance's name before starting; empty gives the default (issue #83). */
  private toggleStartForm(show: boolean): void {
    const { ui } = this;
    ui.startForm.hidden = !show;
    ui.startButton.hidden = show || ui.startButton.hidden;
    if (show && this.open) {
      ui.startName.value = '';
      ui.startName.placeholder = defaultInstanceName(this.open.process.name, this.me.name ?? this.me.userId);
      ui.startName.focus();
    } else {
      this.renderToolbar();
    }
  }

  private async startInstance(name: string): Promise<void> {
    const open = this.open;
    if (!open) {
      return;
    }
    // The default is made here, so it carries the person's own date, not the server's.
    const instance = await engine.start(open.process.id, name.trim() || this.ui.startName.placeholder);
    const mine = (await engine.myTasks()).find((task) => task.instanceId === instance.id);
    location.hash = mine
      ? `tasks?${new URLSearchParams({ task: mine.id, started: '1' }).toString()}`
      : `instance?${new URLSearchParams({ id: instance.id, started: '1' }).toString()}`;
  }

  /** Shows the element picker for a selected task while the draft is edited. */
  private showTaskPicker(task: TaskSelection | undefined): void {
    this.updateTaskBars(task);
    this.renderPanelsToggle();
  }

  private updateTaskBars(task: TaskSelection | undefined): void {
    const previous = this.selectedTask;
    this.selectedTask = this.isEditing() ? task : undefined;
    this.readTask = this.isEditing() ? undefined : task;
    this.renderInfo();
    const { taskBar, taskDataBar, automationBar, callBar } = this.ui;
    const automation = this.selectedTask?.automation;
    const call = this.selectedTask?.call === true;
    // Automatic and call tasks have no catalog element; their data fields are what comes back.
    taskBar.hidden = this.selectedTask === undefined || automation !== undefined || call;
    // People have time for tasks and call tasks; automatic tasks run at once (ADR 22).
    this.ui.durationBar.hidden = this.selectedTask === undefined || automation !== undefined;
    taskDataBar.hidden = this.selectedTask === undefined || (automation !== undefined && automation !== 'webhook');
    automationBar.hidden = automation === undefined;
    callBar.hidden = !call;
    if (this.selectedTask?.id !== previous?.id) {
      this.toggleNewElementForm(false);
      this.taskData.reset();
    }
    if (!this.selectedTask) {
      return;
    }
    this.renderDuration(this.selectedTask.id);
    this.taskData.show(
      this.diagram.taskData(this.selectedTask.id),
      this.diagram.fixedFields(),
      this.dataFields,
      this.diagram.fixedEarlier(this.selectedTask.id),
    );
    const callSettings = this.diagram.callSettings(this.selectedTask.id);
    if (callSettings) {
      const flowName = this.flowName(callSettings.process);
      if (flowName !== undefined && this.diagram.nameOf(this.selectedTask.id) === undefined) {
        // Older call tasks without a name get their flow's (issue #84); this re-renders the panel.
        this.diagram.setCall(this.selectedTask.id, callSettings, flowName);
        return;
      }
      this.callPanel.show(this.selectedTask.id, callSettings, {
        processes: this.processes,
        own: this.open?.process.id,
        documents: this.diagram.documentTasks(),
        catalog: this.dataFields,
        entered: this.diagram
          .taskData(this.selectedTask.id)
          .filter((use) => use.use === 'enter')
          .map((use) => use.field),
        here: this.diagram.usedDataFields(),
      });
      return;
    }
    const settings = this.diagram.automation(this.selectedTask.id);
    if (settings) {
      this.automationPanel.show(this.selectedTask.id, settings, {
        documents: this.diagram.documentTasks(),
        credentials: this.credentials,
        fields: this.diagram.usedDataFields(),
        catalog: this.dataFields,
      });
      return;
    }
    // An element missing from the catalog stays visible, so the task does not silently change.
    const current = this.selectedTask.element;
    this.elementPicker.setValue(current, current === undefined ? undefined : messages.unknownElementOption(current));
  }

  /** Read-only: what the picked task or lane needs (issue #69). */
  private renderInfo(): void {
    const { infoBar } = this.ui;
    const task = this.readTask;
    const lane = this.readLane;
    infoBar.hidden = task === undefined && lane === undefined;
    if (task) {
      this.infoPanel.showTask(
        {
          name: this.diagram.nameOf(task.id) ?? task.id,
          element: task.element,
          duration: this.diagram.durationTextOf(task.id),
          average: taskAverage(this.runTimes, task.id),
          data: this.diagram.taskData(task.id),
          fixed: this.diagram.fixedFields(),
          automation: this.diagram.automation(task.id),
          call: ((settings) =>
            settings && {
              flow:
                this.processes.find((process) => process.id === settings.process)?.name ?? messages.unknownFlowOption,
              documents: settings.documents,
            })(this.diagram.callSettings(task.id)),
        },
        {
          elements: this.elements,
          dataFields: this.dataFields,
          credentials: this.credentials,
          documents: this.diagram.documentTasks(),
        },
      );
    } else if (lane) {
      const assignee =
        lane.performer !== undefined
          ? messages.creatorSupervisor
          : lane.role === undefined
            ? messages.notSet
            : this.roleName(lane.role);
      this.infoPanel.showLane(this.diagram.nameOf(lane.id) ?? assignee, assignee);
    }
  }

  /**
   * The column shows what the selection needs; with nothing selected, the
   * settings of the flow for those who may change them (issue #111). Floating,
   * it opens for a selection. On phones a fold button keeps it small.
   */
  private renderPanelsToggle(): void {
    const { selectionBar, panelsToggle, settings } = this.ui;
    const selected = [...selectionBar.children].some(
      (child) =>
        child !== panelsToggle &&
        child !== settings &&
        child !== this.ui.panelPin &&
        child !== this.ui.selectionHint &&
        !(child as HTMLElement).hidden,
    );
    settings.hidden = selected || !this.open?.process.canEdit;
    selectionBar.classList.toggle('open', selected);
    const anything = selected;
    panelsToggle.hidden = !anything;
    panelsToggle.textContent = this.panelsCollapsed ? messages.expandPanels : messages.collapsePanels;
    panelsToggle.setAttribute('aria-expanded', String(!this.panelsCollapsed));
    selectionBar.classList.toggle('collapsed', this.panelsCollapsed && anything);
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

  /** The role filter keeps its value while the role exists. */
  private renderFilters(): void {
    const chosen = this.roleFilterPicker.value ?? '';
    const exists = this.roles.some((role) => role.key === chosen && !role.deletedAt);
    this.roleFilterPicker.setValue(exists ? chosen : '');
    const tags = this.tagFilter.value.filter((key) => this.tags.some((tag) => tag.key === key));
    this.tagFilter.set(tags, this.tags);
  }

  /**
   * The processes the filters find; `override` replaces single filters, to
   * see what another choice would find. The text matches the name or an
   * element's name; several tags narrow down, a flow needs all (issue #60).
   */
  private matchingProcesses(override: { role?: string; tags?: string[] } = {}): Process[] {
    const text = this.ui.processSearch.value.trim().toLowerCase();
    const role = override.role ?? this.roleFilterPicker.value ?? '';
    const tags = override.tags ?? this.tagFilter.value;
    const elementNames = new Map(this.elements.map((element) => [element.key, element.name.toLowerCase()]));
    const matches = (process: Process) =>
      process.name.toLowerCase().includes(text) ||
      process.elements.some((key) => (elementNames.get(key) ?? key).includes(text));
    return this.processes.filter(
      (process) =>
        !process.titleOnly &&
        (text === '' || matches(process)) &&
        (role === '' || process.roles.includes(role)) &&
        tags.every((tag) => process.tags.includes(tag)),
    );
  }

  /** The name of a flow of the list, if the caller sees it. */
  private flowName(processId: string): string | undefined {
    return processId === '' ? undefined : this.processes.find((process) => process.id === processId)?.name;
  }

  /** The process list with the filters applied. */
  private renderProcessList(): void {
    const text = this.ui.processSearch.value.trim();
    const role = this.roleFilterPicker.value ?? '';
    const tags = this.tagFilter.value;
    const filtered = this.matchingProcesses();
    const filtering = text !== '' || role !== '' || tags.length > 0;
    this.processList.render(
      filtered,
      this.open?.process.id,
      filtering ? messages.noMatches : messages.noProcesses,
      this.tags,
    );
  }

  /** Roles the caller may give a process to: own roles, or all for admins. */
  private ownableRoles(): Role[] {
    const candidates = this.me.isAdmin ? this.roles : this.me.roles;
    return candidates.filter((role) => !role.builtIn && !role.deletedAt);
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
    this.ui.status.title = this.ui.status.textContent;
    await this.loadProcesses();
    open.process = this.processes.find((process) => process.id === open.process.id) ?? open.process;
    return true;
  }

  /** Arranges the draft; Strg+Z undoes it like any other change. */
  private arrange(): void {
    if (!this.isEditing()) {
      return;
    }
    if (this.diagram.arrange()) {
      this.showNotice('success', messages.arranged);
    } else {
      this.showNotice('error', messages.arrangeUnsupported);
    }
  }

  /** Checks the draft and marks its problems; whether it may be deployed. */
  private async check(): Promise<boolean> {
    if (!this.isEditing()) {
      return false;
    }
    const result = await store.validate(await this.diagram.xml(), this.open?.process.visibility, this.open?.process.id);
    if (result.valid) {
      this.clearProblems();
      this.showNotice('success', messages.checkPassed);
      // Deleted elements or data fields still work, but should be replaced (issue #66).
      if (result.hints.length > 0) {
        this.diagram.markProblems(result.hints.flatMap((hint) => (hint.elementId ? [hint.elementId] : [])));
        this.problemPanel.show(result.hints, (id) => this.diagram.nameOf(id), messages.hintsTitle(result.hints.length));
      }
      return true;
    }
    this.hideNotice();
    this.showProblems(result.problems);
    return false;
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
      await this.keepDiagram(open.process.id, version.number);
      this.clearProblems();
      open.versions = await store.listVersions(open.process.id);
      // The draft is now that version, until the next change.
      open.view = { kind: 'draft', asVersion: version.number };
      await this.loadProcesses();
      // The first version makes it startable: "Starten" right away.
      open.process = this.processes.find((process) => process.id === open.process.id) ?? open.process;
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

  /**
   * Sends the drawing of the version just deployed, which is exactly what the
   * modeler shows, for exports (ADR 25). Without it the version still works;
   * an admin can draw missing diagrams later.
   */
  private async keepDiagram(processId: string, number: number): Promise<void> {
    try {
      await store.saveDiagram(processId, number, await this.diagram.svg());
    } catch (error) {
      console.warn('The diagram of the new version could not be kept', error);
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
    ui.processDescription.textContent = open.process.description;
    ui.processDescription.hidden = open.process.description === '';
    ui.lockBadge.hidden = open.process.visibility === 'public';
    ui.documentationBadge.hidden = !open.process.documentationOnly;
    const badge = ui.lockBadge.querySelector('span');
    if (badge) {
      badge.textContent = open.process.visibility === 'secret' ? messages.secretBadge : messages.lockedBadge;
    }
    this.renderOwner(open.process);
    this.renderSettings(open.process);

    this.renderVersionChoice(open);

    const editing = this.isEditing();
    const asVersion = open.view.kind === 'draft' && open.view.asVersion !== undefined;
    ui.arrangeButton.hidden = !editing;
    for (const button of [ui.checkButton, ui.saveButton, ui.deployButton]) {
      button.hidden = !editing || asVersion;
    }
    ui.readOnlyHint.hidden = open.view.kind !== 'version' && !asVersion;
    ui.selectionHint.textContent = editing ? messages.selectionHint : messages.pickToRead;
    ui.readOnlyHint.textContent = asVersion ? messages.editStartsDraft : messages.readOnly;
    ui.desktopHint.hidden = !open.process.canEdit;
    // Deployed and not archived is the precondition. Without the start lane's role the
    // button is greyed and says why when clicked (issue #143); the engine checks it again.
    ui.startButton.hidden =
      open.process.latestVersion === null ||
      open.process.archivedAt !== null ||
      open.process.documentationOnly ||
      !ui.startForm.hidden;
    const missing = missingStartRole(open.process.startRole, this.me.roles.map((role) => role.key));
    ui.startButton.setAttribute('aria-disabled', String(missing !== null));
    ui.startButton.title = missing === null ? '' : messages.onlyRoleStarts(this.roleName(missing));
    // Only a changed draft can go back to the latest version (issue #83).
    ui.discardButton.hidden =
      !editing || asVersion || open.process.latestVersion === null || open.view.kind !== 'draft';
    ui.instancesButton.hidden = open.process.latestVersion === null;
    ui.downloadButton.hidden = !editing && open.view.kind !== 'version';
    this.renderStatus();
  }

  /** Owner as text in the head; as a picker in the settings for those who may hand it over. */
  private renderOwner(process: Process): void {
    const { ui } = this;
    const owner = process.ownerRole;
    const candidates = process.canEdit ? this.ownableRoles() : [];
    const mayHandOver = candidates.length > 0;
    ui.ownerField.hidden = !mayHandOver;
    ui.ownerLabel.textContent = owner === null ? messages.noOwner : messages.ownedBy(this.roleName(owner));
    if (!mayHandOver) {
      return;
    }
    // An owner outside the choice (none yet, or a role that is gone) stays visible.
    this.ownerPicker.setValue(owner ?? undefined, owner === null ? undefined : messages.unknownRoleOption(owner));
  }

  /** Settings for those who may change the flow; closed for everyone else. */
  private renderSettings(process: Process): void {
    const { ui } = this;
    ui.settingsToggle.hidden = !process.canEdit;
    this.renderPanelsToggle();
    if (!process.canEdit) {
      return;
    }
    if (document.activeElement !== ui.renameInput) {
      ui.renameInput.value = process.name;
    }
    if (document.activeElement !== ui.descriptionInput) {
      ui.descriptionInput.value = process.description;
    }
    this.flowTags.set(process.tags, this.tags);
    ui.visibilityPublic.checked = process.visibility === 'public';
    ui.visibilityLocked.checked = process.visibility === 'locked';
    ui.visibilitySecret.checked = process.visibility === 'secret';
    ui.documentationOnly.checked = process.documentationOnly;
    const deployed = process.latestVersion !== null;
    ui.deleteButton.textContent = deployed ? messages.archiveFlow : messages.deleteFlow;
    ui.deleteHint.textContent = deployed ? messages.archiveHint : messages.deleteHint;
  }

  /**
   * The settings live in the column when nothing is selected (issue #111): the
   * button clears the selection and brings the column into view.
   */
  private showSettings(): void {
    this.diagram.clearSelection();
    this.renderPanelsToggle();
    this.peek(this.ui.selectionBar);
    this.ui.renameInput.focus();
  }

  /** Pinning is remembered by the browser; it may refuse storage, then it is for this visit. */
  private wireFloatingBars(): void {
    const { ui } = this;
    const bars: [HTMLButtonElement, HTMLElement, string][] = [
      [ui.flowsPin, ui.flowsSidebar, 'flows'],
      [ui.panelPin, ui.selectionBar, 'panel'],
    ];
    for (const [pin, bar, name] of bars) {
      this.applyPin(pin, bar, readPinned(name));
      pin.addEventListener('click', () => {
        const pinned = pin.getAttribute('aria-pressed') !== 'true';
        writePinned(name, pinned);
        this.applyPin(pin, bar, pinned);
      });
      // Floating, a bar shows while the pointer is on it or on its edge.
      bar.addEventListener('mouseleave', () => this.closeFloating(bar));
    }
    // Back over the diagram, a floating bar gives way, also when the pointer
    // jumped and the bar never saw it leave.
    ui.modeler.parentElement?.addEventListener('mouseenter', () => {
      this.closeFloating(ui.flowsSidebar);
      this.closeFloating(ui.selectionBar);
    });
    ui.flowsEdge.addEventListener('mouseenter', () => this.peek(ui.flowsSidebar));
    ui.panelEdge.addEventListener('mouseenter', () => this.peek(ui.selectionBar));
    ui.flowsOpen.addEventListener('click', () => {
      this.peek(ui.flowsSidebar);
      ui.flowsSidebar.querySelector<HTMLElement>('.process-item, #process-search')?.focus();
    });
  }

  private applyPin(pin: HTMLButtonElement, bar: HTMLElement, pinned: boolean): void {
    pin.setAttribute('aria-pressed', String(pinned));
    const label = pinned ? messages.floatBar : messages.pinBar;
    pin.setAttribute('aria-label', label);
    pin.title = label;
    bar.classList.toggle('floating', !pinned);
    bar.classList.remove('peek');
    if (bar === this.ui.flowsSidebar) {
      this.ui.layout.classList.toggle('flows-floating', !pinned);
      this.ui.flowsOpen.hidden = pinned;
    } else {
      this.ui.layout.classList.toggle('panel-floating', !pinned);
    }
  }

  /** Shows a floating bar until the pointer leaves it. */
  private peek(bar: HTMLElement): void {
    if (bar.classList.contains('floating')) {
      bar.classList.add('peek');
    }
  }

  private closeFloating(bar: HTMLElement): void {
    bar.classList.remove('peek');
    if (bar.contains(document.activeElement) && bar.classList.contains('floating')) {
      (document.activeElement as HTMLElement).blur();
    }
  }


  private async setTags(keys: string[]): Promise<void> {
    const open = this.open;
    if (!open) {
      return;
    }
    open.process = await store.updateProcess(open.process.id, { tags: keys });
    this.processes = this.processes.map((process) => (process.id === open.process.id ? open.process : process));
    // A tag added just now is also one to filter by.
    this.renderFilters();
    this.renderProcessList();
    this.showNotice('success', messages.tagsSaved);
  }

  private async describe(description: string): Promise<void> {
    const open = this.open;
    if (!open) {
      return;
    }
    open.process = await store.updateProcess(open.process.id, { description: description.trim() });
    this.renderToolbar();
    await this.loadProcesses();
    this.showNotice('success', messages.descriptionSaved);
  }

  /** Throws the draft away after asking, like deleting elsewhere (issue #83). */
  private async discardDraft(): Promise<void> {
    const open = this.open;
    if (!open || !window.confirm(messages.discardConfirm)) {
      return;
    }
    await store.discardDraft(open.process.id);
    this.setDirty(false);
    this.open = undefined;
    await this.loadProcesses();
    await this.openProcess(open.process.id);
    this.showNotice('success', messages.draftDiscarded);
  }

  private async rename(name: string): Promise<void> {
    const open = this.open;
    const trimmed = name.trim();
    if (!open || trimmed === '' || trimmed === open.process.name) {
      return;
    }
    open.process = await store.updateProcess(open.process.id, { name: trimmed });
    // The Store named the saved draft; naming the open one is no change of the modeller.
    const unsaved = this.dirty;
    this.diagram.nameFlow(trimmed);
    this.setDirty(unsaved);
    this.renderToolbar();
    await this.loadProcesses();
    this.showNotice('success', messages.renamed(trimmed));
  }

  /** Only documents the open flow, or lets it be started again (issue #153). */
  private async setDocumentationOnly(only: boolean): Promise<void> {
    const open = this.open;
    if (!open || open.process.documentationOnly === only) {
      return;
    }
    open.process = await store.updateProcess(open.process.id, { documentationOnly: only });
    this.processes = this.processes.map((process) => (process.id === open.process.id ? open.process : process));
    this.renderToolbar();
    this.renderProcessList();
    this.showNotice('success', messages.documentationOnlyChanged(open.process.name, only));
  }

  /**
   * Changes who sees the open flow (issue #73). Unsaved changes are saved first,
   * because the Store checks the saved draft; if it lets everyone in, the
   * elements are shown.
   */
  private async setVisibility(visibility: Visibility): Promise<void> {
    const open = this.open;
    if (!open || open.process.visibility === visibility) {
      return;
    }
    try {
      if (visibility !== 'public' && this.dirty && !(await this.save())) {
        return;
      }
      open.process = await store.updateProcess(open.process.id, { visibility });
    } catch (error) {
      if (error instanceof ApiError && error.code === 'everyone_in_locked_process') {
        const ids = (error.details as { elementIds?: string[] } | undefined)?.elementIds ?? [];
        this.showProblems(ids.map((elementId) => ({ code: error.code, elementId, message: '' })));
      }
      throw error;
    } finally {
      this.renderToolbar();
    }
    await this.loadProcesses();
    this.showNotice(
      'success',
      messages.visibilityChanged(open.process.name, visibility),
    );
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
    const view = this.open?.view;
    if (!this.isEditing() || (view?.kind === 'draft' && view.asVersion !== undefined)) {
      this.ui.status.textContent = '';
    } else if (this.dirty) {
      this.ui.status.textContent = messages.unsaved;
    } else if (draftUpdatedAt) {
      this.ui.status.textContent = messages.savedAt(formatDateTime(draftUpdatedAt));
    } else {
      this.ui.status.textContent = '';
    }
    // The row may cut it short beside the actions.
    this.ui.status.title = this.ui.status.textContent;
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
    const view = this.open?.view;
    if (dirty && view?.kind === 'draft' && view.asVersion !== undefined) {
      // The first change turns the shown version into the draft.
      delete view.asVersion;
      this.renderToolbar();
      return;
    }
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
    if (visible && !this.ui.importForm.form.hidden) {
      this.importForm.close();
    }
    this.ui.newProcessForm.hidden = !visible;
    this.ui.newProcessButton.hidden = visible || owners.length === 0;
    this.ui.importButton.hidden = this.ui.newProcessButton.hidden;
    if (visible) {
      this.newOwnerPicker.setValue(this.presetOwner());
      this.ui.newProcessName.value = '';
      this.ui.newProcessVisibility.value = 'public';
      this.ui.newProcessName.focus();
    }
  }

  /** The owner a new flow gets unless picked: the only choice, or the caller's own role if there is just one. */
  private presetOwner(): string | undefined {
    const owners = this.ownableRoles();
    const own = this.me.roles.filter((role) => !role.builtIn);
    return (owners.length === 1 ? owners[0] : own.length === 1 ? own[0] : undefined)?.key;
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

/** Whether a bar is pinned (issue #111); pinned unless the browser remembers otherwise. */
function readPinned(name: string): boolean {
  try {
    return localStorage.getItem(`flowy.pinned.${name}`) !== 'false';
  } catch {
    return true;
  }
}

function writePinned(name: string, pinned: boolean): void {
  try {
    localStorage.setItem(`flowy.pinned.${name}`, String(pinned));
  } catch {
    // Without storage the choice holds for this visit.
  }
}
