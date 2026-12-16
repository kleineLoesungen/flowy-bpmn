/**
 * The form that opens a .bpmn file as a new flow (issue #94): name and owner
 * role as when creating one, then what the file names that this installation
 * does not know, each with a suggestion, and what flowy changes or cannot run.
 */
import type { DataField, FieldType } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { FIELD_TYPES, optionsFrom } from '../data/new-data-field';
import { type PickerOption, SearchPicker } from '../picker/search-picker';
import {
  type Catalogs,
  type FieldChoice,
  type FileFindings,
  flowName,
  type ImportDecisions,
  isDecided,
  type ReferenceChoice,
  type RoleChoice,
  suggest,
  unknownCalls,
  unknownElements,
  unknownFields,
  unknownRoles,
} from './import-plan';

/** Elements of the import form in index.html. */
export interface ImportUi {
  form: HTMLFormElement;
  file: HTMLInputElement;
  title: HTMLElement;
  name: HTMLInputElement;
  owner: HTMLInputElement;
  mappings: HTMLElement;
  cancel: HTMLButtonElement;
}

/** What the person asked for: the file, the flow's name and owner, and the decisions. */
export interface ImportRequest {
  xml: string;
  name: string;
  ownerRole: string;
  decisions: ImportDecisions;
}

export interface ImportContext {
  catalogs: () => Catalogs;
  /** Roles the person may let the flow belong to, as when creating one. */
  owners: () => PickerOption[];
  /** The owner chosen unless the person picks another, as when creating a flow. */
  presetOwner: () => string | undefined;
  mayCreateRoles: boolean;
  /** The file was read; reads it with `readBpmnFile`. */
  read: (xml: string) => FileFindings | undefined;
  onImport: (request: ImportRequest) => Promise<void>;
  onError: (text: string) => void;
  /** Called when the form opens or closes, to hide or show the rest. */
  onToggle: (open: boolean) => void;
}

/** One thing to decide: its row in the form and how to read the choice when the form is sent. */
interface Row<T> {
  ref: string;
  element: HTMLElement;
  read: () => T;
}

interface Rows {
  roles: Row<RoleChoice>[];
  fields: Row<FieldChoice>[];
  elements: Row<ReferenceChoice>[];
  calls: Row<ReferenceChoice>[];
}

export class ImportForm {
  private readonly owner: SearchPicker;
  private xml = '';
  private rows: Rows = { roles: [], fields: [], elements: [], calls: [] };

  constructor(
    private readonly ui: ImportUi,
    private readonly context: ImportContext,
  ) {
    this.owner = new SearchPicker({
      input: ui.owner,
      placeholder: messages.searchRole,
      options: () => context.owners(),
      onPick: () => undefined,
    });
    ui.file.addEventListener('change', () => {
      const file = ui.file.files?.[0];
      ui.file.value = '';
      if (file) {
        void file.text().then((xml) => this.show(file.name, xml));
      }
    });
    ui.cancel.addEventListener('click', () => this.close());
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.send();
    });
  }

  /** Lets the person pick a file. */
  pick(): void {
    this.ui.file.click();
  }

  close(): void {
    this.ui.form.hidden = true;
    this.ui.mappings.replaceChildren();
    this.xml = '';
    this.context.onToggle(false);
  }

  private show(fileName: string, xml: string): void {
    const findings = this.context.read(xml);
    const refusal = !findings
      ? messages.importNotBpmn
      : findings.processes === 0
        ? messages.importNoProcess
        : findings.processes > 1
          ? messages.importManyProcesses
          : undefined;
    if (!findings || refusal) {
      this.context.onError(refusal ?? messages.importNotBpmn);
      return;
    }
    this.xml = xml;
    const catalogs = this.context.catalogs();
    const suggested = suggest(findings, catalogs, this.context.mayCreateRoles);
    this.ui.title.textContent = messages.importTitle(fileName);
    this.ui.name.value = flowName(findings, fileName);
    this.owner.setValue(this.context.presetOwner());
    this.rows = {
      roles: unknownRoles(findings, catalogs).map((role) =>
        roleRow(role.ref, role.name, suggested.roles.get(role.ref) ?? { kind: 'open' }, catalogs),
      ),
      fields: unknownFields(findings, catalogs).map((field) =>
        fieldRow(field.ref, `${field.label} (${messages.fieldTypes[field.type]})`, suggested.fields.get(field.ref), catalogs),
      ),
      elements: unknownElements(findings, catalogs).map((key) =>
        referenceRow(key, suggested.elements.get(key), catalogs.elements),
      ),
      calls: unknownCalls(findings, catalogs).map((key) => referenceRow(key, suggested.calls.get(key), catalogs.flows)),
    };
    this.ui.mappings.replaceChildren(...this.sections(findings));
    this.ui.form.hidden = false;
    this.context.onToggle(true);
    this.ui.name.focus();
  }

  /** Sections only for what needs a decision, then the notes. */
  private sections(findings: FileFindings): HTMLElement[] {
    const rolesHint = this.context.mayCreateRoles ? messages.importRolesHint : messages.importRolesHintNoCreate;
    const sections = [
      section(messages.importRoles, rolesHint, this.rows.roles),
      section(messages.importFields, messages.importFieldsHint, this.rows.fields),
      section(messages.importElements, messages.importElementsHint, this.rows.elements),
      section(messages.importCalls, messages.importCallsHint, this.rows.calls),
    ].filter((element) => element !== undefined);
    const notes = [
      ...(findings.conditions.length > 0 ? [messages.importConditions(findings.conditions.join(', '))] : []),
      ...(findings.unsupported.length > 0 ? [messages.importUnsupported(findings.unsupported.join(', '))] : []),
    ];
    if (notes.length > 0) {
      sections.push(
        create('section', { className: 'import-section import-notes' }, [
          create('h4', { text: messages.importHints }),
          create(
            'ul',
            { className: 'plain-list' },
            notes.map((note) => create('li', { text: note })),
          ),
        ]),
      );
    }
    return sections;
  }

  private async send(): Promise<void> {
    const ownerRole = this.owner.value ?? '';
    if (ownerRole === '') {
      this.context.onError(messages.chooseOwner);
      this.owner.focus();
      return;
    }
    const read = <T>(rows: Row<T>[]) => new Map(rows.map((row) => [row.ref, row.read()]));
    const decisions: ImportDecisions = {
      roles: read(this.rows.roles),
      fields: read(this.rows.fields),
      elements: read(this.rows.elements),
      calls: read(this.rows.calls),
    };
    if (!isDecided(decisions)) {
      this.context.onError(messages.importRoleMissing);
      return;
    }
    await this.context.onImport({ xml: this.xml, name: this.ui.name.value.trim(), ownerRole, decisions });
  }
}

function section<T>(title: string, hint: string, rows: Row<T>[]): HTMLElement | undefined {
  if (rows.length === 0) {
    return undefined;
  }
  return create('fieldset', { className: 'import-section' }, [
    create('legend', { text: title }),
    create('p', { className: 'muted', text: hint }),
    ...rows.map((row) => row.element),
  ]);
}

function row(label: string, controls: HTMLElement[]): HTMLElement {
  return create('label', { className: 'field import-row' }, [create('span', { text: label }), ...controls]);
}

const EXISTING = 'existing:';

function existing(value: string): string | undefined {
  return value.startsWith(EXISTING) ? value.slice(EXISTING.length) : undefined;
}

/** A role: an existing one, a new one if the person may create it, or none. */
function roleRow(ref: string, name: string, suggested: RoleChoice, catalogs: Catalogs): Row<RoleChoice> {
  const select = create('select');
  select.required = true;
  select.append(option(messages.importChooseRole, ''));
  for (const role of catalogs.roles.filter((candidate) => !candidate.builtIn && !candidate.deletedAt)) {
    select.append(option(role.name, `${EXISTING}${role.key}`));
  }
  if (suggested.kind === 'create') {
    select.append(option(messages.importCreateRole(suggested.name, suggested.key), 'create'));
  }
  select.append(option(messages.importNoRole, 'none'));
  select.value =
    suggested.kind === 'existing' ? `${EXISTING}${suggested.key}` : suggested.kind === 'open' ? '' : suggested.kind;
  const read = (): RoleChoice => {
    const key = existing(select.value);
    if (key !== undefined) {
      return { kind: 'existing', key };
    }
    if (select.value === 'create' && suggested.kind === 'create') {
      return suggested;
    }
    return select.value === 'none' ? { kind: 'none' } : { kind: 'open' };
  };
  return { ref, element: row(name, [select]), read };
}

/** A data field: an existing one, or a new one with label, type and options. */
function fieldRow(ref: string, label: string, suggested: FieldChoice | undefined, catalogs: Catalogs): Row<FieldChoice> {
  const select = create('select');
  for (const field of catalogs.fields) {
    select.append(option(`${field.label} (${messages.fieldTypes[field.type]})`, `${EXISTING}${field.key}`));
  }
  select.append(option(messages.importCreateField, 'create'));
  const draft: DataField =
    suggested?.kind === 'create' ? suggested.field : { key: ref, label, type: 'text' };
  const { details, name, type, options } = newFieldControls(draft);
  const update = () => {
    const creating = select.value === 'create';
    details.hidden = !creating;
    name.required = creating;
    options.hidden = type.value !== 'choice';
    options.required = creating && type.value === 'choice';
  };
  select.value = suggested?.kind === 'existing' ? `${EXISTING}${suggested.key}` : 'create';
  select.addEventListener('change', update);
  type.addEventListener('change', update);
  update();
  const read = (): FieldChoice => {
    const key = existing(select.value);
    if (key !== undefined) {
      return { kind: 'existing', key };
    }
    const fieldType = type.value as FieldType;
    const choice = fieldType === 'choice' ? { options: optionsFrom(options.value) } : {};
    return { kind: 'create', field: { key: draft.key, label: name.value.trim(), type: fieldType, ...choice } };
  };
  return { ref, element: row(label, [select, details]), read };
}

/** Label, type and options of a field to create, filled as the file has it. */
function newFieldControls(draft: DataField) {
  const name = create('input');
  name.maxLength = 200;
  name.value = draft.label;
  name.setAttribute('aria-label', messages.fieldLabel);
  const type = create(
    'select',
    {},
    FIELD_TYPES.map((value) => option(messages.fieldTypes[value], value)),
  );
  type.value = draft.type;
  type.setAttribute('aria-label', messages.fieldType);
  const options = create('input');
  options.placeholder = messages.fieldOptionsPlaceholder;
  options.setAttribute('aria-label', messages.fieldOptionsPlaceholder);
  const details = create('span', { className: 'import-new-field' }, [name, type, options]);
  return { details, name, type, options };
}

/** A catalog element or called flow: an existing one, or removed. */
function referenceRow(
  key: string,
  suggested: ReferenceChoice | undefined,
  known: Catalogs['elements'],
): Row<ReferenceChoice> {
  const select = create('select');
  select.append(option(messages.importRemove, 'remove'));
  for (const entry of known) {
    select.append(option(entry.name, `${EXISTING}${entry.key}`));
  }
  select.value = suggested?.kind === 'existing' ? `${EXISTING}${suggested.key}` : 'remove';
  const read = (): ReferenceChoice => {
    const chosen = existing(select.value);
    return chosen === undefined ? { kind: 'remove' } : { kind: 'existing', key: chosen };
  };
  return { ref: key, element: row(key, [select]), read };
}

function option(text: string, value: string): HTMLOptionElement {
  const element = create('option', { text });
  element.value = value;
  return element;
}
