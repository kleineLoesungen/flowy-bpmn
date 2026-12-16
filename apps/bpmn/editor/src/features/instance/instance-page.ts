import NavigatedViewer from 'bpmn-js/lib/NavigatedViewer';
import type Canvas from 'diagram-js/lib/core/Canvas';
import type ElementRegistry from 'diagram-js/lib/core/ElementRegistry';

import {
  AUTOMATION_ACTOR,
  type AutomationResult,
  type Instance,
  type InstanceEvent,
  type InstanceStatus,
  type InstanceValue,
  engine,
} from '../../api/engine';
import { create, formatDateTime } from '../../dom';
import { inLanguage, messages } from '../../messages';
import { flowyModdle } from '../diagram/flowy-moddle';
import { dueBadge, shortDay } from '../tasks/due';
import { formatValue } from '../tasks/field-form';
import { Names } from '../tasks/names';

/** Elements of the instance page in index.html. */
export interface InstanceUi {
  title: HTMLElement;
  meta: HTMLElement;
  /** Link to the flow, with its version (issue #83). */
  flow: HTMLElement;
  /** Renaming by the creator, the owner role and admins (issue #83). */
  rename: HTMLButtonElement;
  renameForm: HTMLFormElement;
  renameInput: HTMLInputElement;
  renameCancel: HTMLButtonElement;
  /** Link to the instance whose call task started this one (ADR 19). */
  parent: HTMLElement;
  status: HTMLElement;
  diagram: HTMLElement;
  open: HTMLElement;
  /** The data pool (ADR 15). */
  data: HTMLElement;
  dataSection: HTMLElement;
  /** Documents of document tasks, to download (ADR 18). */
  documents: HTMLElement;
  documentsSection: HTMLElement;
  history: HTMLElement;
  notice: HTMLElement;
  /** Withdraw (own instance) or cancel, with an optional reason (#41). */
  end: HTMLButtonElement;
  endForm: HTMLFormElement;
  endComment: HTMLTextAreaElement;
  endConfirm: HTMLButtonElement;
  endKeep: HTMLButtonElement;
  /** Moves an ended instance to the trash (issue #66). */
  remove: HTMLButtonElement;
}

/** Badge class and text of a status; `at` is when it ended. */
export function statusBadge(status: InstanceStatus, at: string): { className: string; text: string; detail: string } {
  switch (status) {
    case 'running':
      return { className: 'badge badge-running', text: messages.statusRunning, detail: messages.statusRunning };
    case 'completed':
      return { className: 'badge badge-done', text: messages.statusDone, detail: messages.instanceCompleted(at) };
    case 'withdrawn':
      return { className: 'badge badge-ended', text: messages.statusWithdrawn, detail: messages.instanceWithdrawn(at) };
    case 'cancelled':
      return { className: 'badge badge-ended', text: messages.statusCancelled, detail: messages.instanceCancelled(at) };
  }
}

/** Markers for the states of BPMN elements; see style.css. */
const MARKERS = { done: 'flowy-done', active: 'flowy-active', todo: 'flowy-todo' } as const;

interface DiagramElement {
  id: string;
  type: string;
  businessObject?: { name?: string; $instanceOf?: (type: string) => boolean };
}

/**
 * One instance: the BPMN of its version with every step coloured as done,
 * in progress or not started, the open tasks, and the history with comments
 * (issue #29). Reached from tasks, "Demnächst" and the instance list via
 * `#instance?id=<id>`.
 */
export class InstancePage {
  private readonly names = new Names();
  private viewer: NavigatedViewer | undefined;
  private instanceId = '';

  constructor(
    private readonly ui: InstanceUi,
    private readonly describeError: (error: unknown) => string,
    private readonly userId: string,
  ) {
    ui.end.addEventListener('click', () => {
      ui.endForm.hidden = false;
      ui.end.hidden = true;
      ui.endComment.focus();
    });
    ui.endKeep.addEventListener('click', () => this.closeEndForm());
    ui.endForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.end();
    });
    ui.remove.addEventListener('click', () => void this.remove());
    ui.rename.addEventListener('click', () => this.toggleRename(true));
    ui.renameCancel.addEventListener('click', () => this.toggleRename(false));
    ui.renameForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.rename();
    });
  }

  private toggleRename(show: boolean): void {
    this.ui.renameForm.hidden = !show;
    this.ui.rename.hidden = show || this.shown?.canRename !== true;
    if (show) {
      this.ui.renameInput.value = this.shown?.name ?? '';
      this.ui.renameInput.select();
    }
  }

  private async rename(): Promise<void> {
    try {
      const instance = await engine.renameInstance(this.instanceId, this.ui.renameInput.value.trim());
      this.render(instance);
      this.toggleRename(false);
      this.ui.notice.textContent = messages.instanceRenamed;
      this.ui.notice.dataset.kind = 'success';
      this.ui.notice.hidden = false;
    } catch (error) {
      this.showError(error);
    }
  }

  /** To the trash, then back to the list: the instance is gone from here. */
  private async remove(): Promise<void> {
    if (!window.confirm(messages.deleteInstanceConfirm)) {
      return;
    }
    try {
      await engine.deleteInstance(this.instanceId);
      // The list says where it went.
      // Replaces the entry, so going back does not lead to the deleted instance.
      location.replace('#instances?deleted=1');
    } catch (error) {
      this.ui.notice.textContent = this.describeError(error);
      this.ui.notice.dataset.kind = 'error';
      this.ui.notice.hidden = false;
    }
  }

  /** The instance last rendered. */
  private shown: Instance | undefined;

  async show(params: URLSearchParams): Promise<void> {
    this.instanceId = params.get('id') ?? '';
    this.ui.notice.hidden = true;
    this.closeEndForm();
    await this.load();
    // Just started from a flow, with no task for the starter (issue #69).
    if (params.get('started') === '1' && this.ui.notice.hidden && this.shown?.id === this.instanceId) {
      this.ui.notice.textContent =
        this.shown.completedAt === null ? messages.startedNoTaskForYou : messages.instanceStartedAndDone;
      this.ui.notice.dataset.kind = 'success';
      this.ui.notice.hidden = false;
    }
  }

  private async load(): Promise<void> {
    const id = this.instanceId;
    try {
      const [instance, xml] = await Promise.all([engine.getInstance(id), engine.instanceDiagram(id), this.names.load()]);
      // The diagram first: the history names gateways and paths from it.
      await this.renderDiagram(xml, instance);
      this.render(instance);
    } catch (error) {
      this.showError(error);
    }
  }

  private render(instance: Instance): void {
    this.shown = instance;
    this.renderHead(instance);
    this.renderOpen(instance);
    this.renderData(instance);
    this.renderDocuments(instance);
    this.renderHistory(instance);
  }

  /** Documents with a download link; the newest of a task last. */
  private renderDocuments(instance: Instance): void {
    const documents = instance.documents ?? [];
    this.ui.documentsSection.hidden = documents.length === 0;
    this.ui.documents.replaceChildren(
      ...documents.map((document) => {
        const link = create('a', { className: 'document-link', text: document.name });
        link.href = engine.documentUrl(instance.id, document.id);
        link.download = document.name;
        link.title = messages.download;
        return create('li', {}, [
          link,
          create('span', {
            className: 'muted',
            text: [
              messages.fileSize(document.size),
              formatDateTime(document.createdAt),
              ...(document.fromInstanceId ? [messages.documentHandedOver] : []),
            ].join(' · '),
          }),
        ]);
      }),
    );
  }

  /**
   * Every data field of the flow with its value, who set it last and when.
   * Empty fields show that they are not entered yet; values of fields the
   * version no longer has follow at the end.
   */
  private renderData(instance: Instance): void {
    const values = instance.values ?? [];
    const fields = instance.dataFields ?? [];
    const byKey = new Map(values.map((entry) => [entry.key, entry]));
    const entries = fields.map((field) => {
      const value = byKey.get(field.key);
      byKey.delete(field.key);
      return this.dataEntry(field.label, field.type, value, field.fixed);
    });
    for (const value of byKey.values()) {
      entries.push(this.dataEntry(value.label, value.type, value, false));
    }
    this.ui.dataSection.hidden = entries.length === 0;
    this.ui.data.replaceChildren(...entries);
  }

  private dataEntry(label: string, type: string, value: InstanceValue | undefined, fixed: boolean): HTMLElement {
    const detail = create('dd', {});
    if (value) {
      detail.append(
        create('span', { className: 'data-value', text: formatValue(type, value.value) }),
        create('span', {
          className: 'muted',
          text: messages.valueChangedBy(
            value.changedBy === AUTOMATION_ACTOR ? messages.automatic : this.names.person(value.changedBy),
            formatDateTime(value.changedAt),
          ),
        }),
      );
    } else {
      detail.append(create('span', { className: 'muted', text: messages.notEntered }));
    }
    if (fixed && value) {
      detail.append(create('span', { className: 'type-badge', text: messages.fixedBadge }));
    }
    return create('div', { className: value ? 'data-entry' : 'data-entry empty' }, [create('dt', { text: label }), detail]);
  }

  /** Withdraws or cancels after the confirmation in the form. */
  private async end(): Promise<void> {
    this.ui.endConfirm.disabled = true;
    try {
      const instance = await engine.cancelInstance(this.instanceId, this.ui.endComment.value);
      this.closeEndForm();
      await this.load();
      this.ui.notice.textContent = instance.status === 'withdrawn' ? messages.withdrawn : messages.cancelled;
      this.ui.notice.dataset.kind = 'success';
      this.ui.notice.hidden = false;
    } catch (error) {
      this.showError(error);
    } finally {
      this.ui.endConfirm.disabled = false;
    }
  }

  private closeEndForm(): void {
    this.ui.endForm.hidden = true;
    this.ui.endComment.value = '';
  }

  private showError(error: unknown): void {
    console.error('Instance view failed', error);
    this.ui.notice.textContent = this.describeError(error);
    this.ui.notice.dataset.kind = 'error';
    this.ui.notice.hidden = false;
  }

  private renderHead(instance: Instance): void {
    this.ui.title.textContent = instance.name;
    const flow = create('a', { text: messages.flowLink(instance.process.name, instance.process.version) });
    flow.href = `#processes?${new URLSearchParams({ id: instance.process.id }).toString()}`;
    this.ui.flow.replaceChildren(flow);
    this.ui.rename.hidden = instance.canRename !== true || !this.ui.renameForm.hidden;
    // The likely end moves with every step (ADR 22).
    this.ui.meta.textContent = [
      messages.startedBy(this.names.person(instance.startedBy.id, instance.startedBy.name), formatDateTime(instance.startedAt)),
      ...(instance.estimatedEnd === undefined ? [] : [messages.estimatedEnd(shortDay(instance.estimatedEnd))]),
    ].join(' · ');
    const parent = instance.parent;
    this.ui.parent.hidden = parent === undefined;
    if (parent) {
      const link = create('a', {
        text: parent.processName ? messages.startedFrom(parent.processName) : messages.startedFromUnknown,
      });
      link.href = `#instance?id=${encodeURIComponent(parent.id)}`;
      this.ui.parent.replaceChildren(link);
    }
    const badge = statusBadge(instance.status, instance.completedAt === null ? '' : formatDateTime(instance.completedAt));
    this.ui.status.className = badge.className;
    this.ui.status.textContent = badge.detail;
    const own = instance.startedBy.id === this.userId;
    this.ui.end.textContent = own ? messages.withdraw : messages.cancelInstance;
    this.ui.endConfirm.textContent = own ? messages.withdrawConfirm : messages.cancelConfirm;
    this.ui.end.hidden = instance.canCancel !== true || !this.ui.endForm.hidden;
    this.ui.remove.hidden = instance.canDelete !== true;
  }

  private async renderDiagram(xml: string, instance: Instance): Promise<void> {
    this.viewer ??= new NavigatedViewer({
      container: this.ui.diagram,
      moddleExtensions: { flowy: flowyModdle },
    });
    await this.viewer.importXML(xml);
    const canvas = this.viewer.get<Canvas>('canvas');
    const registry = this.viewer.get<ElementRegistry>('elementRegistry');
    const progress = instance.progress ?? { done: [], active: [], flows: [] };
    for (const element of registry.getAll() as DiagramElement[]) {
      const isFlow = element.type === 'bpmn:SequenceFlow';
      const isNode = element.businessObject?.$instanceOf?.('bpmn:FlowNode') === true;
      if (!isFlow && !isNode) {
        continue;
      }
      const state = progress.active.includes(element.id)
        ? MARKERS.active
        : progress.done.includes(element.id) || progress.flows.includes(element.id)
          ? MARKERS.done
          : MARKERS.todo;
      canvas.addMarker(element.id, state);
    }
    canvas.zoom('fit-viewport');
    // On wide screens the diagram keeps some room to the edge (issue #83).
    if (window.matchMedia('(min-width: 48rem)').matches) {
      const box = canvas.viewbox();
      canvas.zoom(canvas.zoom() * 0.9, { x: box.x + box.width / 2, y: box.y + box.height / 2 });
    }
  }

  private renderOpen(instance: Instance): void {
    const open = instance.tasks.filter((task) => task.completedAt === null);
    this.ui.open.replaceChildren(
      ...(open.length === 0
        ? [create('li', { className: 'muted', text: instance.status === 'completed' ? messages.nothingOpen : messages.nothingOpenEnded })]
        : open.map((task) =>
            create('li', {}, [
              create('span', { className: 'user-name', text: task.name }),
              create('span', {
                className: 'muted',
                text:
                  task.childId !== undefined
                    ? messages.callWaiting
                    : task.action && task.action !== 'call'
                      ? messages.automationRunning
                      : task.role !== null
                        ? [
                            messages.forRole(this.names.role(task.role)),
                            ...(task.assignedTo === undefined
                              ? []
                              : [messages.assignedTo(this.names.person(task.assignedTo))]),
                          ].join(' · ')
                        : messages.forPerson(this.names.person(task.assignee ?? '')),
              }),
              ...(task.dueOn === undefined ? [] : [dueBadge(task.dueOn)]),
              ...(task.childId === undefined ? [] : [childLink(task.childId)]),
              ...(task.lastError
                ? [
                    create('span', {
                      className: 'automation-error',
                      text: messages.automationRetry(task.attempts ?? 1, inLanguage(task.lastErrors, task.lastError)),
                    }),
                  ]
                : []),
            ]),
          )),
    );
  }

  private renderHistory(instance: Instance): void {
    const tasks = new Map(instance.tasks.map((task) => [task.id, task.name]));
    // An automatic task tells what it did when it is done; that it opened is noise.
    const entries = (instance.events ?? [])
      .filter((event) => !(event.kind === 'task_opened' && event.details.action && event.details.action !== 'call'))
      .map((event) => this.historyEntry(event, tasks));
    this.ui.history.replaceChildren(...entries);
  }

  private historyEntry(event: InstanceEvent, tasks: Map<string, string>): HTMLElement {
    const who = event.actor === AUTOMATION_ACTOR ? messages.automatic : this.names.person(event.actor);
    const task = tasks.get(event.taskId ?? '') ?? event.nodeId ?? '';
    const lines: HTMLElement[] = [];
    switch (event.kind) {
      case 'started':
        lines.push(create('span', { text: messages.historyStarted(who) }));
        if (event.details.documents && event.details.documents.length > 0) {
          lines.push(create('span', { className: 'muted', text: messages.historyHandedOver(event.details.documents.join(', ')) }));
        }
        for (const change of event.details.values ?? []) {
          lines.push(
            create('span', { className: 'history-value', text: messages.historyValueSet(change.label, formatValue(change.type, change.value)) }),
          );
        }
        break;
      case 'call_started':
        lines.push(create('span', { text: messages.historyCallStarted(who, event.details.process ?? task) }));
        if (event.details.child) {
          lines.push(childLink(event.details.child));
        }
        break;
      case 'call_ended':
        lines.push(create('span', { text: messages.historyCallEnded(task, event.details.reason) }));
        break;
      case 'assigned':
        lines.push(
          create('span', {
            text:
              event.details.to === null || event.details.to === undefined
                ? messages.historyUnassigned(who, task)
                : messages.historyAssigned(who, task, this.names.person(event.details.to)),
          }),
        );
        break;
      case 'reminded':
        lines.push(
          create('span', {
            className: 'muted',
            text: messages.historyReminded(task, event.details.dueOn ? shortDay(event.details.dueOn) : '', event.details.overdue === true),
          }),
        );
        break;
      case 'renamed':
        lines.push(create('span', { text: messages.historyRenamed(who, event.details.previous ?? '', event.details.name ?? '') }));
        break;
      case 'task_opened': {
        const target = event.details.action && event.details.action !== 'call'
          ? messages.automationRunning
          : event.details.role
            ? messages.forRole(this.names.role(event.details.role))
            : messages.forPerson(this.names.person(event.details.assignee ?? ''));
        lines.push(create('span', { className: 'muted', text: messages.historyOpened(task, target) }));
        break;
      }
      case 'task_completed': {
        const deputy = event.details.onBehalfOf ? messages.asDeputyForShort(this.names.person(event.details.onBehalfOf)) : '';
        const automation = event.details.automation;
        if (automation?.action === 'call') {
          lines.push(create('span', { text: messages.historyCallDone(task) }));
          if (automation.child) {
            lines.push(childLink(automation.child));
          }
        } else if (automation) {
          lines.push(...this.automationLines(task, automation));
        } else {
          lines.push(create('span', { text: messages.historyCompleted(who, task) + deputy }));
        }
        for (const [gateway, flow] of Object.entries(event.details.choices ?? {})) {
          lines.push(
            create('span', {
              className: 'history-choice',
              text: messages.historyChoice(this.label(gateway) ?? messages.decision, this.label(flow) ?? flow),
            }),
          );
        }
        for (const change of event.details.values ?? []) {
          const value = formatValue(change.type, change.value);
          lines.push(
            create('span', {
              className: 'history-value',
              text:
                change.previous === null || change.previous === undefined
                  ? messages.historyValueSet(change.label, value)
                  : messages.historyValueChanged(change.label, formatValue(change.type, change.previous), value),
            }),
          );
        }
        if (event.details.comment) {
          lines.push(create('blockquote', { className: 'history-comment', text: event.details.comment }));
        }
        break;
      }
      case 'completed':
        lines.push(create('span', { text: messages.historyCompletedInstance }));
        break;
      case 'withdrawn':
      case 'cancelled': {
        lines.push(create('span', { text: event.kind === 'withdrawn' ? messages.historyWithdrawn(who) : messages.historyCancelled(who) }));
        const open = (event.details.openTasks ?? []).map((id) => this.label(id) ?? id);
        if (open.length > 0) {
          lines.push(create('span', { className: 'muted', text: messages.historyOpenTasks(open.join(', ')) }));
        }
        if (event.details.byParent) {
          lines.push(create('span', { className: 'muted', text: messages.historyWithParent }));
        }
        if (event.details.comment) {
          lines.push(create('blockquote', { className: 'history-comment', text: event.details.comment }));
        }
        break;
      }
    }
    return create('li', { className: `history-item history-${event.kind}` }, [
      create('time', { className: 'muted', text: formatDateTime(event.at) }),
      create('div', { className: 'history-body' }, lines),
    ]);
  }

  /** What an automatic task did: success with details, or the error it went on with. */
  private automationLines(task: string, result: AutomationResult): HTMLElement[] {
    if (!result.ok) {
      const why = inLanguage(result.errors, result.error ?? '');
      return [create('span', { className: 'automation-error', text: messages.historyAutomationFailed(task, why) })];
    }
    const details: string[] = [];
    if (result.status !== undefined) {
      details.push(messages.historyWebhookStatus(result.status));
    }
    if (result.recipients !== undefined) {
      details.push(messages.historyMailSent(result.recipients));
    }
    if (result.document !== undefined) {
      details.push(messages.historyDocument(result.document));
    }
    if (result.ignored && result.ignored.length > 0) {
      details.push(messages.historyIgnored(result.ignored.join(', ')));
    }
    const lines = [create('span', { text: messages.historyAutomation(task) })];
    if (details.length > 0) {
      lines.push(create('span', { className: 'muted', text: details.join(' · ') }));
    }
    return lines;
  }

  /** The name of a gateway or sequence flow in the shown BPMN. */
  private label(id: string): string | undefined {
    const element = this.viewer?.get<ElementRegistry>('elementRegistry').get(id) as DiagramElement | undefined;
    return element?.businessObject?.name;
  }
}

/** A link to an instance started by a call task (ADR 19). */
function childLink(id: string): HTMLElement {
  const link = create('a', { className: 'history-link', text: messages.callOpenChild });
  link.href = `#instance?id=${encodeURIComponent(id)}`;
  return link;
}
