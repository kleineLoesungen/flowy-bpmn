import type { Field, FieldType } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { keyFromName } from '../roles/roles-page';

export const FIELD_TYPES: FieldType[] = ['text', 'long-text', 'number', 'amount', 'date', 'choice', 'yes-no'];

/** Longest field key, as the Store accepts it. */
const MAX_KEY = 40;

/** A field key from its label: starts with a letter, at most 40 characters. */
export function fieldKeyFromLabel(label: string): string {
  const key = keyFromName(label).slice(0, MAX_KEY).replace(/-+$/, '');
  return /^[a-z]/.test(key) ? key : `feld-${key}`.slice(0, MAX_KEY).replace(/-+$/, '');
}

interface Row {
  /** Set for fields that exist already: their key stays, values refer to it. */
  key?: string;
  label: HTMLInputElement;
  type: HTMLSelectElement;
  required: HTMLInputElement;
  options: HTMLInputElement;
  element: HTMLElement;
}

/**
 * Edits the fields of one catalog element: label, type, required and the
 * options of a choice. New fields get their key from the label; keys of
 * existing fields never change, because instances store values under them.
 */
export class FieldEditor {
  readonly element: HTMLElement;
  private readonly rows: Row[] = [];
  private readonly list: HTMLElement;

  constructor(
    fields: Field[],
    private readonly onSave: (fields: Field[]) => Promise<void>,
    onCancel: () => void,
  ) {
    this.list = create('ul', { className: 'field-rows' });
    const add = create('button', { text: messages.addField });
    add.type = 'button';
    add.addEventListener('click', () => {
      this.addRow();
      this.rows.at(-1)?.label.focus();
    });
    const save = create('button', { className: 'primary', text: messages.saveFields });
    save.type = 'submit';
    const cancel = create('button', { text: messages.cancel });
    cancel.type = 'button';
    cancel.addEventListener('click', onCancel);
    const form = create('form', { className: 'field-editor' }, [
      create('p', { className: 'muted', text: messages.fieldsHint }),
      this.list,
      create('div', { className: 'field-editor-actions' }, [add, create('span', { className: 'spacer' }), cancel, save]),
    ]);
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      save.disabled = true;
      void this.onSave(this.fields()).finally(() => {
        save.disabled = false;
      });
    });
    this.element = form;
    for (const field of fields) {
      this.addRow(field);
    }
    if (fields.length === 0) {
      this.addRow();
    }
  }

  private addRow(field?: Field): void {
    const label = create('input');
    label.required = true;
    label.maxLength = 200;
    label.placeholder = messages.fieldLabel;
    label.setAttribute('aria-label', messages.fieldLabel);
    label.value = field?.label ?? '';
    const type = create(
      'select',
      {},
      FIELD_TYPES.map((value) => {
        const option = create('option', { text: messages.fieldTypes[value] });
        option.value = value;
        return option;
      }),
    );
    type.setAttribute('aria-label', messages.fieldType);
    type.value = field?.type ?? 'text';
    const required = create('input');
    required.type = 'checkbox';
    required.checked = field?.required === true;
    const options = create('input', { className: 'field-options' });
    options.placeholder = messages.fieldOptionsPlaceholder;
    options.setAttribute('aria-label', messages.fieldOptions);
    options.value = (field?.options ?? []).join(', ');
    const showOptions = (): void => {
      // Kept in place, so the columns of all rows line up.
      const choice = type.value === 'choice';
      options.classList.toggle('field-options-off', !choice);
      options.disabled = !choice;
      options.required = choice;
    };
    type.addEventListener('change', showOptions);
    showOptions();
    const remove = create('button', { className: 'link-button', text: messages.removeField });
    remove.type = 'button';
    const key = create('code', { className: 'field-key', text: field?.key ?? '' });
    if (!field) {
      label.addEventListener('input', () => {
        key.textContent = fieldKeyFromLabel(label.value);
      });
    }
    const element = create('li', { className: 'field-row' }, [
      label,
      type,
      create('label', { className: 'check-row' }, [required, create('span', { text: messages.fieldRequired })]),
      options,
      key,
      remove,
    ]);
    const row: Row = { key: field?.key, label, type, required, options, element };
    remove.addEventListener('click', () => {
      this.rows.splice(this.rows.indexOf(row), 1);
      element.remove();
    });
    this.rows.push(row);
    this.list.append(element);
  }

  private fields(): Field[] {
    return this.rows.map((row) => {
      const type = row.type.value as FieldType;
      const field: Field = {
        key: row.key ?? fieldKeyFromLabel(row.label.value),
        label: row.label.value.trim(),
        type,
        required: row.required.checked,
      };
      if (type === 'choice') {
        field.options = row.options.value
          .split(',')
          .map((option) => option.trim())
          .filter((option) => option !== '');
      }
      return field;
    });
  }
}

/** "Betrag (Pflicht), Datum" for those who only read the catalog. */
export function fieldSummary(fields: Field[]): string {
  return fields
    .map((field) => (field.required === true ? `${field.label} (${messages.fieldRequired})` : field.label))
    .join(', ');
}
