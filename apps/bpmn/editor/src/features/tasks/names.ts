import { type Person, directory, displayName } from '../../api/directory';
import type { TaskSummary } from '../../api/engine';
import { create } from '../../dom';
import { messages } from '../../messages';

/** Names of roles and people for the task and instance pages, loaded per visit. */
export class Names {
  private roles = new Map<string, string>();
  private people = new Map<string, Person>();

  async load(): Promise<void> {
    const [roles, people] = await Promise.all([directory.listRoles(), directory.listPeople()]);
    this.roles = new Map(roles.map((role) => [role.key, role.name]));
    this.people = new Map(people.map((person) => [person.id, person]));
  }

  role(key: string): string {
    return this.roles.get(key) ?? key;
  }

  person(id: string, fallback: string | null = null): string {
    const person = this.people.get(id);
    return person ? displayName(person) : (fallback ?? id);
  }

  /** "Task (who)" for an open task of an instance. */
  waiting(task: TaskSummary): string {
    const who = task.action
      ? messages.automatic
      : task.role !== null
        ? this.role(task.role)
        : this.person(task.assignee ?? '');
    return `${task.name} (${who})`;
  }
}

/** Link to the instance view. */
export function instanceLink(instanceId: string): HTMLElement {
  const link = create('a', { className: 'instance-link', text: messages.viewInstance });
  link.href = `#instance?id=${encodeURIComponent(instanceId)}`;
  return link;
}
