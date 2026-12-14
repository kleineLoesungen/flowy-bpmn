import type { DataField, DataFieldEntry } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { DataUse } from '../diagram/diagram';
import { SearchPicker } from '../picker/search-picker';
import { NewDataFieldForm } from './new-data-field';

/** What the panel changes in the diagram. */
export interface TaskDataActions {
  /** Replaces the data fields of the selected task. */
  change: (data: DataUse[]) => void;
  /** Fixes a field in the whole flow, or frees it; fixing makes later tasks only show it. */
  setFixed: (key: string, fixed: boolean) => void;
  /** Adds a field to the catalog and returns it. */
  create: (field: DataField) => Promise<DataFieldEntry>;
  run: (action: () => Promise<void>) => Promise<void>;
}

/**
 * The data fields of the selected task (ADR 16): which it enters or shows,
 * whether entering is required, and whether a field is fixed in the flow once
 * entered. Fields come from the catalog; a new one can be added right here.
 */
export class TaskDataPanel {
  readonly element: HTMLElement;
  private readonly list: HTMLElement;
  private readonly picker: SearchPicker;
  private readonly form: NewDataFieldForm;
  private readonly newButton: HTMLButtonElement;
  private data: DataUse[] = [];
  private fixed: string[] = [];
  private catalog: DataFieldEntry[] = [];
  /** Fixed fields an earlier task enters, with its name: here only to show (issue #69). */
  private earlier = new Map<string, string>();

  constructor(private readonly actions: TaskDataActions) {
    this.list = create('ul', { className: 'task-data-list' });
    const input = create('input');
    input.setAttribute('aria-label', messages.addDataField);
    // The picker wraps the field where it is, so it needs a parent first.
    const slot = create('label', { className: 'field-inline' }, [input]);
    this.picker = new SearchPicker({
      input,
      placeholder: messages.addDataField,
      options: () =>
        this.catalog
          .filter((field) => field.deletedAt === null && !this.data.some((data) => data.field === field.key))
          .map((field) => ({ value: field.key, label: field.label, detail: messages.fieldTypes[field.type] })),
      onPick: (option) => {
        this.picker.setValue(undefined);
        this.add(option.value);
      },
    });
    this.newButton = create('button', { className: 'link-button add-link', text: messages.newDataField });
    this.newButton.type = 'button';
    this.form = new NewDataFieldForm(
      (field) =>
        this.actions.run(async () => {
          const created = await this.actions.create(field);
          this.catalog = [...this.catalog, created];
          this.toggleForm(false);
          this.add(created.key);
        }),
      () => this.toggleForm(false),
    );
    this.newButton.addEventListener('click', () => this.toggleForm(true));
    this.element = create('div', { className: 'task-data-panel' }, [
      create('span', { className: 'task-data-title', text: messages.taskData }),
      this.list,
      create('div', { className: 'task-data-add' }, [
        slot,
        this.newButton,
        this.form.element,
      ]),
    ]);
    this.toggleForm(false);
  }

  /** Shows the fields of a newly selected or changed task. */
  show(data: DataUse[], fixed: string[], catalog: DataFieldEntry[], earlier = new Map<string, string>()): void {
    this.data = data;
    this.fixed = fixed;
    this.catalog = catalog;
    this.earlier = earlier;
    this.render();
  }

  /** Closes the form for a new field, e.g. when another task is selected. */
  reset(): void {
    this.toggleForm(false);
  }

  private add(key: string): void {
    const use = this.earlier.has(key) ? 'show' : 'enter';
    this.actions.change([...this.data, { field: key, use, required: false }]);
  }

  private update(index: number, change: Partial<DataUse>): void {
    this.actions.change(this.data.map((entry, at) => (at === index ? { ...entry, ...change } : entry)));
  }

  private toggleForm(visible: boolean): void {
    this.form.element.hidden = !visible;
    this.newButton.hidden = visible;
    if (visible) {
      this.form.reset();
    }
  }

  private render(): void {
    if (this.data.length === 0) {
      this.list.replaceChildren(create('li', { className: 'muted', text: messages.noTaskData }));
      return;
    }
    this.list.replaceChildren(...this.data.map((entry, index) => this.row(entry, index)));
  }

  private row(entry: DataUse, index: number): HTMLElement {
    const field = this.catalog.find((candidate) => candidate.key === entry.field);
    const label = field
      ? field.deletedAt === null
        ? field.label
        : messages.deletedEntry(field.label)
      : messages.unknownDataField(entry.field);
    const fixedBy = this.earlier.get(entry.field);
    // Fixed by an earlier task: here it can only be read.
    const readOnly = fixedBy !== undefined && entry.use === 'show';
    const use = create(
      'select',
      {},
      readOnly ? [option('show', messages.useShow)] : [option('enter', messages.useEnter), option('show', messages.useShow)],
    );
    use.disabled = readOnly;
    use.value = entry.use;
    use.setAttribute('aria-label', messages.dataUseOf(label));
    use.addEventListener('change', () => this.update(index, { use: use.value === 'show' ? 'show' : 'enter' }));
    const required = checkbox(entry.required, messages.fieldRequired, (checked) =>
      this.update(index, { required: checked }),
    );
    required.hidden = entry.use !== 'enter';
    const fixed = checkbox(this.fixed.includes(entry.field), messages.fixedInFlow, (checked) =>
      this.actions.setFixed(entry.field, checked),
    );
    fixed.title = messages.fixedHint;
    // Fixing matters only where a field is entered (issue #69).
    fixed.hidden = entry.use !== 'enter' || fixedBy !== undefined;
    const note = create('span', {
      className: fixedBy !== undefined && entry.use === 'enter' ? 'task-data-note warning' : 'task-data-note muted',
      text: fixedBy === undefined ? '' : entry.use === 'enter' ? messages.fixedEarlierEnter(fixedBy) : messages.fixedEarlier(fixedBy),
    });
    note.hidden = fixedBy === undefined;
    // A small cross: the row names the field, the label names the action.
    const remove = create('button', { className: 'tag-remove task-data-remove', text: '×' });
    remove.type = 'button';
    remove.setAttribute('aria-label', messages.removeDataField(label));
    remove.title = messages.removeDataField(label);
    remove.addEventListener('click', () => this.actions.change(this.data.filter((_, at) => at !== index)));
    return create('li', { className: field?.deletedAt === null ? 'task-data-row' : 'task-data-row unknown' }, [
      create('span', { className: 'task-data-label' }, [
        create('span', { text: label }),
        create('span', { className: 'muted', text: field ? messages.fieldTypes[field.type] : '' }),
      ]),
      use,
      required,
      fixed,
      note,
      remove,
    ]);
  }
}

function option(value: string, text: string): HTMLOptionElement {
  const element = create('option', { text });
  element.value = value;
  return element;
}

function checkbox(checked: boolean, text: string, onChange: (checked: boolean) => void): HTMLElement {
  const box = create('input');
  box.type = 'checkbox';
  box.checked = checked;
  box.addEventListener('change', () => onChange(box.checked));
  return create('label', { className: 'check-row' }, [box, create('span', { text })]);
}
