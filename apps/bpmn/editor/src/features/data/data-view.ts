import type { DataFieldEntry, RunTimes } from '../../api/store';
import { averageTime } from '../processes/run-times';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { DataOverview, DataUse } from '../diagram/diagram';

/** A flow call tasks may start, as far as the data view needs it. */
export interface CalledFlow {
  id: string;
  name: string;
  /** Keys of the fields its latest version uses: only these go there by equal key. */
  dataFields: string[];
}

type OverviewTask = DataOverview['tasks'][number];

/**
 * The data view of a flow (issue #99): which task enters or shows which data
 * field, as a table to read, not to work in. Fields are rows, in the order
 * the flow first uses them; tasks are columns, in the order the flow reaches
 * them, so a field's way through the flow reads from left to right. Call
 * tasks are columns too, with what they hand over and get back (issue #120).
 */
export function renderDataView(
  container: HTMLElement,
  overview: DataOverview,
  catalog: DataFieldEntry[],
  flows: readonly CalledFlow[],
  runTimes?: RunTimes,
): void {
  const keys = fieldOrder(overview);
  if (keys.length === 0) {
    container.replaceChildren(create('p', { className: 'empty-state', text: messages.dataViewEmpty }));
    return;
  }
  const byKey = new Map(catalog.map((field) => [field.key, field]));
  const label = (key: string): string => byKey.get(key)?.label ?? key;
  const calledFlow = (task: OverviewTask): CalledFlow | undefined =>
    flows.find((flow) => flow.id === task.call?.process);
  const fixed = new Set(overview.fixed);
  const table = create('table', { className: 'data-table' }, [
    create('caption', { text: messages.dataViewCaption }),
    create('thead', {}, [
      create('tr', {}, [
        headerCell(messages.dataViewField, 'row-head'),
        ...overview.tasks.map((task) => taskHead(task, calledFlow(task), runTimes)),
      ]),
    ]),
    create(
      'tbody',
      {},
      keys.map((key) =>
        create('tr', {}, [
          fieldCell(key, byKey.get(key), fixed.has(key)),
          ...overview.tasks.map((task) =>
            task.call
              ? callCell(key, task, calledFlow(task), label)
              : useCell(task.data.find((use) => use.field === key)),
          ),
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
    for (const mapping of task.call?.send ?? []) {
      keys.add(mapping.from);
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

/** A task's name with planned and real working days; a call task's also says which flow it starts. */
function taskHead(task: OverviewTask, flow: CalledFlow | undefined, runTimes: RunTimes | undefined): HTMLTableCellElement {
  const cell = headerCell(task.name, 'task-head');
  if (task.duration !== undefined) {
    const days = task.duration;
    cell.append(create('span', { className: 'muted task-days', text: task.call ? messages.upTo(days) : days }));
  }
  const average = runTimes?.tasks[task.id];
  if (average) {
    const text = messages.taskAverageShort(averageTime(average));
    const span = create('span', { className: 'muted task-days', text });
    span.title = messages.taskAverageHint;
    cell.append(span);
  }
  if (task.call) {
    const name = flow?.name ?? (task.call.process || messages.unknownFlowOption);
    cell.append(create('span', { className: 'muted called-flow', text: messages.dataViewCalls(name) }));
  }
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

/**
 * What a call task does with a field, as the engine hands values over
 * (`call::hand_over`): there go the fields the called flow uses by equal key,
 * unless a pair fills that field, and the pairs of `flowy:send`; back come the
 * fields the call task enters, by equal key or from the field of its
 * `flowy:receive` pair.
 */
function callCell(
  key: string,
  task: OverviewTask,
  flow: CalledFlow | undefined,
  label: (key: string) => string,
): HTMLTableCellElement {
  const call = task.call;
  const lines: string[] = [];
  if (call) {
    const pairs = call.send.filter((mapping) => mapping.from === key);
    lines.push(...pairs.map((mapping) => messages.dataViewHandsOverAs(label(mapping.to))));
    if (pairs.length === 0 && flow?.dataFields.includes(key) && !call.send.some((mapping) => mapping.to === key)) {
      lines.push(messages.dataViewHandsOver);
    }
    if (task.data.some((use) => use.field === key && use.use === 'enter')) {
      const pair = call.receive.find((mapping) => mapping.to === key);
      lines.push(pair ? messages.dataViewComesBackFrom(label(pair.from)) : messages.dataViewComesBack);
    }
  }
  return create(
    'td',
    { className: 'use-call' },
    lines.map((line) => create('span', { text: line })),
  );
}
