import type { Me } from '../../api/directory';
import { type Element, store } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { matches } from '../picker/search-picker';
import { keyFromName } from '../roles/roles-page';

/** Elements of the catalog page in index.html. */
export interface ElementsUi {
  form: HTMLFormElement;
  name: HTMLInputElement;
  key: HTMLInputElement;
  description: HTMLInputElement;
  search: HTMLInputElement;
  list: HTMLElement;
  notice: HTMLElement;
}

/** Most elements listed at once; the search narrows the rest down. */
const LIMIT = 100;

/**
 * The element catalog: everyone reads it, modellers add elements, admins
 * rename them and change descriptions. Keys never change (tasks store them).
 */
export class ElementsPage {
  private elements: Element[] = [];
  /** Whether the user has typed a key; then it no longer follows the name. */
  private keyEdited = false;

  constructor(
    private readonly me: Me,
    private readonly ui: ElementsUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    // Adding needs an own role (or admin rights), like creating processes.
    ui.form.hidden = !me.isAdmin && !me.roles.some((role) => !role.builtIn);
    ui.name.addEventListener('input', () => {
      if (!this.keyEdited) {
        ui.key.value = keyFromName(ui.name.value);
      }
    });
    ui.key.addEventListener('input', () => {
      this.keyEdited = ui.key.value !== '';
    });
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.add());
    });
    ui.search.addEventListener('input', () => this.render());
  }

  async show(): Promise<void> {
    await this.run(async () => {
      this.elements = await store.listElements();
      this.render();
    });
  }

  private async add(): Promise<void> {
    const { name, key, description } = this.ui;
    const element = await store.createElement({
      key: key.value.trim(),
      name: name.value.trim(),
      description: description.value.trim(),
    });
    name.value = '';
    key.value = '';
    description.value = '';
    this.keyEdited = false;
    this.elements = await store.listElements();
    this.render();
    this.notify('success', messages.elementAdded(element.name));
  }

  private async change(element: Element, change: { name?: string; description?: string }): Promise<void> {
    const name = change.name?.trim();
    const description = change.description?.trim();
    if ((name ?? element.name) === element.name && (description ?? element.description) === element.description) {
      return;
    }
    const updated = await store.updateElement(element.key, { name, description });
    this.elements = this.elements.map((candidate) => (candidate.key === updated.key ? updated : candidate));
    this.notify('success', messages.elementChanged(updated.name));
  }

  /** Admins move an element to the trash (issue #66); flows that use it keep working. */
  private async remove(element: Element): Promise<void> {
    if (!window.confirm(messages.deleteEntryConfirm(element.name, element.processCount))) {
      return;
    }
    await store.deleteEntry('elements', element.key);
    this.elements = await store.listElements();
    this.render();
    this.notify('success', messages.entryDeleted(element.name));
  }

  private render(): void {
    const query = this.ui.search.value;
    const shown = this.elements.filter(
      (element) =>
        element.deletedAt === null &&
        matches({ value: element.key, label: element.name, detail: `${element.key} ${element.description}` }, query),
    );
    if (shown.length === 0) {
      const empty = this.elements.length === 0 ? messages.noElements : messages.noElementMatches;
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: empty }));
      return;
    }
    const items = shown.slice(0, LIMIT).map((element) => this.item(element));
    if (shown.length > LIMIT) {
      items.push(create('li', { className: 'muted', text: messages.moreMatches(shown.length - LIMIT) }));
    }
    this.ui.list.replaceChildren(...items);
  }

  private item(element: Element): HTMLElement {
    const usage = create('span', { className: 'muted', text: messages.usedIn(element.processCount) });
    const key = create('code', { text: element.key });
    if (!this.me.isAdmin) {
      return create('li', { className: 'element-item' }, [
        create('span', { className: 'user-name', text: element.name }),
        key,
        create('span', { className: 'muted', text: element.description }),
        usage,
      ]);
    }
    const name = create('input', { className: 'role-name-input' });
    name.value = element.name;
    name.maxLength = 200;
    name.setAttribute('aria-label', messages.elementNameOf(element.key));
    name.addEventListener('change', () => void this.run(() => this.change(element, { name: name.value })));
    const description = create('input');
    description.value = element.description;
    description.maxLength = 2000;
    description.placeholder = messages.elementDescription;
    description.setAttribute('aria-label', messages.elementDescriptionOf(element.key));
    description.addEventListener(
      'change',
      () => void this.run(() => this.change(element, { description: description.value })),
    );
    const remove = create('button', { className: 'link-button danger-link', text: messages.delete });
    remove.type = 'button';
    remove.setAttribute('aria-label', messages.deleteEntryOf(element.name));
    remove.addEventListener('click', () => void this.run(() => this.remove(element)));
    return create('li', { className: 'element-item' }, [name, key, description, usage, remove]);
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
      console.error('Element action failed', error);
      this.notify('error', this.describeError(error));
      this.render();
    }
  }
}
