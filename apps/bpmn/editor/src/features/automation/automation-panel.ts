import type { Credential, DataFieldEntry } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { AutomationSettings } from '../diagram/diagram';

/** Values about the instance every template may use (`CONTEXT_KEYS` in apps/bpmn/model). */
const CONTEXT_KEYS = [
  'ersteller.name',
  'ersteller.email',
  'bearbeiter.name',
  'bearbeiter.email',
  'vorgang.id',
  'vorgang.link',
  'flow.name',
  'flow.version',
  'heute',
];

const METHODS = ['POST', 'PUT', 'PATCH', 'GET', 'DELETE'];

/** Formats of a webhook body; JSON and XML escape the inserted values. */
const CONTENT_TYPES: [string, string][] = [
  ['application/json', 'JSON'],
  ['application/xml', 'XML'],
  ['application/yaml', 'YAML'],
  ['text/plain', 'Text'],
];

/** What the panel needs from the editor. */
export interface AutomationContext {
  /** Document tasks of the flow, for bodies and attachments. */
  documents: { id: string; name: string }[];
  credentials: Credential[];
  /** Keys of the data fields the flow uses, with their catalog entries. */
  fields: string[];
  catalog: DataFieldEntry[];
}

type Field = HTMLInputElement | HTMLTextAreaElement;

/**
 * The settings of the selected automatic task (ADR 18): webhook, mail or
 * document, with templates and the placeholders they may use. Every change is
 * one undoable step in the diagram.
 */
export class AutomationPanel {
  readonly element: HTMLElement;
  private settings: AutomationSettings | undefined;
  private taskId: string | undefined;
  private context: AutomationContext | undefined;
  /** The text field a tapped placeholder goes into. */
  private target: Field | undefined;

  constructor(private readonly onChange: (settings: AutomationSettings) => void) {
    this.element = create('div', { className: 'automation-panel' });
  }

  /**
   * Shows the settings of a task. Renders anew only for another task or when
   * the settings differ from the form, so typing is never interrupted.
   */
  show(taskId: string, settings: AutomationSettings, context: AutomationContext): void {
    const same = taskId === this.taskId && JSON.stringify(settings) === JSON.stringify(this.settings);
    this.taskId = taskId;
    this.settings = settings;
    this.context = context;
    if (!same) {
      this.render(settings, context);
    }
  }

  private change(patch: Partial<AutomationSettings>): void {
    if (!this.settings) {
      return;
    }
    this.settings = { ...this.settings, ...patch } as AutomationSettings;
    this.onChange(this.settings);
    // These choices show or hide other fields.
    if (this.context && ['method', 'document', 'auth'].some((key) => key in patch)) {
      this.render(this.settings, this.context);
    }
  }

  private render(settings: AutomationSettings, context: AutomationContext): void {
    this.target = undefined;
    const title = create('div', { className: 'automation-title' }, [
      create('strong', { text: messages.automationKinds[settings.kind] ?? settings.kind }),
      create('span', { className: 'muted', text: messages.automationHints[settings.kind] ?? '' }),
    ]);
    const form =
      settings.kind === 'webhook'
        ? this.webhook(settings, context)
        : settings.kind === 'mail'
          ? this.mail(settings, context)
          : this.document(settings);
    this.element.replaceChildren(title, ...form, this.placeholders(context));
  }

  private webhook(settings: Extract<AutomationSettings, { kind: 'webhook' }>, context: AutomationContext): HTMLElement[] {
    const url = this.text('input', settings.url, (url) => this.change({ url }));
    url.placeholder = 'https://…';
    url.classList.add('wide');
    const method = select(
      METHODS.map((value) => [value, value]),
      settings.method,
      (value) => this.change({ method: value }),
    );
    const rows = [field(messages.automationUrl, url), field(messages.automationMethod, method)];
    if (settings.method !== 'GET') {
      const source = select(
        [
          ['', messages.automationBodyTemplate],
          ...context.documents.map((document): [string, string] => [
            document.id,
            messages.automationBodyDocument(document.name),
          ]),
        ],
        settings.document,
        (document) => this.change({ document }),
      );
      rows.push(field(messages.automationBodySource, source));
      if (settings.document === '') {
        const type = select(CONTENT_TYPES, settings.contentType, (contentType) => this.change({ contentType }));
        const body = this.text('textarea', settings.body, (body) => this.change({ body }));
        rows.push(field(messages.automationContentType, type), field(messages.automationTemplate, body));
      }
    }
    const auth = select(
      [
        ['none', messages.automationAuthNone],
        ['header', messages.automationAuthHeader],
        ['hmac', messages.automationAuthHmac],
      ],
      settings.auth,
      (value) => this.change({ auth: value === 'header' || value === 'hmac' ? value : 'none' }),
    );
    rows.push(field(messages.automationAuth, auth));
    if (settings.auth !== 'none') {
      if (settings.auth === 'header') {
        const header = this.text('input', settings.header, (header) => this.change({ header }));
        header.placeholder = 'Authorization';
        rows.push(field(messages.automationHeader, header));
      }
      const known = context.credentials.some((credential) => credential.key === settings.credential);
      const credential = select(
        [
          ['', messages.chooseValue],
          ...context.credentials.map((entry): [string, string] => [entry.key, entry.name]),
          ...(known || settings.credential === '' ? [] : [[settings.credential, settings.credential] as [string, string]]),
        ],
        settings.credential,
        (key) => this.change({ credential: key }),
      );
      rows.push(field(messages.automationCredential, credential));
      if (context.credentials.length === 0) {
        rows.push(create('p', { className: 'muted', text: messages.automationNoCredentials }));
      }
      if (settings.auth === 'hmac') {
        rows.push(create('p', { className: 'muted', text: messages.automationAuthHmacHint }));
      }
    }
    return rows;
  }

  private mail(settings: Extract<AutomationSettings, { kind: 'mail' }>, context: AutomationContext): HTMLElement[] {
    const to = this.text('input', settings.to, (value) => this.change({ to: value }));
    to.placeholder = messages.automationToHint;
    to.classList.add('wide');
    const subject = this.text('input', settings.subject, (value) => this.change({ subject: value }));
    subject.classList.add('wide');
    const body = this.text('textarea', settings.body, (value) => this.change({ body: value }));
    const attachments =
      context.documents.length === 0
        ? create('span', { className: 'muted', text: messages.automationNoDocuments })
        : create(
            'div',
            { className: 'automation-checks' },
            context.documents.map((document) => {
              const box = create('input');
              box.type = 'checkbox';
              box.checked = settings.attachments.includes(document.id);
              box.addEventListener('change', () => {
                const others = settings.attachments.filter((id) => id !== document.id);
                this.change({ attachments: box.checked ? [...others, document.id] : others });
              });
              return create('label', { className: 'check-row' }, [box, create('span', { text: document.name })]);
            }),
          );
    return [
      field(messages.automationTo, to),
      field(messages.automationSubject, subject),
      field(messages.automationText, body),
      field(messages.automationAttachments, attachments),
    ];
  }

  private document(settings: Extract<AutomationSettings, { kind: 'document' }>): HTMLElement[] {
    const name = this.text('input', settings.name, (value) => this.change({ name: value }));
    name.placeholder = 'antrag.json';
    const body = this.text('textarea', settings.body, (value) => this.change({ body: value }));
    return [
      field(messages.automationFileName, name),
      create('p', { className: 'muted', text: messages.automationFileNameHint }),
      field(messages.automationContent, body),
    ];
  }

  /** Buttons for every placeholder; a tap inserts it where the cursor was. */
  private placeholders(context: AutomationContext): HTMLElement {
    const chip = (key: string, label: string) => {
      const button = create('button', { className: 'placeholder-chip', text: `{{${key}}}` });
      button.type = 'button';
      button.title = label;
      // Keep the focus in the text field, so the cursor position stays known.
      button.addEventListener('mousedown', (event) => event.preventDefault());
      button.addEventListener('click', () => this.insert(`{{${key}}}`));
      return button;
    };
    const fields = context.fields.map((key) => {
      const entry = context.catalog.find((candidate) => candidate.key === key);
      return chip(key, entry?.label ?? key);
    });
    const values = CONTEXT_KEYS.map((key) => chip(key, messages.placeholderNames[key] ?? key));
    return create('details', { className: 'automation-placeholders' }, [
      create('summary', { text: messages.placeholders }),
      create('p', { className: 'muted', text: messages.placeholdersHint }),
      create('div', { className: 'placeholder-list' }, [...fields, ...values]),
    ]);
  }

  private insert(text: string): void {
    const target = this.target;
    if (!target) {
      return;
    }
    const start = target.selectionStart ?? target.value.length;
    const end = target.selectionEnd ?? start;
    target.setRangeText(text, start, end, 'end');
    target.focus();
    target.dispatchEvent(new Event('change'));
  }

  /** A text field that reports on `change` (leaving it), not on every key. */
  private text<K extends 'input' | 'textarea'>(
    tag: K,
    value: string,
    onChange: (value: string) => void,
  ): HTMLElementTagNameMap[K] {
    const element = create(tag);
    element.value = value;
    element.spellcheck = false;
    if (element instanceof HTMLTextAreaElement) {
      element.rows = 5;
    }
    element.addEventListener('focus', () => {
      this.target = element;
    });
    element.addEventListener('change', () => onChange(element.value));
    return element;
  }
}

function field(label: string, control: HTMLElement): HTMLElement {
  return create('label', { className: 'automation-field' }, [create('span', { text: label }), control]);
}

function select(options: [string, string][], value: string, onChange: (value: string) => void): HTMLSelectElement {
  const element = create(
    'select',
    {},
    options.map(([optionValue, text]) => {
      const option = create('option', { text });
      option.value = optionValue;
      return option;
    }),
  );
  element.value = value;
  element.addEventListener('change', () => onChange(element.value));
  return element;
}
