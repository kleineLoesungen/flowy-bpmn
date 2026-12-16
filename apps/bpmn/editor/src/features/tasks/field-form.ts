import type { TaskField } from '../../api/engine';
import { create } from '../../dom';
import { locale, messages } from '../../messages';

type Value = string | number | boolean | null;

interface Input {
  field: TaskField;
  element: HTMLElement;
  read: () => Value;
}

let counter = 0;

/**
 * The data fields of a task (ADR 16): those it shows, and fixed ones already
 * entered, as read-only values on top, e.g. to decide on them; those it enters
 * as form inputs, filled with the instance's current values. The browser checks
 * required fields and formats; the engine checks them again.
 */
export class FieldForm {
  readonly element: HTMLElement;
  private readonly inputs: Input[];

  constructor(fields: TaskField[], values: Record<string, unknown>) {
    const shown = fields.filter((field) => field.use === 'show' || field.fixed);
    const entered = fields.filter((field) => field.use === 'enter' && !field.fixed);
    this.inputs = entered.map((field) => input(field, values[field.key]));
    const shownList = create(
      'dl',
      { className: 'task-shown' },
      shown.map((field) =>
        create('div', { className: 'task-shown-entry' }, [
          create('dt', { text: field.label }),
          create('dd', { text: formatValue(field.type, values[field.key]) }),
        ]),
      ),
    );
    shownList.hidden = shown.length === 0;
    const inputs = create(
      'div',
      { className: 'task-fields' },
      this.inputs.map((entry) => entry.element),
    );
    inputs.hidden = entered.length === 0;
    this.element = create('div', { className: 'task-data' }, [shownList, inputs]);
    this.element.hidden = fields.length === 0;
  }

  /** Every field's value by key; `null` for an empty field, which clears it. */
  values(): Record<string, Value> {
    return Object.fromEntries(this.inputs.map((entry) => [entry.field.key, entry.read()]));
  }

  /** Marks the fields the engine refused. */
  mark(keys: string[]): void {
    for (const entry of this.inputs) {
      entry.element.classList.toggle('invalid', keys.includes(entry.field.key));
    }
    this.inputs.find((entry) => keys.includes(entry.field.key))?.element.querySelector<HTMLElement>('input, select, textarea')?.focus();
  }
}

function input(field: TaskField, current: unknown): Input {
  counter += 1;
  const id = `field-${counter}`;
  const caption = create('span', { className: 'field-caption', text: field.label });
  if (field.required === true) {
    caption.append(create('span', { className: 'required-mark', text: ' *' }));
    caption.title = messages.fieldRequired;
  }
  const wrap = (control: HTMLElement, suffix?: string): HTMLElement => {
    const label = create('label', { className: 'task-field' }, [caption]);
    label.htmlFor = id;
    control.id = id;
    const row = suffix ? create('span', { className: 'with-suffix' }, [control, create('span', { text: suffix })]) : control;
    label.append(row);
    return label;
  };
  switch (field.type) {
    case 'long-text': {
      const area = create('textarea');
      area.rows = 3;
      area.maxLength = 5000;
      area.required = field.required === true;
      area.value = typeof current === 'string' ? current : '';
      return { field, element: wrap(area), read: () => text(area.value) };
    }
    case 'number':
    case 'amount': {
      const box = create('input');
      box.type = 'number';
      box.step = field.type === 'amount' ? '0.01' : 'any';
      box.inputMode = 'decimal';
      box.required = field.required === true;
      box.value = typeof current === 'number' ? String(current) : '';
      return {
        field,
        element: wrap(box, field.type === 'amount' ? '€' : undefined),
        read: () => (box.value === '' ? null : Number(box.value)),
      };
    }
    case 'date': {
      const box = create('input');
      box.type = 'date';
      box.required = field.required === true;
      box.value = typeof current === 'string' ? current : '';
      return { field, element: wrap(box), read: () => text(box.value) };
    }
    case 'choice': {
      const empty = create('option', { text: messages.chooseValue });
      empty.value = '';
      const select = create('select', {}, [
        empty,
        ...(field.options ?? []).map((value) => {
          const option = create('option', { text: value });
          option.value = value;
          return option;
        }),
      ]);
      select.required = field.required === true;
      select.value = typeof current === 'string' ? current : '';
      return { field, element: wrap(select), read: () => text(select.value) };
    }
    case 'yes-no': {
      const name = `${id}-yes-no`;
      const radio = (value: boolean, label: string): HTMLElement => {
        const box = create('input');
        box.type = 'radio';
        box.name = name;
        box.value = String(value);
        box.required = field.required === true;
        box.checked = current === value;
        return create('label', { className: 'choice' }, [box, create('span', { text: label })]);
      };
      const set = create('fieldset', { className: 'task-field yes-no' }, [
        create('legend', {}, [caption]),
        radio(true, messages.yes),
        radio(false, messages.no),
      ]);
      const read = (): Value => {
        const chosen = set.querySelector<HTMLInputElement>('input:checked');
        return chosen ? chosen.value === 'true' : null;
      };
      return { field, element: set, read };
    }
    case 'text': {
      const box = create('input');
      box.maxLength = 500;
      box.required = field.required === true;
      box.value = typeof current === 'string' ? current : '';
      return { field, element: wrap(box), read: () => text(box.value) };
    }
  }
}

function text(value: string): string | null {
  const trimmed = value.trim();
  return trimmed === '' ? null : trimmed;
}

/** A value as people read it, in their language: "12,50 €", "24.12.2026", "Ja" (or "€12.50", "24/12/2026", "Yes"). */
export function formatValue(type: string, value: unknown): string {
  if (value === null || value === undefined) {
    return '–';
  }
  if (type === 'amount' && typeof value === 'number') {
    return value.toLocaleString(locale(), { style: 'currency', currency: 'EUR' });
  }
  if (type === 'number' && typeof value === 'number') {
    return value.toLocaleString(locale());
  }
  if (type === 'date' && typeof value === 'string') {
    const [year, month, day] = value.split('-').map(Number);
    const date = new Date(Date.UTC(year ?? 0, (month ?? 1) - 1, day ?? 1));
    return new Intl.DateTimeFormat(locale(), { day: '2-digit', month: '2-digit', year: 'numeric', timeZone: 'UTC' }).format(date);
  }
  if (typeof value === 'boolean') {
    return value ? messages.yes : messages.no;
  }
  return String(value);
}
