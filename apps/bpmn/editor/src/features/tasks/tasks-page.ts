import { type Choices, type Task, type UpcomingTask, engine } from '../../api/engine';
import { ApiError } from '../../api/http';
import { avatar, create, defaultInstanceName, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { FieldForm } from './field-form';
import { Names, instanceLink } from './names';

/** Elements of the tasks page in index.html. */
export interface TasksUi {
  taskList: HTMLElement;
  upcomingList: HTMLElement;
  notice: HTMLElement;
}

/**
 * The start page: the open tasks the user may complete, with the paths to
 * choose and an optional comment, and the tasks coming up (ADR 12, #29).
 */
export class TasksPage {
  private readonly names = new Names();

  constructor(
    private readonly ui: TasksUi,
    private readonly describeError: (error: unknown) => string,
    /** Name of the signed-in person, for the default name of started instances. */
    private readonly me: string,
  ) {}

  /** `task` focuses one task, e.g. the first of an instance just started (issue #69). */
  async show(params?: URLSearchParams): Promise<void> {
    this.ui.notice.hidden = true;
    await this.run(async () => {
      await this.names.load();
      await this.load();
    });
    const id = params?.get('task');
    const card = id ? this.ui.taskList.querySelector<HTMLElement>(`[data-task-id="${CSS.escape(id)}"]`) : null;
    if (!card) {
      return;
    }
    card.classList.add('focused');
    card.scrollIntoView({ block: 'start' });
    card.querySelector<HTMLElement>('input, select, textarea')?.focus({ preventScroll: true });
    if (params?.get('started') === '1') {
      this.notify('success', messages.startedYourTask);
    }
  }

  private async load(): Promise<void> {
    const [tasks, upcoming] = await Promise.all([engine.myTasks(), engine.upcomingTasks()]);
    this.renderTasks(tasks);
    this.renderUpcoming(upcoming);
  }

  private async complete(task: Task, choices: Choices, comment: string, fields: FieldForm): Promise<void> {
    try {
      await engine.complete(task.id, choices, comment, fields.values());
    } catch (error) {
      if (error instanceof ApiError) {
        const details = error.details as { key?: string; keys?: string[] } | undefined;
        fields.mark(details?.keys ?? (details?.key ? [details.key] : []));
      }
      throw error;
    }
    await this.load();
    this.notify('success', messages.taskCompleted(task.name));
  }

  private renderTasks(tasks: Task[]): void {
    if (tasks.length === 0) {
      this.ui.taskList.replaceChildren(create('li', { className: 'muted', text: messages.noTasks }));
      return;
    }
    this.ui.taskList.replaceChildren(...tasks.map((task) => this.taskItem(task)));
  }

  private taskItem(task: Task): HTMLElement {
    if (task.call) {
      return this.callItem(task, task.call);
    }
    const form = create('form', { className: 'task-form' });
    const fieldsets = task.decisions.map((decision, index) => {
      const radios = decision.options.map((option) => {
        const input = create('input');
        input.type = 'radio';
        input.name = `${task.id}-${decision.gateway}`;
        input.value = option.flow;
        // The first decision is always on the path; later ones may not be.
        input.required = index === 0;
        return create('label', { className: 'choice' }, [input, create('span', { text: option.name ?? option.flow })]);
      });
      return create('fieldset', {}, [create('legend', { text: decision.name ?? messages.decision }), ...radios]);
    });
    const fields = new FieldForm(task.fields, task.values);
    const comment = create('textarea', { className: 'task-comment' });
    comment.rows = 2;
    comment.maxLength = 2000;
    comment.placeholder = messages.commentPlaceholder;
    comment.setAttribute('aria-label', messages.commentFor(task.name));
    const done = create('button', { className: 'primary', text: messages.completeTask });
    done.type = 'submit';
    form.replaceChildren(fields.element, ...fieldsets, comment, done);
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      const choices: Choices = {};
      for (const decision of task.decisions) {
        const chosen = form.querySelector<HTMLInputElement>(
          `input[name="${CSS.escape(`${task.id}-${decision.gateway}`)}"]:checked`,
        );
        if (chosen) {
          choices[decision.gateway] = chosen.value;
        }
      }
      done.disabled = true;
      void this.run(() => this.complete(task, choices, comment.value, fields)).finally(() => {
        done.disabled = false;
      });
    });
    const card = create('li', { className: 'task-card' }, [
      create('div', { className: 'task-title', text: task.name }),
      this.context(task.process.name, task.process.version, task.startedBy.id, task.startedBy.name, task.startedAt),
      create('div', { className: 'task-for', text: this.assignment(task) }),
      form,
      instanceLink(task.instanceId),
    ]);
    card.dataset.taskId = task.id;
    return card;
  }

  /**
   * A call task (ADR 19): starting it creates the instance of another flow
   * with the user as creator; then it goes on there, at the first own task.
   */
  private callItem(task: Task, call: NonNullable<Task['call']>): HTMLElement {
    const flow = call.processName ?? messages.callAnotherFlow;
    const start = create('button', { className: 'primary', text: messages.callStart(flow) });
    start.type = 'button';
    start.addEventListener('click', () => {
      start.disabled = true;
      void this.run(async () => {
        // A secret flow has no name to show; then the engine names the instance.
        const name = call.processName === null ? '' : defaultInstanceName(call.processName, this.me);
        const child = await engine.startCall(task.id, name);
        const mine = (await engine.myTasks()).find((candidate) => candidate.instanceId === child.id);
        location.hash = mine
          ? `tasks?${new URLSearchParams({ task: mine.id, started: '1' }).toString()}`
          : `instance?${new URLSearchParams({ id: child.id, started: '1' }).toString()}`;
      }).finally(() => {
        start.disabled = false;
      });
    });
    const card = create('li', { className: 'task-card call-card' }, [
      create('div', { className: 'task-title', text: task.name }),
      this.context(task.process.name, task.process.version, task.startedBy.id, task.startedBy.name, task.startedAt),
      create('div', { className: 'task-for', text: this.assignment(task) }),
      create('p', { className: 'muted', text: messages.callCardHint(flow, task.process.name) }),
      start,
      instanceLink(task.instanceId),
    ]);
    card.dataset.taskId = task.id;
    return card;
  }

  /** Why the task is in the list. */
  private assignment(task: Task): string {
    if (task.role !== null) {
      return messages.forRole(this.names.role(task.role));
    }
    if (task.assignee === task.startedBy.id) {
      return messages.asCreator;
    }
    if (task.onBehalfOf !== null) {
      return messages.asDeputyFor(this.names.person(task.onBehalfOf));
    }
    return messages.asSupervisor;
  }

  private renderUpcoming(tasks: UpcomingTask[]): void {
    if (tasks.length === 0) {
      this.ui.upcomingList.replaceChildren(create('li', { className: 'muted', text: messages.noUpcoming }));
      return;
    }
    this.ui.upcomingList.replaceChildren(
      ...tasks.map((task) => {
        const who = task.asCreator
          ? messages.asCreator
          : task.asSupervisor
            ? messages.asSupervisor
            : messages.forRole(this.names.role(task.role ?? ''));
        const condition = task.condition
          ? messages.onlyIf(task.condition.decision ?? messages.decision, task.condition.path ?? '')
          : messages.certain;
        return create('li', { className: 'card upcoming-item' }, [
          create('div', { className: 'task-title', text: task.name }),
          this.context(task.process.name, task.process.version, task.startedBy.id, task.startedBy.name, task.startedAt),
          create('div', { className: 'task-for', text: `${who} · ${condition}` }),
          create('div', { className: 'muted', text: messages.waitingNow(task.waitingFor.join(', ')) }),
          instanceLink(task.instanceId),
        ]);
      }),
    );
  }

  private context(process: string, version: number, starter: string, starterName: string | null, at: string): HTMLElement {
    const name = this.names.person(starter, starterName);
    return create('div', { className: 'task-context' }, [
      avatar(starter, name),
      create('span', {
        className: 'muted',
        text: `${process} · ${messages.version(version)} · ${messages.startedBy(name, formatDateTime(at))}`,
      }),
    ]);
  }

  private notify(kind: 'success' | 'error', text: string): void {
    this.ui.notice.textContent = text;
    this.ui.notice.dataset.kind = kind;
    this.ui.notice.hidden = false;
  }

  private async run(action: () => Promise<void>): Promise<void> {
    this.ui.notice.hidden = true;
    try {
      await action();
    } catch (error) {
      console.error('Task action failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}
