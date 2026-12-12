import { create } from '../../dom';
import { messages } from '../../messages';

/** One entry of a picker. */
export interface PickerOption {
  value: string;
  label: string;
  /** Shown smaller next to the label and searched too, e.g. an e-mail or key. */
  detail?: string;
  /** Entries with the same group are shown under one heading, in the given order. */
  group?: string;
}

export interface SearchPickerConfig {
  /** The text field the picker is built around. */
  input: HTMLInputElement;
  placeholder: string;
  /** All entries; called on every search, so it may return fresh data. */
  options: () => PickerOption[];
  onPick: (option: PickerOption) => void;
  /** After a pick the list opens again for the next one, e.g. for several tags. */
  keepOpen?: boolean;
  /** Most entries shown at once; the rest is reached by typing. */
  limit?: number;
}

const DEFAULT_LIMIT = 50;
let nextId = 0;

/** Every word of the query occurs in the label or the detail, ignoring case. */
export function matches(option: PickerOption, query: string): boolean {
  const text = `${option.label} ${option.detail ?? ''}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word !== '')
    .every((word) => text.includes(word));
}

/**
 * A text field with a list of matching entries below it (ARIA combobox), for
 * choosing among hundreds of roles, people or elements on desktop and phone.
 * Shows the chosen entry's label while not in use.
 */
export class SearchPicker {
  private readonly input: HTMLInputElement;
  private readonly list: HTMLUListElement;
  private readonly limit: number;
  private selected: PickerOption | undefined;
  private shown: PickerOption[] = [];
  private active = -1;

  constructor(private readonly config: SearchPickerConfig) {
    this.input = config.input;
    this.limit = config.limit ?? DEFAULT_LIMIT;
    const listId = `picker-list-${String(nextId++)}`;
    this.list = create('ul', { className: 'picker-list' });
    this.list.id = listId;
    this.list.setAttribute('role', 'listbox');
    this.list.hidden = true;

    const wrapper = create('div', { className: 'picker' });
    this.input.replaceWith(wrapper);
    wrapper.append(this.input, this.list);

    this.input.type = 'text';
    this.input.autocomplete = 'off';
    this.input.placeholder = config.placeholder;
    this.input.classList.add('picker-input');
    this.input.setAttribute('role', 'combobox');
    this.input.setAttribute('aria-autocomplete', 'list');
    this.input.setAttribute('aria-controls', listId);
    this.input.setAttribute('aria-expanded', 'false');

    this.input.addEventListener('focus', () => this.start());
    // A tap into the field that already has the focus opens the list again.
    this.input.addEventListener('click', () => {
      if (this.list.hidden) {
        this.start();
      }
    });
    this.input.addEventListener('input', () => this.open(this.input.value));
    this.input.addEventListener('keydown', (event) => this.onKey(event));
    this.input.addEventListener('blur', () => this.close());
    // Keep the focus in the field, so the click picks before the blur closes the list.
    this.list.addEventListener('mousedown', (event) => event.preventDefault());
    // Inside a <label> a click on an entry would also click the field and open the list again.
    this.list.addEventListener('click', (event) => event.preventDefault());
  }

  /** The chosen value, if any. */
  get value(): string | undefined {
    return this.selected?.value;
  }

  /** Shows `value` as chosen without calling `onPick`; unknown values show as themselves. */
  setValue(value: string | undefined, fallbackLabel?: string): void {
    if (value === undefined) {
      this.selected = undefined;
    } else {
      this.selected = this.config.options().find((option) => option.value === value) ?? {
        value,
        label: fallbackLabel ?? value,
      };
    }
    this.showSelected();
  }

  /** Shows the entries again if the list is open, e.g. after they changed. */
  refresh(): void {
    if (!this.list.hidden) {
      this.open(this.input.value);
    }
  }

  set disabled(disabled: boolean) {
    this.input.disabled = disabled;
  }

  focus(): void {
    this.input.focus();
  }

  /**
   * Opens the list with all entries. The field is emptied, so typing searches
   * right away instead of being added to the chosen label; the label stays
   * visible as placeholder and comes back when the list closes.
   */
  private start(): void {
    this.input.value = '';
    this.input.placeholder = this.selected?.label ?? this.config.placeholder;
    this.open('');
    // On phones the keyboard covers the lower half: move the field up so the list stays visible.
    if (window.matchMedia('(max-width: 47.99rem)').matches) {
      this.input.scrollIntoView({ block: 'start', behavior: 'smooth' });
    }
  }

  private open(query: string): void {
    const found = this.config.options().filter((option) => matches(option, query));
    this.shown = found.slice(0, this.limit);
    this.active = this.shown.findIndex((option) => option.value === this.selected?.value);
    this.render(found.length - this.shown.length);
    this.list.hidden = false;
    this.input.setAttribute('aria-expanded', 'true');
  }

  private close(): void {
    this.input.placeholder = this.config.placeholder;
    this.list.hidden = true;
    this.input.setAttribute('aria-expanded', 'false');
    this.input.removeAttribute('aria-activedescendant');
    this.showSelected();
  }

  private pick(option: PickerOption): void {
    this.selected = option;
    this.close();
    this.config.onPick(option);
    if (this.config.keepOpen && document.activeElement === this.input) {
      this.start();
    }
  }

  private showSelected(): void {
    this.input.value = this.selected?.label ?? '';
  }

  private onKey(event: KeyboardEvent): void {
    if (this.list.hidden && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
      this.open('');
      event.preventDefault();
      return;
    }
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      const step = event.key === 'ArrowDown' ? 1 : -1;
      this.active = Math.max(0, Math.min(this.shown.length - 1, this.active + step));
      this.highlight();
      event.preventDefault();
    } else if (event.key === 'Enter' && !this.list.hidden) {
      const option = this.shown[this.active] ?? (this.shown.length === 1 ? this.shown[0] : undefined);
      if (option) {
        this.pick(option);
      }
      event.preventDefault();
    } else if (event.key === 'Escape' && !this.list.hidden) {
      this.close();
      event.preventDefault();
      event.stopPropagation();
    }
  }

  private render(more: number): void {
    const items: HTMLElement[] = [];
    let group: string | undefined;
    this.shown.forEach((option, index) => {
      if (option.group !== undefined && option.group !== group) {
        group = option.group;
        const heading = create('li', { className: 'picker-group', text: group });
        heading.setAttribute('role', 'presentation');
        items.push(heading);
      }
      const item = create('li', { className: 'picker-option' }, [
        create('span', { text: option.label }),
        ...(option.detail ? [create('span', { className: 'muted', text: option.detail })] : []),
      ]);
      item.id = `${this.list.id}-${String(index)}`;
      item.setAttribute('role', 'option');
      item.setAttribute('aria-selected', String(option.value === this.selected?.value));
      item.addEventListener('click', () => this.pick(option));
      items.push(item);
    });
    if (this.shown.length === 0) {
      items.push(create('li', { className: 'picker-note', text: messages.noMatchesShort }));
    }
    if (more > 0) {
      items.push(create('li', { className: 'picker-note', text: messages.moreMatches(more) }));
    }
    this.list.replaceChildren(...items);
    this.highlight();
  }

  private highlight(): void {
    const options = this.list.querySelectorAll<HTMLElement>('[role="option"]');
    options.forEach((item, index) => item.classList.toggle('active', index === this.active));
    const current = options[this.active];
    if (current) {
      this.input.setAttribute('aria-activedescendant', current.id);
      current.scrollIntoView({ block: 'nearest' });
    } else {
      this.input.removeAttribute('aria-activedescendant');
    }
  }
}
