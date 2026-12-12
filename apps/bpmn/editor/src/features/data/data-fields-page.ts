import type { Me } from '../../api/directory';
import { type DataField, type DataFieldEntry, store } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { matches } from '../picker/search-picker';
import { NewDataFieldForm, optionsFrom } from './new-data-field';

/** Elements of the data fields page in index.html. */
export interface DataFieldsUi {
  /** Where the form to add a field goes. */
  formSlot: HTMLElement;
  search: HTMLInputElement;
  list: HTMLElement;
  notice: HTMLElement;
}

/** Most fields listed at once; the search narrows the rest down. */
const LIMIT = 100;

/**
 * The catalog of data fields (ADR 16): everyone reads it, modellers add
 * fields, whoever created one and admins change its label and options.
 * Key and type never change: values and templates rely on them.
 */
export class DataFieldsPage {
  private fields: DataFieldEntry[] = [];
  private readonly form: NewDataFieldForm;

  constructor(
    private readonly me: Me,
    private readonly ui: DataFieldsUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    this.form = new NewDataFieldForm((field) => this.run(() => this.add(field)));
    ui.formSlot.replaceChildren(this.form.element);
    // Adding needs an own role (or admin rights), like elements.
    ui.formSlot.hidden = !me.isAdmin && !me.roles.some((role) => !role.builtIn);
    ui.search.addEventListener('input', () => this.render());
  }

  async show(): Promise<void> {
    await this.run(async () => {
      this.fields = await store.listDataFields();
      this.render();
    });
  }

  private async add(field: DataField): Promise<void> {
    const added = await store.createDataField(field);
    this.form.reset();
    this.fields = await store.listDataFields();
    this.render();
    this.notify('success', messages.dataFieldAdded(added.label));
  }

  private async change(field: DataFieldEntry, change: { label?: string; options?: string[] }): Promise<void> {
    const updated = await store.updateDataField(field.key, change);
    this.fields = this.fields.map((candidate) => (candidate.key === updated.key ? updated : candidate));
    this.notify('success', messages.dataFieldChanged(updated.label));
  }

  /** Admins move a field to the trash (issue #66); flows that use it keep working. */
  private async remove(field: DataFieldEntry): Promise<void> {
    if (!window.confirm(messages.deleteEntryConfirm(field.label, field.processCount))) {
      return;
    }
    await store.deleteEntry('data-fields', field.key);
    this.fields = await store.listDataFields();
    this.render();
    this.notify('success', messages.entryDeleted(field.label));
  }

  private render(): void {
    const query = this.ui.search.value;
    const shown = this.fields.filter(
      (field) =>
        field.deletedAt === null &&
        matches({ value: field.key, label: field.label, detail: `${field.key} ${(field.options ?? []).join(' ')}` }, query),
    );
    if (shown.length === 0) {
      const empty = this.fields.length === 0 ? messages.noDataFields : messages.noDataFieldMatches;
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: empty }));
      return;
    }
    const items = shown.slice(0, LIMIT).map((field) => this.item(field));
    if (shown.length > LIMIT) {
      items.push(create('li', { className: 'muted', text: messages.moreMatches(shown.length - LIMIT) }));
    }
    this.ui.list.replaceChildren(...items);
  }

  private item(field: DataFieldEntry): HTMLElement {
    const key = create('code', { text: field.key });
    const type = create('span', { className: 'type-badge', text: messages.fieldTypes[field.type] });
    const usage = create('span', { className: 'muted', text: messages.usedIn(field.processCount) });
    const options = (field.options ?? []).join(', ');
    const mayEdit = this.me.isAdmin || field.createdBy === this.me.userId;
    if (!mayEdit) {
      return create('li', { className: 'element-item' }, [
        create('span', { className: 'user-name', text: field.label }),
        key,
        type,
        create('span', { className: 'muted', text: options }),
        usage,
      ]);
    }
    const label = create('input', { className: 'role-name-input' });
    label.value = field.label;
    label.maxLength = 200;
    label.setAttribute('aria-label', messages.dataFieldLabelOf(field.key));
    label.addEventListener('change', () => {
      if (label.value.trim() !== field.label) {
        void this.run(() => this.change(field, { label: label.value }));
      }
    });
    const parts: HTMLElement[] = [label, key, type];
    if (field.type === 'choice') {
      const choices = create('input', { className: 'field-options' });
      choices.value = options;
      choices.setAttribute('aria-label', messages.dataFieldOptionsOf(field.key));
      choices.addEventListener('change', () => void this.run(() => this.change(field, { options: optionsFrom(choices.value) })));
      parts.push(choices);
    }
    parts.push(usage);
    if (this.me.isAdmin) {
      const remove = create('button', { className: 'link-button danger-link', text: messages.delete });
      remove.type = 'button';
      remove.setAttribute('aria-label', messages.deleteEntryOf(field.label));
      remove.addEventListener('click', () => void this.run(() => this.remove(field)));
      parts.push(remove);
    }
    return create('li', { className: 'element-item' }, parts);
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
      console.error('Data field action failed', error);
      this.notify('error', this.describeError(error));
      this.render();
    }
  }
}
