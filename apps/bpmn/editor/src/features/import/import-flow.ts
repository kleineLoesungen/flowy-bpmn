/**
 * Imports a .bpmn file as a new flow (issue #94): creates the roles and data
 * fields the person asked for, then the flow, whose key the Store forms from
 * its name, and saves the rewritten file as its draft. The draft is checked
 * strictly only when it is deployed.
 */
import { directory } from '../../api/directory';
import { type DataField, type Process, store } from '../../api/store';
import type { FieldInfo } from '../diagram/standard-form';
import { rewriteForImport } from './bpmn-file';
import type { ImportRequest } from './import-form';
import { fieldsToCreate, rolesToCreate } from './import-plan';

export async function importFlow(request: ImportRequest, known: readonly DataField[]): Promise<Process> {
  for (const role of rolesToCreate(request.decisions)) {
    await directory.createRole(role.key, role.name);
  }
  const created: DataField[] = [];
  for (const field of fieldsToCreate(request.decisions)) {
    created.push(await store.createDataField(field));
  }
  const fields = new Map<string, FieldInfo>(
    [...known, ...created].map((field) => [field.key, { label: field.label, type: field.type, options: field.options }]),
  );
  const xml = rewriteForImport(request.xml, request.decisions, fields);
  const process = await store.createProcess(request.name, request.ownerRole);
  await store.saveDraft(process.id, xml);
  return process;
}
