import type { DataFieldEntry } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { DataOverview, DataUse } from '../diagram/diagram';

/**
 * The data view of a flow (issue #99): which task enters or shows which data
 * field, as a table to read, not to work in. Fields are rows, in the order
 * the flow first uses them; tasks are columns, in the order the flow reaches
 * them, so a field's way through the flow reads from left to right.
 */
export function renderDataView(container: HTMLElement, overview: DataOverview, catalog: DataFieldEntry[]): void {
  const keys = fieldOrder(overview);
  if (keys.length === 0) {
    container.replaceChildren(create('p', { className: 'empty-state', text: messages.dataViewEmpty }));
    return;
  }
  const byKey = new Map(catalog.map((field) => [field.key, field]));
  const fixed = new Set(overview.fixed);
  const table = create('table', { className: 'data-table' }, [
    create('caption', { text: messages.dataViewCaption }),
    create('thead', {}, [
      create('tr', {}, [
        headerCell(messages.dataViewField, 'row-head'),
        ...overview.tasks.map((task) => headerCell(task.name, 'task-head')),
      ]),
    ]),
    create(
      'tbody',
      {},
      keys.map((key) =>
        create('tr', {}, [
          fieldCell(key, byKey.get(key), fixed.has(key)),
          ...overview.tasks.map((task) => useCell(task.data.find((use) => use.field === key))),
        ]),
      ),
    ),
  ]);
  container.replaceChildren(table);
}

/** Keys of the used fields as the flow first meets them, then fields only fixed. */
function fieldOrder(overview: DataOverview): string[] {
  const keys = new Set<string>();
  for (const task of overview.tasks) {
    for (const use of task.data) {
      keys.add(use.field);
    }
  }
  for (const key of overview.fixed) {
    keys.add(key);
  }
  return [...keys];
}

function headerCell(text: string, className: string): HTMLTableCellElement {
  const cell = create('th', { className, text });
  cell.scope = 'col';
  return cell;
}

function fieldCell(key: string, field: DataFieldEntry | undefined, fixed: boolean): HTMLTableCellElement {
  const notes = [field ? messages.fieldTypes[field.type] : '', field?.deletedAt ? messages.trash : ''].filter(Boolean);
  const content = create('div', { className: 'field-cell' }, [
    create('span', { className: 'field-name', text: field?.label ?? messages.unknownDataField(key) }),
    create('span', { className: 'muted', text: notes.join(' · ') }),
  ]);
  if (fixed) {
    content.append(create('span', { className: 'type-badge', text: messages.fixedBadge }));
  }
  const cell = create('th', { className: 'row-head' }, [content]);
  cell.scope = 'row';
  return cell;
}

/** Erfassen (with Pflicht when required) or anzeigen; empty where the task leaves the field alone. */
function useCell(use: DataUse | undefined): HTMLTableCellElement {
  if (!use) {
    return create('td');
  }
  const word = use.use === 'enter' ? messages.useEnter : messages.useShow;
  const cell = create('td', { className: `use-${use.use}` }, [create('span', { text: word })]);
  if (use.use === 'enter' && use.required) {
    cell.append(create('span', { className: 'type-badge', text: messages.fieldRequired }));
  }
  return cell;
}
