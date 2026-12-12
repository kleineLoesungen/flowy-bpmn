import type { Tag } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { SearchPicker } from '../picker/search-picker';
import { keyFromName } from '../roles/roles-page';

/** Prefix of the picker entry that adds a new tag; never a key, keys have no colon. */
const NEW = 'new:';

export interface TagPickerConfig {
  label: string;
  placeholder: string;
  /** Called with the chosen keys after every change. */
  onChange: (keys: string[]) => void;
  /** If given, only tags it allows are offered, e.g. those that still find something. */
  allowed?: (key: string) => boolean;
  /** If given, a typed name that is no tag yet can be added to the catalog. */
  create?: (tag: { key: string; name: string }) => Promise<Tag>;
}

/**
 * Chosen tags as chips with a remove button, and a search field to add more
 * from the catalog (issue #60). Tags are a catalog like the elements: search
 * first, add a new one only when nothing fits.
 */
export class TagPicker {
  readonly element: HTMLElement;
  private readonly chips: HTMLElement;
  private readonly picker: SearchPicker;
  private readonly input: HTMLInputElement;
  private selected: string[] = [];
  private tags: Tag[] = [];

  constructor(private readonly config: TagPickerConfig) {
    this.chips = create('span', { className: 'tag-chips' });
    this.input = create('input');
    this.input.setAttribute('aria-label', config.placeholder);
    const slot = create('span', { className: 'tag-input' }, [this.input]);
    this.picker = new SearchPicker({
      input: this.input,
      placeholder: config.placeholder,
      options: () => this.options(),
      // Several tags are chosen one after another without leaving the field.
      keepOpen: true,
      onPick: (option) => {
        this.picker.setValue(undefined);
        if (option.value.startsWith(NEW)) {
          void this.add(option.value.slice(NEW.length));
        } else {
          this.change([...this.selected, option.value]);
        }
      },
    });
    this.element = create('div', { className: 'tag-picker' }, [
      create('span', { className: 'tag-picker-label', text: config.label }),
      this.chips,
      slot,
    ]);
  }

  /** Shows the chosen tags; `tags` is the catalog. */
  set(selected: string[], tags: Tag[]): void {
    this.selected = selected;
    this.tags = tags;
    this.renderChips();
  }

  get value(): string[] {
    return this.selected;
  }

  private options(): { value: string; label: string; detail?: string }[] {
    const free = this.tags
      .filter(
        (tag) =>
          tag.deletedAt === null &&
          !this.selected.includes(tag.key) &&
          (this.config.allowed?.(tag.key) ?? true),
      )
      .map((tag) => ({ value: tag.key, label: tag.name }));
    const typed = this.input.value.trim();
    const exists = this.tags.some((tag) => tag.name.toLowerCase() === typed.toLowerCase());
    if (this.config.create && typed !== '' && !exists && keyFromName(typed) !== '') {
      free.push({ value: `${NEW}${typed}`, label: messages.newTag(typed) });
    }
    return free;
  }

  private async add(name: string): Promise<void> {
    if (!this.config.create) {
      return;
    }
    const tag = await this.config.create({ key: keyFromName(name), name });
    this.tags = [...this.tags, tag];
    this.change([...this.selected, tag.key]);
  }

  private change(keys: string[]): void {
    this.selected = keys;
    this.renderChips();
    this.config.onChange(keys);
    // What may be added depends on what is chosen.
    this.picker.refresh();
  }

  private renderChips(): void {
    this.chips.replaceChildren(
      ...this.selected.map((key) => {
        const name = this.tags.find((tag) => tag.key === key)?.name ?? key;
        const remove = create('button', { className: 'tag-remove', text: '×' });
        remove.type = 'button';
        remove.setAttribute('aria-label', messages.removeTag(name));
        // Keep the focus where it is: a closing list would move the button away under the pointer.
        remove.addEventListener('mousedown', (event) => event.preventDefault());
        remove.addEventListener('click', () => this.change(this.selected.filter((candidate) => candidate !== key)));
        return create('span', { className: 'tag-chip' }, [create('span', { text: name }), remove]);
      }),
    );
  }
}

/** Small read-only chips for a list entry. */
export function tagChips(keys: string[], tags: Tag[]): HTMLElement {
  return create(
    'span',
    { className: 'tag-chips small' },
    keys.map((key) => create('span', { className: 'tag-chip', text: tags.find((tag) => tag.key === key)?.name ?? key })),
  );
}
