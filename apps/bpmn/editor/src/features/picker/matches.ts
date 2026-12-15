import type { PickerOption } from './search-picker';

/** Every word of the query occurs in the label or the detail, ignoring case. */
export function matches(option: PickerOption, query: string): boolean {
  const text = `${option.label} ${option.detail ?? ''}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter((word) => word !== '')
    .every((word) => text.includes(word));
}
