/**
 * Opening a .bpmn file as a new flow (issue #94, ADR 21): what the file names
 * that this installation does not know, what the editor suggests for it and
 * what is created before the flow. Kept apart from the DOM, so it is tested
 * without a browser; `bpmn-file.ts` reads and rewrites the file.
 */
import type { Role } from '../../api/directory';
import type { DataField, FieldType } from '../../api/store';
import { keyFromName } from '../../keys';
import { fieldKeyFromLabel } from '../data/new-data-field';

/** A role the file names: a resource of a lane, or a lane's name. */
export interface FoundRole {
  /**
   * How the file refers to it: the role key of a flowy file, else `role:<name>`,
   * so files of one import that name the same role share one decision.
   */
  ref: string;
  /** Set when the file is from flowy: `Role_<key>` or `flowy:role`. */
  key?: string;
  name: string;
}

/** A data field the file's tasks enter or show. */
export interface FoundField {
  /** The field key of a flowy file, else `field:<label>`. */
  ref: string;
  /** Set when the file is from flowy: `Field_<key>` or `flowy:data`. */
  key?: string;
  label: string;
  type: FieldType;
}

/** What the file holds, as `bpmn-file.ts` reads it. */
export interface FileFindings {
  /** The name of the process or its pool; empty if it has none. */
  name: string;
  /** The process id; in a file of flowy the flow's key, which other files call it by. */
  processId: string;
  processes: number;
  roles: FoundRole[];
  fields: FoundField[];
  /** Keys of catalog elements (`flowy:element`). */
  elements: string[];
  /** Keys or ids of called flows (`calledElement`, `flowy:process`). */
  calls: string[];
  /** Keys of credentials webhooks use; the file never holds their values (ADR 18). */
  credentials: string[];
  /** Names (or ids) of sequence flows with a condition. */
  conditions: string[];
  /** BPMN types flowy cannot run, each once, e.g. `timerEventDefinition`. */
  unsupported: string[];
}

export type RoleChoice =
  | { kind: 'existing'; key: string }
  | { kind: 'create'; key: string; name: string }
  /** The lane has no role: everyone may start, its tasks belong to whoever starts (ADR 12). */
  | { kind: 'none' }
  /** Not chosen yet. */
  | { kind: 'open' };

export type FieldChoice = { kind: 'existing'; key: string } | { kind: 'create'; field: DataField };

/** An element or called flow: one of this installation, or removed. */
export type ReferenceChoice = { kind: 'existing'; key: string } | { kind: 'remove' };

/**
 * A credential: one of this installation, or the key as it is, for admins to
 * create under that key before deploying (the Store refuses it until then).
 */
export type CredentialChoice = { kind: 'existing'; key: string } | { kind: 'keep' };

/** What the person decided for everything the installation does not know. */
export interface ImportDecisions {
  roles: Map<string, RoleChoice>;
  fields: Map<string, FieldChoice>;
  elements: Map<string, ReferenceChoice>;
  calls: Map<string, ReferenceChoice>;
  credentials: Map<string, CredentialChoice>;
}

/** What the installation knows, to tell known from unknown. */
export interface Catalogs {
  roles: readonly Role[];
  fields: readonly DataField[];
  elements: readonly { key: string; name: string }[];
  /** Keys of flows that may be called. */
  flows: readonly { key: string; name: string }[];
  credentials: readonly { key: string; name: string }[];
}

const same = (a: string, b: string): boolean => a.trim().toLocaleLowerCase() === b.trim().toLocaleLowerCase();

/** The flow's name: the process's, else the file's without its extension. */
export function flowName(findings: FileFindings, fileName: string): string {
  const fromFile = fileName.replace(/\.(bpmn|xml)$/iu, '').trim();
  return (findings.name.trim() || fromFile).slice(0, 200);
}

/** The field type of an XML Schema type, unless `flowy:type` says more (ADR 16). */
export function fieldType(structureRef: string | null, flowyType: string | null): FieldType {
  const types: FieldType[] = ['text', 'long-text', 'number', 'amount', 'date', 'choice', 'yes-no'];
  const flowy = types.find((type) => type === flowyType);
  if (flowy) {
    return flowy;
  }
  const local = (structureRef ?? '').slice((structureRef ?? '').lastIndexOf(':') + 1).toLowerCase();
  if (['decimal', 'integer', 'int', 'long', 'double', 'float'].includes(local)) {
    return 'number';
  }
  if (['date', 'datetime'].includes(local)) {
    return 'date';
  }
  return local === 'boolean' ? 'yes-no' : 'text';
}

/** Roles the installation does not know; known keys go in unchanged. */
export function unknownRoles(findings: FileFindings, catalogs: Catalogs): FoundRole[] {
  const known = (role: FoundRole) =>
    role.key !== undefined && catalogs.roles.some((candidate) => candidate.key === role.key && !candidate.deletedAt);
  return findings.roles.filter((role) => !known(role));
}

/** Data fields the installation does not know by key. */
export function unknownFields(findings: FileFindings, catalogs: Catalogs): FoundField[] {
  return findings.fields.filter((field) => !catalogs.fields.some((known) => known.key === (field.key ?? field.ref)));
}

/** Catalog elements the installation does not have. */
export function unknownElements(findings: FileFindings, catalogs: Catalogs): string[] {
  return findings.elements.filter((key) => !catalogs.elements.some((element) => element.key === key));
}

/** Called flows the installation does not have, or that cannot be called. */
export function unknownCalls(findings: FileFindings, catalogs: Catalogs): string[] {
  return findings.calls.filter((key) => !catalogs.flows.some((flow) => flow.key === key));
}

/** Credentials the installation does not have by key. */
export function unknownCredentials(findings: FileFindings, catalogs: Catalogs): string[] {
  return findings.credentials.filter((key) => !catalogs.credentials.some((credential) => credential.key === key));
}

/**
 * What several files of one import name together (issue #159), each once;
 * flows of the import that call each other count as known.
 */
export function combine(files: readonly FileFindings[]): FileFindings {
  const union = <T>(values: T[], key: (value: T) => string): T[] => [
    ...new Map(values.map((value) => [key(value), value])).values(),
  ];
  const own = new Set(files.flatMap((file) => [file.processId, keyFromName(file.name)]).filter((key) => key !== ''));
  const all = <K extends 'elements' | 'calls' | 'credentials' | 'unsupported' | 'conditions'>(name: K) =>
    union(
      files.flatMap((file) => file[name]),
      (value) => value,
    );
  return {
    name: '',
    processId: '',
    processes: files.reduce((sum, file) => sum + file.processes, 0),
    roles: union(
      files.flatMap((file) => file.roles),
      (role) => role.ref,
    ),
    fields: union(
      files.flatMap((file) => file.fields),
      (field) => field.ref,
    ),
    elements: all('elements'),
    calls: all('calls').filter((key) => !own.has(key)),
    credentials: all('credentials'),
    conditions: all('conditions'),
    unsupported: all('unsupported'),
  };
}

/**
 * What the editor suggests for a role: one of the same name or key; else to
 * create it, which only admins may; else the person picks.
 */
export function suggestRole(role: FoundRole, catalogs: Catalogs, mayCreate: boolean): RoleChoice {
  const usable = catalogs.roles.filter((candidate) => !candidate.builtIn && !candidate.deletedAt);
  const key = role.key ?? keyFromName(role.name);
  const match = usable.find((candidate) => candidate.key === key || same(candidate.name, role.name));
  if (match) {
    return { kind: 'existing', key: match.key };
  }
  if (mayCreate && key !== '') {
    return { kind: 'create', key, name: role.name.trim() || key };
  }
  return { kind: 'open' };
}

/** A field of the same label if there is one, else a new field like the file's. */
export function suggestField(field: FoundField, catalogs: Catalogs): FieldChoice {
  const match = catalogs.fields.find((known) => same(known.label, field.label));
  if (match) {
    return { kind: 'existing', key: match.key };
  }
  const label = field.label.trim() || field.key || field.ref;
  const key = field.key ?? fieldKeyFromLabel(label);
  const taken = (candidate: string) => catalogs.fields.some((known) => known.key === candidate);
  let unique = key;
  for (let number = 2; taken(unique); number += 1) {
    unique = `${key.slice(0, 37)}-${String(number)}`;
  }
  const options = field.type === 'choice' ? { options: [] } : {};
  return { kind: 'create', field: { key: unique, label: label.slice(0, 200), type: field.type, ...options } };
}

/** A credential of the same name, else the key as it is. */
export function suggestCredential(key: string, catalogs: Catalogs): CredentialChoice {
  const match = catalogs.credentials.find((credential) => same(credential.name, key) || same(credential.key, key));
  return match ? { kind: 'existing', key: match.key } : { kind: 'keep' };
}

/** An element or called flow of the same key or name, else removed. */
export function suggestReference(key: string, known: readonly { key: string; name: string }[]): ReferenceChoice {
  const match = known.find((candidate) => candidate.key === key || same(candidate.name, key));
  return match ? { kind: 'existing', key: match.key } : { kind: 'remove' };
}

/** The suggestions for everything the installation does not know. */
export function suggest(findings: FileFindings, catalogs: Catalogs, mayCreateRoles: boolean): ImportDecisions {
  return {
    roles: new Map(unknownRoles(findings, catalogs).map((role) => [role.ref, suggestRole(role, catalogs, mayCreateRoles)])),
    fields: new Map(unknownFields(findings, catalogs).map((field) => [field.ref, suggestField(field, catalogs)])),
    elements: new Map(unknownElements(findings, catalogs).map((key) => [key, suggestReference(key, catalogs.elements)])),
    calls: new Map(unknownCalls(findings, catalogs).map((key) => [key, suggestReference(key, catalogs.flows)])),
    credentials: new Map(unknownCredentials(findings, catalogs).map((key) => [key, suggestCredential(key, catalogs)])),
  };
}

/** Roles to create before the flow, each once. */
export function rolesToCreate(decisions: ImportDecisions): { key: string; name: string }[] {
  const roles = new Map<string, string>();
  for (const choice of decisions.roles.values()) {
    if (choice.kind === 'create') {
      roles.set(choice.key, choice.name);
    }
  }
  return [...roles].map(([key, name]) => ({ key, name }));
}

/** Data fields to create before the flow, each once. */
export function fieldsToCreate(decisions: ImportDecisions): DataField[] {
  const fields = new Map<string, DataField>();
  for (const choice of decisions.fields.values()) {
    if (choice.kind === 'create') {
      fields.set(choice.field.key, choice.field);
    }
  }
  return [...fields.values()];
}

/** Whether every role is decided; the import waits until then. */
export function isDecided(decisions: ImportDecisions): boolean {
  return [...decisions.roles.values()].every((choice) => choice.kind !== 'open');
}

/** The role key a lane gets: `undefined` for none. */
export function roleKeyOf(choice: RoleChoice | undefined, known?: string): string | undefined {
  if (!choice) {
    return known;
  }
  return choice.kind === 'existing' || choice.kind === 'create' ? choice.key : undefined;
}

/** The key a field gets in the flow. */
export function fieldKeyOf(choice: FieldChoice | undefined, field: FoundField): string {
  if (!choice) {
    return field.key ?? field.ref;
  }
  return choice.kind === 'existing' ? choice.key : choice.field.key;
}
