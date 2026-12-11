/**
 * Client for the Store API (`apps/bpmn/store/openapi.yaml`), reached through the
 * gateway under `/api/store` with the session cookie.
 */

import { ApiError, json as getJson, jsonBody, request as send } from './http';

const BASE = '/api/store';

export interface Process {
  id: string;
  name: string;
  /** Key of the owning role; `null` for processes from before roles (admins only). */
  ownerRole: string | null;
  /** Whether the caller may see the draft and change the process. */
  canEdit: boolean;
  archivedAt: string | null;
  createdAt: string;
  createdBy: string;
  latestVersion: number | null;
  draftUpdatedAt: string | null;
  draftUpdatedBy: string | null;
  /** Visible only to those involved (ADR 14). */
  locked: boolean;
  /** Role keys of the lanes: of the draft if the caller may edit, else of the latest version. */
  roles: string[];
  /** Catalog element keys of the tasks, from the same source as `roles`. */
  elements: string[];
}

/** An element of the shared catalog that tasks refer to (issue #18). */
/** What kind of value a field takes (ADR 15). */
export type FieldType = 'text' | 'long-text' | 'number' | 'amount' | 'date' | 'choice' | 'yes-no';

/** A field a task of the element asks for when it is completed. */
export interface Field {
  /** Name in the instance's data pool; elements with the same key share the value. */
  key: string;
  label: string;
  type: FieldType;
  required?: boolean;
  /** Only for `choice`. */
  options?: string[];
}

export interface Element {
  key: string;
  name: string;
  description: string;
  fields: Field[];
  /** May change the fields, like admins. */
  createdBy: string;
  /** Processes (not archived) that use it. */
  processCount: number;
}

export interface VersionSummary {
  number: number;
  createdAt: string;
  createdBy: string;
}

export interface Version extends VersionSummary {
  processId: string;
  xml: string;
}

export interface Problem {
  code: string;
  elementId?: string;
  message: string;
}

export interface Validation {
  valid: boolean;
  problems: Problem[];
}

/** Problems of a rejected deploy (`invalid_bpmn`), otherwise empty. */
export function problemsOf(error: unknown): Problem[] {
  return error instanceof ApiError && error.code === 'invalid_bpmn' && Array.isArray(error.details)
    ? (error.details as Problem[])
    : [];
}

const request = (path: string, init?: RequestInit) => send(`${BASE}${path}`, init);
const json = <T>(path: string, init?: RequestInit) => getJson<T>(`${BASE}${path}`, init);

const xmlBody = (xml: string): RequestInit => ({
  body: xml,
  headers: { 'Content-Type': 'application/xml' },
});

export const store = {
  listElements: () => json<Element[]>('/elements'),

  createElement: (element: { key: string; name: string; description: string; fields?: Field[] }) =>
    json<Element>('/elements', { method: 'POST', ...jsonBody(element) }),

  /** Name and description: admins only; fields: admins and whoever created it. */
  updateElement: (key: string, change: { name?: string; description?: string; fields?: Field[] }) =>
    json<Element>(`/elements/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody(change) }),

  listProcesses: () => json<Process[]>('/processes'),

  createProcess: (name: string, ownerRole: string, locked = false) =>
    json<Process>('/processes', { method: 'POST', ...jsonBody({ name, ownerRole, locked }) }),

  /** Renames a process, hands it over to another role, or locks or unlocks it (ADR 14). */
  updateProcess: (processId: string, change: { name?: string; ownerRole?: string; locked?: boolean }) =>
    json<Process>(`/processes/${processId}`, { method: 'PATCH', ...jsonBody(change) }),

  /** Deletes a process that was never deployed, archives a deployed one. */
  removeProcess: (processId: string) =>
    json<{ outcome: 'deleted' | 'archived' }>(`/processes/${processId}`, { method: 'DELETE' }),

  /** Returns the draft, or `null` if the process has none yet. */
  async getDraft(processId: string): Promise<string | null> {
    try {
      const response = await request(`/processes/${processId}/draft`);
      return await response.text();
    } catch (error) {
      if (error instanceof ApiError && error.code === 'draft_missing') {
        return null;
      }
      throw error;
    }
  },

  async saveDraft(processId: string, xml: string): Promise<void> {
    await request(`/processes/${processId}/draft`, { method: 'PUT', ...xmlBody(xml) });
  },

  /** `locked`: check as for a locked process, where nothing may be open to everyone. */
  validate: (xml: string, locked = false) =>
    json<Validation>(`/validate${locked ? '?locked=true' : ''}`, { method: 'POST', ...xmlBody(xml) }),

  deploy: (processId: string) =>
    json<VersionSummary>(`/processes/${processId}/versions`, { method: 'POST' }),

  listVersions: (processId: string) =>
    json<VersionSummary[]>(`/processes/${processId}/versions`),

  getVersion: (processId: string, number: number) =>
    json<Version>(`/processes/${processId}/versions/${number}`),
};
