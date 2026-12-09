import { type Person, type Role, directory, displayName } from '../../api/directory';
import { type Choices, type Instance, type Task, type TaskSummary, engine } from '../../api/engine';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';

/** Elements of the tasks page in index.html. */
export interface TasksUi {
  taskList: HTMLElement;
  tasksNotice: HTMLElement;
  instanceList: HTMLElement;
  instancesNotice: HTMLElement;
}

/**
 * Work for everyone: the open tasks the user may complete, with the paths to
 * choose, and the instances the user started (ADR 12).
 */
export class TasksPage {
  private roles = new Map<string, string>();
  private people = new Map<string, Person>();

  constructor(
    private readonly ui: TasksUi,
    private readonly describeError: (error: unknown) => string,
  ) {}

  /** The start page: open tasks. */
  async showTasks(): Promise<void> {
    await this.run(this.ui.tasksNotice, async () => {
      await this.loadNames();
      this.renderTasks(await engine.myTasks());
    });
  }

  async showInstances(): Promise<void> {
    await this.run(this.ui.instancesNotice, async () => {
      await this.loadNames();
      this.renderInstances(await engine.myInstances());
    });
  }

  /** Role and person names; loaded once per page visit. */
  private async loadNames(): Promise<void> {
    const [roles, people] = await Promise.all([directory.listRoles(), directory.listPeople()]);
    this.roles = new Map(roles.map((role: Role) => [role.key, role.name]));
    this.people = new Map(people.map((person) => [person.id, person]));
  }

  private async complete(task: Task, choices: Choices): Promise<void> {
    await engine.complete(task.id, choices);
    this.renderTasks(await engine.myTasks());
    this.notify(this.ui.tasksNotice, 'success', messages.taskCompleted(task.name));
  }

  private renderTasks(tasks: Task[]): void {
    if (tasks.length === 0) {
      this.ui.taskList.replaceChildren(create('li', { className: 'muted', text: messages.noTasks }));
      return;
    }
    this.ui.taskList.replaceChildren(...tasks.map((task) => this.taskItem(task)));
  }

  private taskItem(task: Task): HTMLElement {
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
      return create('fieldset', {}, [
        create('legend', { text: decision.name ?? messages.decision }),
        ...radios,
      ]);
    });
    const done = create('button', { className: 'primary', text: messages.completeTask });
    done.type = 'submit';
    form.replaceChildren(...fieldsets, done);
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
      void this.run(this.ui.tasksNotice, () => this.complete(task, choices)).finally(() => {
        done.disabled = false;
      });
    });
    return create('li', { className: 'task-card' }, [
      create('div', { className: 'task-title', text: task.name }),
      create('div', {
        className: 'muted',
        text: `${task.process.name} · ${messages.version(task.process.version)} · ${messages.startedBy(
          this.personName(task.startedBy.id, task.startedBy.name),
          formatDateTime(task.startedAt),
        )}`,
      }),
      create('div', { className: 'task-for', text: this.assignment(task) }),
      form,
    ]);
  }

  /** Why the task is in the list. */
  private assignment(task: Task): string {
    if (task.role !== null) {
      return messages.forRole(this.roles.get(task.role) ?? task.role);
    }
    if (task.onBehalfOf !== null) {
      return messages.asDeputyFor(this.personName(task.onBehalfOf));
    }
    return messages.asSupervisor;
  }

  private renderInstances(instances: Instance[]): void {
    if (instances.length === 0) {
      this.ui.instanceList.replaceChildren(create('li', { className: 'muted', text: messages.noInstances }));
      return;
    }
    this.ui.instanceList.replaceChildren(
      ...instances.map((instance) => {
        const state =
          instance.completedAt !== null
            ? messages.instanceCompleted(formatDateTime(instance.completedAt))
            : messages.waitingFor(instance.tasks.map((task) => this.waiting(task)).join(', '));
        return create('li', { className: 'card instance-item' }, [
          create('span', { className: 'user-name', text: instance.process.name }),
          create('span', { className: 'muted', text: messages.startedAt(formatDateTime(instance.startedAt)) }),
          create('span', { text: state }),
        ]);
      }),
    );
  }

  /** "Task (who)" for an open task of an instance. */
  private waiting(task: TaskSummary): string {
    const who =
      task.role !== null
        ? (this.roles.get(task.role) ?? task.role)
        : this.personName(task.assignee ?? '');
    return `${task.name} (${who})`;
  }

  private personName(id: string, fallback: string | null = null): string {
    const person = this.people.get(id);
    return person ? displayName(person) : (fallback ?? id);
  }

  private notify(notice: HTMLElement, kind: 'success' | 'error', text: string): void {
    notice.textContent = text;
    notice.dataset.kind = kind;
    notice.hidden = false;
  }

  private async run(notice: HTMLElement, action: () => Promise<void>): Promise<void> {
    notice.hidden = true;
    try {
      await action();
    } catch (error) {
      console.error('Task action failed', error);
      this.notify(notice, 'error', this.describeError(error));
    }
  }
}
