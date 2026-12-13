import { type Me, directory } from '../../api/directory';
import { type Instance, engine } from '../../api/engine';
import { type Catalog, store } from '../../api/store';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { Names } from '../tasks/names';

/** Elements of the trash page in index.html. */
export interface TrashUi {
  list: HTMLElement;
  notice: HTMLElement;
  /** Admins: clear instances that ended long ago (issue #69). */
  cleanupSection: HTMLElement;
  cleanupForm: HTMLFormElement;
  cleanupMonths: HTMLSelectElement;
  cleanupCount: HTMLElement;
  cleanupSubmit: HTMLButtonElement;
}

/** Periods to choose, in months; the engine accepts exactly these. */
const CLEANUP_MONTHS = [1, 3, 6, 12, 24];

/** How long deleted things can be restored, as the services keep them (issue #66). */
const TRASH_DAYS = 7;

/** A deleted thing, whatever it is. */
interface Entry {
  name: string;
  detail: string;
  deletedAt: string;
  /** Flows that still use it; it stays until none does. */
  usedBy: number;
  restore: () => Promise<void>;
}

/**
 * Everything deleted in the last week (issue #66): instances for admins and
 * the owner role of their flow, catalog entries for admins. Each can be
 * restored; after a week it is removed for good, catalog entries only once no
 * flow uses them any more.
 */
export class TrashPage {
  private readonly names = new Names();

  constructor(
    private readonly me: Me,
    private readonly ui: TrashUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    ui.cleanupSection.hidden = !me.isAdmin;
    ui.cleanupMonths.replaceChildren(
      ...CLEANUP_MONTHS.map((months) => {
        const option = create('option', { text: messages.cleanupPeriods[months] ?? String(months) });
        option.value = String(months);
        return option;
      }),
    );
    ui.cleanupMonths.value = '12';
    ui.cleanupMonths.addEventListener(
      'change',
      () =>
        void this.run(async () => {
          await this.countOld();
        }),
    );
    ui.cleanupForm.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.clearOld());
    });
  }

  async show(): Promise<void> {
    await this.run(async () => {
      await this.load();
      if (this.me.isAdmin) {
        await this.countOld();
      }
    });
  }

  /** How many would go: shown before anything changes. */
  private async countOld(): Promise<number> {
    const { count } = await engine.trashOldInstances(Number(this.ui.cleanupMonths.value), true);
    this.ui.cleanupCount.textContent = messages.cleanupCount(count);
    this.ui.cleanupSubmit.disabled = count === 0;
    return count;
  }

  private async clearOld(): Promise<void> {
    const months = Number(this.ui.cleanupMonths.value);
    const count = await this.countOld();
    if (count === 0 || !window.confirm(messages.cleanupConfirm(count, messages.cleanupPeriods[months] ?? ''))) {
      return;
    }
    const cleared = await engine.trashOldInstances(months, false);
    await this.load();
    await this.countOld();
    this.notify('success', messages.cleanedUp(cleared.count));
  }

  private async load(): Promise<void> {
    const [instances] = await Promise.all([engine.trash(), this.names.load()]);
    const sections: [string, Entry[]][] = [[messages.trashInstances, instances.map((instance) => this.instance(instance))]];
    if (this.me.isAdmin) {
      const [elements, fields, tags, roles] = await Promise.all([
        store.listElements(),
        store.listDataFields(),
        store.listTags(),
        directory.listRoles(),
      ]);
      const entry = (catalog: Catalog, key: string, name: string, deletedAt: string, usedBy: number): Entry => ({
        name,
        detail: key,
        deletedAt,
        usedBy,
        restore: () => store.restoreEntry(catalog, key),
      });
      sections.push(
        [
          messages.trashElements,
          elements.flatMap((element) =>
            element.deletedAt === null
              ? []
              : [entry('elements', element.key, element.name, element.deletedAt, element.processCount)],
          ),
        ],
        [
          messages.trashDataFields,
          fields.flatMap((field) =>
            field.deletedAt === null
              ? []
              : [entry('data-fields', field.key, field.label, field.deletedAt, field.processCount)],
          ),
        ],
        [
          messages.trashTags,
          tags.flatMap((tag) =>
            tag.deletedAt === null ? [] : [entry('tags', tag.key, tag.name, tag.deletedAt, tag.processCount)],
          ),
        ],
        [
          messages.trashRoles,
          roles.flatMap((role) =>
            role.deletedAt
              ? [
                  {
                    name: role.name,
                    detail: role.key,
                    deletedAt: role.deletedAt,
                    usedBy: 0,
                    restore: () => directory.restoreRole(role.key).then(() => undefined),
                  },
                ]
              : [],
          ),
        ],
      );
    }
    const filled = sections.filter(([, entries]) => entries.length > 0);
    if (filled.length === 0) {
      this.ui.list.replaceChildren(create('p', { className: 'muted', text: messages.trashEmpty }));
      return;
    }
    this.ui.list.replaceChildren(
      ...filled.map(([title, entries]) =>
        create('section', { className: 'trash-section' }, [
          create('h3', { text: title }),
          create(
            'ul',
            { className: 'role-list' },
            entries.map((entry) => this.item(entry)),
          ),
        ]),
      ),
    );
  }

  private instance(instance: Instance): Entry {
    const started = messages.startedBy(this.names.person(instance.startedBy.id), formatDateTime(instance.startedAt));
    return {
      name: instance.name,
      detail: `${instance.process.name} · ${started}`,
      deletedAt: instance.deletedAt ?? instance.startedAt,
      usedBy: 0,
      restore: () => engine.restoreInstance(instance.id),
    };
  }

  private item(entry: Entry): HTMLElement {
    const until = new Date(new Date(entry.deletedAt).getTime() + TRASH_DAYS * 24 * 60 * 60 * 1000);
    const when =
      entry.usedBy > 0 ? messages.stillUsed(entry.usedBy) : messages.removedFrom(formatDateTime(until.toISOString()));
    const restore = create('button', { text: messages.restore });
    restore.type = 'button';
    restore.setAttribute('aria-label', `${entry.name}: ${messages.restore}`);
    restore.addEventListener(
      'click',
      () =>
        void this.run(async () => {
          await entry.restore();
          await this.load();
          this.notify('success', messages.restored(entry.name));
        }),
    );
    return create('li', { className: 'element-item trash-item' }, [
      create('span', { className: 'user-name', text: entry.name }),
      create('span', { className: 'muted', text: entry.detail }),
      create('span', { className: 'muted', text: `${messages.deletedOn(formatDateTime(entry.deletedAt))} · ${when}` }),
      restore,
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
      console.error('Trash action failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}
