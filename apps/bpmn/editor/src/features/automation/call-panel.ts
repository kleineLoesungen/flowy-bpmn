import type { Process } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { CallSettings } from '../diagram/diagram';
import { SearchPicker } from '../picker/search-picker';

/** What the panel needs from the editor. */
export interface CallContext {
  /** Flows the user sees; those with a version and not archived can be started. */
  processes: Process[];
  /** The flow being edited; it must not start itself. */
  own: string | undefined;
  /** Document tasks of the flow, whose documents can go along. */
  documents: { id: string; name: string }[];
}

/**
 * The settings of a call task (ADR 19): which flow a person of the lane
 * starts, and which documents go along. Data fields go by equal key; the
 * fields the task enters (in the data panel below) come back at the end.
 */
export class CallPanel {
  readonly element: HTMLElement;
  private readonly picker: SearchPicker;
  private readonly documents: HTMLElement;
  private settings: CallSettings = { process: '', documents: [] };
  private context: CallContext = { processes: [], own: undefined, documents: [] };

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
              process.id !== this.context.own && process.archivedAt === null && process.latestVersion !== null,
          )
          .map((process) => ({ value: process.id, label: process.name })),
      onPick: (option) => this.change({ process: option.value }),
    });
    this.documents = create('div', { className: 'automation-checks' });
    this.element = create('div', { className: 'automation-panel call-panel' }, [
      create('div', { className: 'automation-title' }, [
        create('strong', { text: messages.callTask }),
        create('span', { className: 'muted', text: messages.callHint }),
      ]),
      field,
      create('div', { className: 'automation-field' }, [
        create('span', { text: messages.callDocuments }),
        this.documents,
      ]),
    ]);
  }

  show(settings: CallSettings, context: CallContext): void {
    this.settings = settings;
    this.context = context;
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

  private change(patch: Partial<CallSettings>): void {
    this.settings = { ...this.settings, ...patch };
    this.onChange(this.settings);
  }
}
