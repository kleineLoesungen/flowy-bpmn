import type { DataFieldEntry, FieldType, Process } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { CallMapping, CallSettings } from '../diagram/diagram';
import { SearchPicker } from '../picker/search-picker';

/** What the panel needs from the editor. */
export interface CallContext {
  /** Flows the user sees; those with a version and not archived can be started. */
  processes: Process[];
  /** The flow being edited; it must not start itself. */
  own: string | undefined;
  /** Document tasks of the flow, whose documents can go along. */
  documents: { id: string; name: string }[];
  /** The data field catalog; pairs have one type on both sides. */
  catalog: DataFieldEntry[];
  /** Keys of the fields the call task enters; only they can come back. */
  entered: string[];
  /** Keys of the fields tasks of this flow use; only they can be handed over. */
  here: string[];
}

type Direction = 'send' | 'receive';

/** Types a pair can move by an offset (issue #72). */
const WITH_OFFSET = new Set<FieldType>(['date', 'number', 'amount']);

/**
 * The settings of a call task (ADR 19): which flow a person of the lane
 * starts, and which documents go along. Data fields go by equal key; the
 * fields the task enters (in the data panel below) come back at the end.
 * Pairs hand a field over to one with another key, moved by an offset if
 * wanted (issue #72); incomplete pairs stay here until both sides are chosen.
 */
export class CallPanel {
  readonly element: HTMLElement;
  private readonly picker: SearchPicker;
  private readonly documents: HTMLElement;
  private readonly mappings: Record<Direction, HTMLElement>;
  private taskId: string | undefined;
  private settings: CallSettings = { process: '', documents: [], send: [], receive: [] };
  private context: CallContext = {
    processes: [],
    own: undefined,
    documents: [],
    catalog: [],
    entered: [],
    here: [],
  };

  constructor(private readonly onChange: (settings: CallSettings) => void) {
    const input = create('input', { className: 'wide' });
    input.setAttribute('aria-label', messages.callFlow);
    // The picker wraps the field where it is, so it needs a parent first.
    const field = create('label', { className: 'automation-field' }, [create('span', { text: messages.callFlow }), input]);
    this.picker = new SearchPicker({
      input,
      placeholder: messages.callFlowPlaceholder,
      options: () =>
        this.context.processes
          .filter(
            (process) =>
              process.id !== this.context.own &&
              process.archivedAt === null &&
              process.latestVersion !== null &&
              // Only documented flows are never started, not by a call either (issue #153).
              !process.documentationOnly,
          )
          .map((process) => ({ value: process.id, label: process.name })),
      onPick: (option) => this.change({ process: option.value }),
    });
    this.documents = create('div', { className: 'automation-checks' });
    this.mappings = {
      send: create('div', { className: 'call-mappings' }),
      receive: create('div', { className: 'call-mappings' }),
    };
    this.element = create('div', { className: 'automation-panel call-panel' }, [
      create('div', { className: 'automation-title' }, [
        create('strong', { text: messages.callTask }),
        // The explanation is long; it opens on demand (issue #104).
        create('details', { className: 'panel-help' }, [
          create('summary', { text: messages.howItWorks }),
          create('span', { className: 'muted', text: messages.callHint }),
        ]),
      ]),
      field,
      create('div', { className: 'automation-field' }, [
        create('span', { text: messages.callDocuments }),
        this.documents,
      ]),
      create('div', { className: 'automation-field' }, [create('span', { text: messages.callSend }), this.mappings.send]),
      create('div', { className: 'automation-field' }, [
        create('span', { text: messages.callReceive }),
        this.mappings.receive,
      ]),
    ]);
  }

  show(taskId: string, settings: CallSettings, context: CallContext): void {
    // The diagram holds only complete pairs: while they match, keep the rows being filled in.
    const same = taskId === this.taskId && written(this.settings) === written(settings);
    this.taskId = taskId;
    this.context = context;
    if (same) {
      return;
    }
    this.settings = settings;
    this.renderMappings('send');
    this.renderMappings('receive');
    const known = context.processes.find((process) => process.id === settings.process);
    this.picker.setValue(
      settings.process === '' ? undefined : settings.process,
      known?.name ?? (settings.process === '' ? undefined : messages.unknownFlowOption),
    );
    this.renderDocuments();
  }

  private renderDocuments(): void {
    if (this.context.documents.length === 0) {
      this.documents.replaceChildren(create('span', { className: 'muted', text: messages.automationNoDocuments }));
      return;
    }
    this.documents.replaceChildren(
      ...this.context.documents.map((document) => {
        const box = create('input');
        box.type = 'checkbox';
        box.checked = this.settings.documents.includes(document.id);
        box.addEventListener('change', () => {
          const others = this.settings.documents.filter((id) => id !== document.id);
          this.change({ documents: box.checked ? [...others, document.id] : others });
        });
        return create('label', { className: 'check-row' }, [box, create('span', { text: document.name })]);
      }),
    );
  }

  private renderMappings(direction: Direction): void {
    const add = create('button', { className: 'link-button add-link', text: messages.callAddMapping });
    add.type = 'button';
    add.addEventListener('click', () => {
      this.settings = {
        ...this.settings,
        [direction]: [...this.settings[direction], { from: '', to: '', offset: '' }],
      };
      this.renderMappings(direction);
    });
    const rows = this.settings[direction].map((mapping, index) => this.mappingRow(direction, mapping, index));
    this.mappings[direction].replaceChildren(...rows, add);
  }

  /**
   * One pair: here and there in the order the value travels, both pickers
   * offer only fields of the other side's type, and an offset where it can move.
   */
  private mappingRow(direction: Direction, mapping: CallMapping, index: number): HTMLElement {
    const update = (patch: Partial<CallMapping>, render = false) => {
      const list = this.settings[direction].map((entry, at) => (at === index ? { ...entry, ...patch } : entry));
      this.change({ [direction]: list });
      if (render) {
        this.renderMappings(direction);
      }
    };
    const typeOf = (key: string) => this.context.catalog.find((field) => field.key === key)?.type;
    // Only valid choices (issue #84): here the fields of this flow, there those
    // of the called flow's newest version, both of the other side's type.
    const fields = (other: string, only: () => string[]) => () => {
      const type = typeOf(other);
      const allowed = only();
      return this.context.catalog
        .filter(
          (field) =>
            field.deletedAt === null &&
            (type === undefined || field.type === type) &&
            allowed.includes(field.key),
        )
        .map((field) => ({ value: field.key, label: field.label, detail: messages.fieldTypes[field.type] }));
    };
    const here = direction === 'send' ? 'from' : 'to';
    const there = direction === 'send' ? 'to' : 'from';
    const picker = (side: 'from' | 'to', label: string) => {
      const input = create('input');
      input.setAttribute('aria-label', label);
      const slot = create('span', { className: 'call-mapping-field' }, [input]);
      const other = side === 'from' ? 'to' : 'from';
      const only = (): string[] => {
        if (side !== (direction === 'send' ? 'from' : 'to')) {
          return this.context.processes.find((process) => process.id === this.settings.process)?.dataFields ?? [];
        }
        return direction === 'send' ? this.context.here : this.context.entered;
      };
      const field = new SearchPicker({
        input,
        placeholder: label,
        options: fields(mapping[other], only),
        onPick: (option) => update({ [side]: option.value }, true),
      });
      const known = this.context.catalog.find((entry) => entry.key === mapping[side]);
      field.setValue(mapping[side] === '' ? undefined : mapping[side], known?.label);
      return slot;
    };
    const type = typeOf(mapping.from) ?? typeOf(mapping.to);
    const parts: HTMLElement[] = [];
    const herePicker = picker(here, messages.callFieldHere);
    const therePicker = picker(there, messages.callFieldThere);
    parts.push(...(direction === 'send' ? [herePicker, therePicker] : [therePicker, herePicker]));
    if (type !== undefined && WITH_OFFSET.has(type)) {
      const offset = create('input', { className: 'call-offset' });
      offset.inputMode = 'decimal';
      offset.value = mapping.offset;
      offset.placeholder = messages.callOffsetPlaceholder;
      offset.setAttribute('aria-label', messages.callOffset);
      offset.addEventListener('change', () => update({ offset: offset.value.trim() }));
      parts.push(
        create('span', { className: 'call-offset-field' }, [
          offset,
          create('span', { className: 'muted', text: type === 'date' ? messages.callOffsetDays : '' }),
        ]),
      );
    }
    const remove = create('button', { className: 'tag-remove call-mapping-remove', text: '×' });
    remove.type = 'button';
    remove.setAttribute('aria-label', messages.callRemoveMapping);
    remove.title = messages.callRemoveMapping;
    remove.addEventListener('click', () => {
      this.change({ [direction]: this.settings[direction].filter((_, at) => at !== index) });
      this.renderMappings(direction);
    });
    return create('div', { className: 'call-mapping' }, [...parts, remove]);
  }

  private change(patch: Partial<CallSettings>): void {
    this.settings = { ...this.settings, ...patch };
    this.onChange(this.settings);
  }
}

/** What the diagram holds of the settings: incomplete pairs are not written. */
function written(settings: CallSettings): string {
  const pairs = [settings.send, settings.receive].map((list) =>
    list.filter((entry) => entry.from !== '' && entry.to !== ''),
  );
  return JSON.stringify([settings.process, settings.documents, pairs]);
}
