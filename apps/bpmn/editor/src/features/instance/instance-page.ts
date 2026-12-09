import NavigatedViewer from 'bpmn-js/lib/NavigatedViewer';
import type Canvas from 'diagram-js/lib/core/Canvas';
import type ElementRegistry from 'diagram-js/lib/core/ElementRegistry';

import { type Instance, type InstanceEvent, engine } from '../../api/engine';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { flowyModdle } from '../diagram/flowy-moddle';
import { Names } from '../tasks/names';

/** Elements of the instance page in index.html. */
export interface InstanceUi {
  title: HTMLElement;
  meta: HTMLElement;
  status: HTMLElement;
  diagram: HTMLElement;
  open: HTMLElement;
  history: HTMLElement;
  notice: HTMLElement;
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

  constructor(
    private readonly ui: InstanceUi,
    private readonly describeError: (error: unknown) => string,
  ) {}

  async show(params: URLSearchParams): Promise<void> {
    const id = params.get('id') ?? '';
    this.ui.notice.hidden = true;
    try {
      const [instance, xml] = await Promise.all([engine.getInstance(id), engine.instanceDiagram(id), this.names.load()]);
      this.renderHead(instance);
      await this.renderDiagram(xml, instance);
      this.renderOpen(instance);
      this.renderHistory(instance);
    } catch (error) {
      console.error('Instance view failed', error);
      this.ui.notice.textContent = this.describeError(error);
      this.ui.notice.dataset.kind = 'error';
      this.ui.notice.hidden = false;
    }
  }

  private renderHead(instance: Instance): void {
    const running = instance.completedAt === null;
    this.ui.title.textContent = instance.process.name;
    this.ui.meta.textContent = `${messages.version(instance.process.version)} · ${messages.startedBy(
      this.names.person(instance.startedBy.id, instance.startedBy.name),
      formatDateTime(instance.startedAt),
    )}`;
    this.ui.status.className = `badge ${running ? 'badge-running' : 'badge-done'}`;
    this.ui.status.textContent = running
      ? messages.statusRunning
      : messages.instanceCompleted(formatDateTime(instance.completedAt ?? ''));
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
  }

  private renderOpen(instance: Instance): void {
    const open = instance.tasks.filter((task) => task.completedAt === null);
    this.ui.open.replaceChildren(
      ...(open.length === 0
        ? [create('li', { className: 'muted', text: messages.nothingOpen })]
        : open.map((task) =>
            create('li', {}, [
              create('span', { className: 'user-name', text: task.name }),
              create('span', {
                className: 'muted',
                text: task.role !== null ? messages.forRole(this.names.role(task.role)) : messages.forPerson(this.names.person(task.assignee ?? '')),
              }),
            ]),
          )),
    );
  }

  private renderHistory(instance: Instance): void {
    const tasks = new Map(instance.tasks.map((task) => [task.id, task.name]));
    const entries = (instance.events ?? []).map((event) => this.historyEntry(event, tasks));
    this.ui.history.replaceChildren(...entries);
  }

  private historyEntry(event: InstanceEvent, tasks: Map<string, string>): HTMLElement {
    const who = this.names.person(event.actor);
    const task = tasks.get(event.taskId ?? '') ?? event.nodeId ?? '';
    const lines: HTMLElement[] = [];
    switch (event.kind) {
      case 'started':
        lines.push(create('span', { text: messages.historyStarted(who) }));
        break;
      case 'task_opened': {
        const target = event.details.role
          ? messages.forRole(this.names.role(event.details.role))
          : messages.forPerson(this.names.person(event.details.assignee ?? ''));
        lines.push(create('span', { className: 'muted', text: messages.historyOpened(task, target) }));
        break;
      }
      case 'task_completed': {
        const deputy = event.details.onBehalfOf ? messages.asDeputyForShort(this.names.person(event.details.onBehalfOf)) : '';
        lines.push(create('span', { text: messages.historyCompleted(who, task) + deputy }));
        for (const [gateway, flow] of Object.entries(event.details.choices ?? {})) {
          lines.push(
            create('span', {
              className: 'history-choice',
              text: messages.historyChoice(this.label(gateway) ?? messages.decision, this.label(flow) ?? flow),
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
    }
    return create('li', { className: `history-item history-${event.kind}` }, [
      create('time', { className: 'muted', text: formatDateTime(event.at) }),
      create('div', { className: 'history-body' }, lines),
    ]);
  }

  /** The name of a gateway or sequence flow in the shown BPMN. */
  private label(id: string): string | undefined {
    const element = this.viewer?.get<ElementRegistry>('elementRegistry').get(id) as DiagramElement | undefined;
    return element?.businessObject?.name;
  }
}
