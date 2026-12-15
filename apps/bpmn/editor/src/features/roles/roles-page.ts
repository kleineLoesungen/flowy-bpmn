import { type Role, type User, directory, displayName } from '../../api/directory';
import { ApiError } from '../../api/http';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { SearchPicker, matches } from '../picker/search-picker';

/** Elements of the roles page in index.html. */
export interface RolesUi {
  newRoleForm: HTMLFormElement;
  newRoleName: HTMLInputElement;
  newRoleKey: HTMLInputElement;
  roleSearch: HTMLInputElement;
  roleList: HTMLElement;
  userSearch: HTMLInputElement;
  userList: HTMLElement;
  userDetail: HTMLElement;
  userDetailName: HTMLElement;
  userDetailMeta: HTMLElement;
  userDetailClose: HTMLButtonElement;
  userSupervisor: HTMLInputElement;
  userRoles: HTMLElement;
  userAddRole: HTMLInputElement;
  notice: HTMLElement;
}

/** Most roles and users listed at once; the search narrows the rest down. */
const LIST_LIMIT = 50;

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
    // Accents split off by NFKD are dropped, so "Crème" becomes "creme", not "cre-me".
    .replace(/\p{M}/gu, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 63);
}

/**
 * Admin page: create and rename roles; find a user and set their roles and
 * supervisor. Built for 50+ roles and 200+ users: lists are searched, and one
 * user is edited at a time.
 */
export class RolesPage {
  private roles: Role[] = [];
  private users: User[] = [];
  /** Whether the admin has typed a key; then it no longer follows the name. */
  private keyEdited = false;
  /** The user whose details are open. */
  private userId: string | undefined;
  private readonly supervisorPicker: SearchPicker;
  private readonly addRolePicker: SearchPicker;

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
    ui.roleSearch.addEventListener('input', () => this.renderRoles());
    ui.userSearch.addEventListener('input', () => this.renderUsers());
    ui.userDetailClose.addEventListener('click', () => this.openUser(undefined));
    this.supervisorPicker = new SearchPicker({
      input: ui.userSupervisor,
      placeholder: messages.searchPerson,
      options: () => [
        { value: '', label: messages.noSupervisorOption },
        ...this.users
          .filter((candidate) => candidate.id !== this.userId)
          .map((candidate) => ({ value: candidate.id, label: displayName(candidate), detail: candidate.email ?? '' })),
      ],
      onPick: (option) => void this.run(() => this.setSupervisor(option.value === '' ? null : option.value)),
    });
    this.addRolePicker = new SearchPicker({
      input: ui.userAddRole,
      placeholder: messages.searchRole,
      options: () => {
        const own = this.user()?.roles ?? [];
        return this.assignable()
          .filter((role) => !own.includes(role.key))
          .map((role) => ({ value: role.key, label: role.name, detail: role.key }));
      },
      onPick: (option) => void this.run(() => this.toggleRole(option.value, true)),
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

  private user(): User | undefined {
    return this.users.find((candidate) => candidate.id === this.userId);
  }

  private replaceUser(updated: User): void {
    this.users = this.users.map((candidate) => (candidate.id === updated.id ? updated : candidate));
  }

  private async toggleRole(roleKey: string, member: boolean): Promise<void> {
    const user = this.user();
    if (!user) {
      return;
    }
    const roles = member ? [...user.roles, roleKey] : user.roles.filter((key) => key !== roleKey);
    this.replaceUser(await directory.setUserRoles(user.id, roles));
    this.roles = await directory.listRoles();
    this.render();
  }

  private async setSupervisor(supervisorId: string | null): Promise<void> {
    const user = this.user();
    if (!user) {
      return;
    }
    this.replaceUser(await directory.setSupervisor(user.id, supervisorId));
    this.render();
    this.notify('success', messages.supervisorSet(displayName(user)));
  }

  private openUser(id: string | undefined): void {
    this.userId = id;
    this.render();
    if (id !== undefined) {
      this.ui.userDetail.scrollIntoView({ block: 'nearest' });
    }
  }

  private assignable(): Role[] {
    return this.roles.filter((role) => !role.builtIn && role.deletedAt === null);
  }

  /** Into the trash, if no flow uses the role any more (issue #69). */
  private async deleteRole(role: Role): Promise<void> {
    if (!window.confirm(messages.roleDeleteConfirm(role.name))) {
      return;
    }
    try {
      await directory.deleteRole(role.key);
    } catch (error) {
      if (error instanceof ApiError && error.code === 'role_in_use') {
        const usedBy = (error.details as { usedBy?: string[] } | undefined)?.usedBy ?? [];
        this.notify('error', messages.roleInUse(role.name, usedBy.join(', ')));
        return;
      }
      throw error;
    }
    [this.roles, this.users] = await Promise.all([directory.listRoles(), directory.listUsers()]);
    this.render();
    this.notify('success', messages.roleDeleted(role.name));
  }

  private roleName(key: string): string {
    return this.roles.find((role) => role.key === key)?.name ?? key;
  }

  private render(): void {
    this.renderRoles();
    this.renderUsers();
    this.renderUserDetail();
  }

  private renderRoles(): void {
    const query = this.ui.roleSearch.value;
    const found = this.roles.filter(
      (role) =>
        role.deletedAt === null &&
        matches({ value: role.key, label: role.builtIn ? messages.everyone : role.name, detail: role.key }, query),
    );
    const items: HTMLLIElement[] = found.slice(0, LIST_LIMIT).map((role) => {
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
      name.setAttribute('aria-label', messages.roleNameOf(role.key));
      name.addEventListener('change', () => void this.run(() => this.renameRole(role, name.value)));
      const remove = create('button', { className: 'link-button danger-link', text: messages.delete });
      remove.type = 'button';
      remove.setAttribute('aria-label', messages.deleteEntryOf(role.name));
      remove.addEventListener('click', () => void this.run(() => this.deleteRole(role)));
      return create('li', { className: 'role-item' }, [
        name,
        key,
        create('span', { className: 'muted', text: messages.memberCount(role.memberCount ?? 0) }),
        remove,
      ]);
    });
    items.push(...limitNote(found.length));
    this.ui.roleList.replaceChildren(...items);
  }

  private renderUsers(): void {
    const query = this.ui.userSearch.value;
    const found = this.users.filter((user) =>
      matches(
        {
          value: user.id,
          label: displayName(user),
          detail: `${user.email ?? ''} ${user.roles.map((key) => this.roleName(key)).join(' ')}`,
        },
        query,
      ),
    );
    const items = found.slice(0, LIST_LIMIT).map((user) => {
      const roles = user.roles.map((key) => this.roleName(key));
      const button = create('button', { className: 'user-item' }, [
        create('span', { className: 'user-name', text: displayName(user) }),
        create('span', { className: 'muted', text: user.email ?? '' }),
        create('span', { className: 'muted', text: roles.length === 0 ? messages.noRolesYet : roles.join(', ') }),
      ]);
      button.type = 'button';
      button.setAttribute('aria-current', String(user.id === this.userId));
      button.addEventListener('click', () => this.openUser(user.id));
      return create('li', {}, [button]);
    });
    if (found.length === 0) {
      items.push(create('li', { className: 'muted', text: this.users.length === 0 ? messages.noUsers : messages.noUserMatches }));
    }
    items.push(...limitNote(found.length));
    this.ui.userList.replaceChildren(...items);
  }

  private renderUserDetail(): void {
    const user = this.user();
    this.ui.userDetail.hidden = user === undefined;
    if (!user) {
      return;
    }
    this.ui.userDetailName.textContent = displayName(user);
    this.ui.userDetailMeta.textContent = [user.email, messages.lastSeenAt(formatDateTime(user.lastSeenAt))]
      .filter(Boolean)
      .join(' · ');
    const supervisor = this.users.find((candidate) => candidate.id === user.supervisorId);
    this.supervisorPicker.setValue(user.supervisorId ?? '', supervisor ? displayName(supervisor) : undefined);
    this.addRolePicker.setValue(undefined);
    const chips = user.roles.map((key) => {
      const remove = create('button', { className: 'chip-remove', text: '×' });
      remove.type = 'button';
      remove.setAttribute('aria-label', messages.removeRole(this.roleName(key)));
      remove.addEventListener('click', () => void this.run(() => this.toggleRole(key, false)));
      return create('li', { className: 'chip' }, [create('span', { text: this.roleName(key) }), remove]);
    });
    if (chips.length === 0) {
      chips.push(create('li', { className: 'muted', text: messages.noRolesYet }));
    }
    this.ui.userRoles.replaceChildren(...chips);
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
      // Show the stored state again, e.g. a role that could not be saved.
      this.render();
    }
  }
}

/** A hint below a list that shows only the first {@link LIST_LIMIT} entries. */
function limitNote(found: number): HTMLLIElement[] {
  return found > LIST_LIMIT
    ? [create('li', { className: 'muted', text: messages.moreMatches(found - LIST_LIMIT) })]
    : [];
}
