import type { Me } from './api/directory';
import { ApiError } from './api/http';
import { type Problem, type Process, type VersionSummary, problemsOf, store } from './api/store';
import { create, formatDateTime, formatTime } from './dom';
import { emptyDiagram } from './empty-diagram';
import { Diagram } from './features/diagram/diagram';
import { ProblemPanel } from './features/problems/problem-panel';
import { ProcessList } from './features/processes/process-list';
import { messages } from './messages';

/** Elements of index.html the app works with. */
export interface Ui {
  user: HTMLElement;
  newProcessButton: HTMLButtonElement;
  newProcessForm: HTMLFormElement;
  newProcessName: HTMLInputElement;
  newProcessCancel: HTMLButtonElement;
  processList: HTMLElement;
  toolbar: HTMLElement;
  processName: HTMLElement;
  versionSelect: HTMLSelectElement;
  status: HTMLElement;
  checkButton: HTMLButtonElement;
  saveButton: HTMLButtonElement;
  deployButton: HTMLButtonElement;
  notice: HTMLElement;
  empty: HTMLElement;
  modeler: HTMLElement;
  viewer: HTMLElement;
  problems: HTMLElement;
  problemsTitle: HTMLElement;
  problemList: HTMLElement;
}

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
  private open: OpenProcess | undefined;
  private dirty = false;

  constructor(
    private readonly me: Me,
    private readonly ui: Ui,
  ) {
    this.diagram = new Diagram(ui.modeler, ui.viewer, () => this.setDirty(true));
    this.processList = new ProcessList(ui.processList, (id) => void this.run(() => this.openProcess(id)));
    this.problemPanel = new ProblemPanel(ui.problems, ui.problemsTitle, ui.problemList, (id) =>
      this.diagram.focus(id),
    );
  }

  async start(): Promise<void> {
    this.ui.user.textContent = this.me.name ?? this.me.email ?? this.me.userId;
    this.ui.newProcessButton.hidden = !this.me.isAdmin;
    this.bindEvents();
    await this.run(() => this.loadProcesses());
  }

  private bindEvents(): void {
    const { ui } = this;
    ui.newProcessButton.addEventListener('click', () => this.toggleNewProcessForm(true));
    ui.newProcessCancel.addEventListener('click', () => this.toggleNewProcessForm(false));
    ui.newProcessForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.createProcess(ui.newProcessName.value));
    });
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
    this.processList.render(this.processes, this.open?.process.id);
  }

  private async createProcess(name: string): Promise<void> {
    if (!this.confirmDiscard()) {
      return;
    }
    const process = await store.createProcess(name.trim());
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
    const view: View = this.me.isAdmin
      ? { kind: 'draft' }
      : latest
        ? { kind: 'version', number: latest.number }
        : { kind: 'none' };
    this.open = { process, versions, view };
    this.processList.render(this.processes, processId);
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
    return emptyDiagram(open.process.name);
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
    if (this.me.isAdmin) {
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
    this.renderStatus();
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
    return this.me.isAdmin && this.open?.view.kind === 'draft';
  }

  /** Asks before unsaved changes would be lost; true if it is fine to go on. */
  private confirmDiscard(): boolean {
    return !this.dirty || window.confirm(messages.discardChanges);
  }

  private toggleNewProcessForm(visible: boolean): void {
    this.ui.newProcessForm.hidden = !visible;
    this.ui.newProcessButton.hidden = visible || !this.me.isAdmin;
    if (visible) {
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
