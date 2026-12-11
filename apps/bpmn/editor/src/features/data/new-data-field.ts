import type { DataField, FieldType } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { keyFromName } from '../roles/roles-page';

export const FIELD_TYPES: FieldType[] = ['text', 'long-text', 'number', 'amount', 'date', 'choice', 'yes-no'];

/** Longest field key, as the Store accepts it. */
const MAX_KEY = 40;

/** A data field key from its label: starts with a letter, at most 40 characters. */
export function fieldKeyFromLabel(label: string): string {
  const key = keyFromName(label).slice(0, MAX_KEY).replace(/-+$/, '');
  return /^[a-z]/.test(key) ? key : `feld-${key}`.slice(0, MAX_KEY).replace(/-+$/, '');
}

/** Options as typed: separated by commas, trimmed, empty ones dropped. */
export function optionsFrom(text: string): string[] {
  return text
    .split(',')
    .map((option) => option.trim())
    .filter((option) => option !== '');
}

/** A select with the field types, labelled in German. */
export function typeSelect(): HTMLSelectElement {
  const select = create(
    'select',
    {},
    FIELD_TYPES.map((value) => {
      const option = create('option', { text: messages.fieldTypes[value] });
      option.value = value;
      return option;
    }),
  );
  select.setAttribute('aria-label', messages.fieldType);
  return select;
}

/**
 * The form to add a data field: label, type and, for a choice, its options.
 * The key follows the label and is shown, because it never changes.
 */
export class NewDataFieldForm {
  readonly element: HTMLFormElement;
  private readonly label: HTMLInputElement;
  private readonly type: HTMLSelectElement;
  private readonly options: HTMLInputElement;
  private readonly key: HTMLElement;

  constructor(onSubmit: (field: DataField) => Promise<void>, onCancel?: () => void) {
    this.label = create('input');
    this.label.required = true;
    this.label.maxLength = 200;
    this.label.placeholder = messages.fieldLabel;
    this.label.setAttribute('aria-label', messages.fieldLabel);
    this.label.autocomplete = 'off';
    this.type = typeSelect();
    this.options = create('input', { className: 'field-options' });
    this.options.placeholder = messages.fieldOptionsPlaceholder;
    this.options.setAttribute('aria-label', messages.fieldOptions);
    this.key = create('code', { className: 'field-key' });
    const showOptions = (): void => {
      const choice = this.type.value === 'choice';
      this.options.hidden = !choice;
      this.options.required = choice;
    };
    this.type.addEventListener('change', showOptions);
    showOptions();
    this.label.addEventListener('input', () => {
      this.key.textContent = fieldKeyFromLabel(this.label.value);
    });
    const submit = create('button', { className: 'primary', text: messages.create });
    submit.type = 'submit';
    const children: HTMLElement[] = [this.label, this.type, this.options, this.key, submit];
    if (onCancel) {
      const cancel = create('button', { text: messages.cancel });
      cancel.type = 'button';
      cancel.addEventListener('click', onCancel);
      children.push(cancel);
    }
    this.element = create('form', { className: 'inline-form new-data-field' }, children);
    this.element.addEventListener('submit', (event) => {
      event.preventDefault();
      submit.disabled = true;
      void onSubmit(this.value()).finally(() => {
        submit.disabled = false;
      });
    });
  }

  /** Empties the form and puts the cursor into the label. */
  reset(label = ''): void {
    this.label.value = label;
    this.key.textContent = label === '' ? '' : fieldKeyFromLabel(label);
    this.type.value = 'text';
    this.type.dispatchEvent(new Event('change'));
    this.options.value = '';
    this.label.focus();
  }

  private value(): DataField {
    const type = this.type.value as FieldType;
    const field: DataField = { key: fieldKeyFromLabel(this.label.value), label: this.label.value.trim(), type };
    if (type === 'choice') {
      field.options = optionsFrom(this.options.value);
    }
    return field;
  }
}
