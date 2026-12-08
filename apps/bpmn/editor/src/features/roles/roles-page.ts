import { type Role, type User, directory, displayName } from '../../api/directory';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';

/** Elements of the roles page in index.html. */
export interface RolesUi {
  newRoleForm: HTMLFormElement;
  newRoleName: HTMLInputElement;
  newRoleKey: HTMLInputElement;
  roleList: HTMLElement;
  userTable: HTMLTableElement;
  notice: HTMLElement;
}

/**
 * Turns a role name into a key: lowercase letters, digits and hyphens,
 * e.g. "Teamleitung Süd" → "teamleitung-sued".
 */
export function keyFromName(name: string): string {
  return name
    .toLowerCase()
    .replaceAll('ä', 'ae')
    .replaceAll('ö', 'oe')
    .replaceAll('ü', 'ue')
    .replaceAll('ß', 'ss')
    .normalize('NFKD')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 63);
}

/** Admin page: create and rename roles, assign them to users. */
export class RolesPage {
  private roles: Role[] = [];
  private users: User[] = [];
  /** Whether the admin has typed a key; then it no longer follows the name. */
  private keyEdited = false;

  constructor(
    private readonly ui: RolesUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    ui.newRoleName.addEventListener('input', () => {
      if (!this.keyEdited) {
        ui.newRoleKey.value = keyFromName(ui.newRoleName.value);
      }
    });
    ui.newRoleKey.addEventListener('input', () => {
      this.keyEdited = ui.newRoleKey.value !== '';
    });
    ui.newRoleForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.createRole());
    });
  }

  async show(): Promise<void> {
    await this.run(async () => {
      [this.roles, this.users] = await Promise.all([directory.listRoles(), directory.listUsers()]);
      this.render();
    });
  }

  private async createRole(): Promise<void> {
    const { newRoleKey, newRoleName } = this.ui;
    const role = await directory.createRole(newRoleKey.value.trim(), newRoleName.value.trim());
    newRoleName.value = '';
    newRoleKey.value = '';
    this.keyEdited = false;
    this.roles = await directory.listRoles();
    this.render();
    this.notify('success', messages.roleCreated(role.name));
  }

  private async renameRole(role: Role, name: string): Promise<void> {
    const trimmed = name.trim();
    if (trimmed === role.name) {
      return;
    }
    const renamed = await directory.renameRole(role.key, trimmed);
    this.roles = this.roles.map((candidate) => (candidate.key === renamed.key ? renamed : candidate));
    this.render();
    this.notify('success', messages.roleRenamed(renamed.name));
  }

  private async toggleRole(user: User, roleKey: string, member: boolean): Promise<void> {
    const roles = member ? [...user.roles, roleKey] : user.roles.filter((key) => key !== roleKey);
    const updated = await directory.setUserRoles(user.id, roles);
    this.users = this.users.map((candidate) => (candidate.id === updated.id ? updated : candidate));
    this.roles = await directory.listRoles();
    this.render();
  }

  private async setSupervisor(user: User, supervisorId: string | null): Promise<void> {
    const updated = await directory.setSupervisor(user.id, supervisorId);
    this.users = this.users.map((candidate) => (candidate.id === updated.id ? updated : candidate));
    this.render();
  }

  /** Picker for the supervisor of a user: nobody, or anyone else who has signed in. */
  private supervisorPicker(user: User): HTMLSelectElement {
    const none = create('option', { text: messages.noSupervisorOption });
    none.value = '';
    const options = this.users
      .filter((candidate) => candidate.id !== user.id)
      .map((candidate) => {
        const option = create('option', { text: displayName(candidate) });
        option.value = candidate.id;
        return option;
      });
    const select = create('select', {}, [none, ...options]);
    select.value = user.supervisorId ?? '';
    select.setAttribute('aria-label', messages.supervisorOf(displayName(user)));
    select.addEventListener(
      'change',
      () => void this.run(() => this.setSupervisor(user, select.value === '' ? null : select.value)),
    );
    return select;
  }

  private assignable(): Role[] {
    return this.roles.filter((role) => !role.builtIn);
  }

  private render(): void {
    this.renderRoles();
    this.renderUsers();
  }

  private renderRoles(): void {
    const items = this.roles.map((role) => {
      const key = create('code', { text: role.key });
      if (role.builtIn) {
        return create('li', { className: 'role-item' }, [
          create('span', { className: 'role-name', text: messages.everyone }),
          key,
          create('span', { className: 'muted', text: messages.everyoneHint }),
        ]);
      }
      const name = create('input', { className: 'role-name-input' });
      name.value = role.name;
      name.maxLength = 100;
      name.setAttribute('aria-label', messages.roleName);
      name.addEventListener('change', () => void this.run(() => this.renameRole(role, name.value)));
      return create('li', { className: 'role-item' }, [
        name,
        key,
        create('span', { className: 'muted', text: messages.memberCount(role.memberCount ?? 0) }),
      ]);
    });
    this.ui.roleList.replaceChildren(...items);
  }

  private renderUsers(): void {
    const roles = this.assignable();
    const head = create('tr', {}, [
      create('th', { text: messages.user }),
      create('th', { text: messages.lastSeen }),
      create('th', { text: messages.supervisor }),
      ...roles.map((role) => create('th', { text: role.name })),
    ]);
    const rows = this.users.map((user) => {
      const cells = roles.map((role) => {
        const box = create('input');
        box.type = 'checkbox';
        box.checked = user.roles.includes(role.key);
        box.setAttribute('aria-label', `${role.name}: ${displayName(user)}`);
        box.addEventListener('change', () => void this.run(() => this.toggleRole(user, role.key, box.checked)));
        return create('td', { className: 'center' }, [box]);
      });
      return create('tr', {}, [
        create('td', {}, [
          create('span', { className: 'user-name', text: displayName(user) }),
          create('span', { className: 'muted', text: user.email ?? '' }),
        ]),
        create('td', { className: 'muted', text: formatDateTime(user.lastSeenAt) }),
        create('td', {}, [this.supervisorPicker(user)]),
        ...cells,
      ]);
    });
    const body = create('tbody', {}, rows);
    if (rows.length === 0) {
      body.append(create('tr', {}, [create('td', { className: 'muted', text: messages.noUsers })]));
    }
    this.ui.userTable.replaceChildren(create('thead', {}, [head]), body);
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
      console.error('Role action failed', error);
      this.notify('error', this.describeError(error));
      // Show the stored state again, e.g. a checkbox that could not be saved.
      this.render();
    }
  }
}
