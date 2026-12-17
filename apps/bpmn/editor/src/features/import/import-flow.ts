/**
 * Imports .bpmn files as new flows (issues #94, #159): creates the roles and
 * data fields the person asked for once, then each flow, whose key the Store
 * forms from its name, with the rewritten file as its draft. Drafts are
 * checked strictly only when they are deployed.
 */
import { directory } from '../../api/directory';
import { type DataField, type Process, store } from '../../api/store';
import type { FieldInfo } from '../diagram/standard-form';
import { rewriteForImport } from './bpmn-file';
import type { ImportRequest } from './import-form';
import { fieldsToCreate, rolesToCreate } from './import-plan';

/** How an import went: the flows made, and the files that failed with why. */
export interface ImportOutcome {
  imported: Process[];
  failed: { fileName: string; error: unknown }[];
}

export async function importFlows(request: ImportRequest, known: readonly DataField[]): Promise<ImportOutcome> {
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
  const outcome: ImportOutcome = { imported: [], failed: [] };
  // One file that fails leaves the others; the person sees which.
  for (const file of request.files) {
    try {
      const xml = rewriteForImport(file.xml, request.decisions, fields);
      const process = await store.createProcess(file.name, request.ownerRole);
      await store.saveDraft(process.id, xml);
      outcome.imported.push(process);
    } catch (error) {
      console.warn('Importing a file failed', file.fileName, error);
      outcome.failed.push({ fileName: file.fileName, error });
    }
  }
  return outcome;
}
