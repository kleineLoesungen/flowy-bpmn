/**
 * Client for the Store API (`apps/bpmn/store/openapi.yaml`), reached through the
 * gateway under `/api/store` with the session cookie.
 */

import { ApiError, json as getJson, jsonBody, request as send } from './http';

const BASE = '/api/store';

export interface Process {
  id: string;
  /** Formed from the first name, never changed; call tasks name the flow by it (issue #98). */
  key: string;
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
  /** Who sees it (ADR 14, issue #73). */
  visibility: Visibility;
  /** Only the title is shown: a locked flow the caller does not take part in. */
  titleOnly: boolean;
  /** Keys of the data fields its latest version uses; call tasks hand over only these (issue #84). */
  dataFields: string[];
  /** How long its latest version takes at most in working days (ADR 22); missing while no task has a duration. */
  throughput?: { days: number; without: number };
  /** A few sentences about the flow, empty if none (issue #83). */
  description: string;
  /** Role keys of the lanes: of the draft if the caller may edit, else of the latest version. */
  roles: string[];
  /** Catalog element keys of the tasks, from the same source as `roles`. */
  elements: string[];
  /** Role whose members may start the latest version, `everyone` for anyone (issue #143); missing without a version. */
  startRole?: string;
  /** Only documented: nobody starts it and no flow calls it (issue #153). */
  documentationOnly: boolean;
  /** Keys of its tags (issue #60). */
  tags: string[];
}

/** When a working day starts and ends, Monday to Friday, and how long it is (issue #151). */
export interface WorkingHours {
  start: string;
  end: string;
  dayMinutes: number;
}

/** An average in working days and how many cases or passes it comes from (issue #145). */
export interface Average {
  days: number;
  /** The same in working hours (issue #152). */
  hours: number;
  count: number;
}

/** How long a flow's completed cases and each of its tasks really took, tasks by element id. */
export interface RunTimes {
  instances?: Average;
  tasks: Record<string, Average>;
}

/** An element of the shared catalog that tasks refer to (issue #18). */
/** What kind of value a field takes (ADR 15). */
/** Who sees a flow (ADR 14, issue #73): all, all the title, only those involved. */
export type Visibility = 'public' | 'locked' | 'secret';

/** A call task whose flow can no longer be called; only admins learn about it (issue #73). */
export interface Conflict {
  processId: string;
  processName: string;
  taskId: string;
  taskName: string | null;
  /** `null` if no flow has the key or id the call task names. */
  calledId: string | null;
  /** Key (or, from before issue #98, id) of the flow as the call task names it. */
  called: string;
  calledName: string | null;
  reason: 'secret' | 'archived' | 'documentation' | 'missing';
}

export type FieldType = 'text' | 'long-text' | 'number' | 'amount' | 'date' | 'choice' | 'yes-no';

/** A data field of the catalog (ADR 16): tasks enter or show it, templates use its key. */
export interface DataField {
  /** Stable: values, templates and `flowy:data` refer to it. */
  key: string;
  label: string;
  /** Never changes. */
  type: FieldType;
  /** Only for `choice`. */
  options?: string[];
}

export interface DataFieldEntry extends DataField {
  /** In the trash since then; hidden from pickers (issue #66). */
  deletedAt: string | null;
  /** May change label and options, like admins. */
  createdBy: string;
  /** Processes (not archived) whose draft or latest version uses the field. */
  processCount: number;
}

/** A tag of the catalog (issue #60). */
export interface Tag {
  key: string;
  name: string;
  /** In the trash since then; hidden from pickers (issue #66). */
  deletedAt: string | null;
  processCount: number;
}

export interface Element {
  key: string;
  name: string;
  description: string;
  /** Processes (not archived) that use it. */
  processCount: number;
  /** In the trash since then; hidden from pickers (issue #66). */
  deletedAt: string | null;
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
  /** Never block a deploy: deleted elements or data fields still in use (issue #66). */
  hints: Problem[];
}

/** A secret for webhooks (ADR 18); its value is never shown again. */
export interface Credential {
  key: string;
  name: string;
  updatedAt: string;
}

/** A catalog whose entries go to the trash (issue #66). */
export type Catalog = 'elements' | 'data-fields' | 'tags';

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

  createElement: (element: { key: string; name: string; description: string }) =>
    json<Element>('/elements', { method: 'POST', ...jsonBody(element) }),

  /** Admins only. */
  updateElement: (key: string, change: { name?: string; description?: string }) =>
    json<Element>(`/elements/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody(change) }),

  listDataFields: () => json<DataFieldEntry[]>('/data-fields'),

  createDataField: (field: DataField) => json<DataFieldEntry>('/data-fields', { method: 'POST', ...jsonBody(field) }),

  /** Label and options; admins and whoever created the field. */
  updateDataField: (key: string, change: { label?: string; options?: string[] }) =>
    json<DataFieldEntry>(`/data-fields/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody(change) }),

  listTags: () => json<Tag[]>('/tags'),

  renameTag: (key: string, name: string) =>
    json<Tag>(`/tags/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody({ name }) }),

  /** Admins: to the trash, restorable for a week (issue #66). */
  deleteEntry: (catalog: Catalog, key: string) =>
    request(`/${catalog}/${encodeURIComponent(key)}`, { method: 'DELETE' }).then(() => undefined),

  restoreEntry: (catalog: Catalog, key: string) =>
    request(`/${catalog}/${encodeURIComponent(key)}/restore`, { method: 'POST' }).then(() => undefined),

  createTag: (tag: { key: string; name: string }) => json<Tag>('/tags', { method: 'POST', ...jsonBody(tag) }),

  /** Everyone sees which exist; only admins change them. */
  listCredentials: () => json<Credential[]>('/credentials'),

  createCredential: (credential: { key: string; name: string; value: string }) =>
    json<Credential>('/credentials', { method: 'POST', ...jsonBody(credential) }),

  updateCredential: (key: string, change: { name?: string; value?: string }) =>
    json<Credential>(`/credentials/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody(change) }),

  /** At once, not via the trash. */
  deleteCredential: (key: string) =>
    request(`/credentials/${encodeURIComponent(key)}`, { method: 'DELETE' }).then(() => undefined),

  /** With `callable`, also locked flows the caller sees only the title of, for calling them (issue #105). */
  listProcesses: (options: { callable?: boolean } = {}) =>
    json<Process[]>(options.callable ? '/processes?callable=true' : '/processes'),

  /** Call tasks that go nowhere (admins, issue #73). */
  listConflicts: () => json<Conflict[]>('/conflicts'),
  createProcess: (name: string, ownerRole: string, visibility: Visibility = 'public') =>
    json<Process>('/processes', { method: 'POST', ...jsonBody({ name, ownerRole, visibility }) }),

  /** Renames a process, hands it over to another role, or locks or unlocks it (ADR 14). */
  updateProcess: (
    processId: string,
    change: {
      name?: string;
      description?: string;
      ownerRole?: string;
      visibility?: Visibility;
      tags?: string[];
      documentationOnly?: boolean;
    },
  ) =>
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

  /** Throws the draft away: it becomes the latest version again (issue #83). */
  async discardDraft(processId: string): Promise<void> {
    await request(`/processes/${processId}/draft`, { method: 'DELETE' });
  },

  /** `visibility`: unless public, nothing may be open to everyone. */
  /** `process`: the flow the draft belongs to; its call tasks must not start it (ADR 19). */
  validate: (xml: string, visibility: Visibility = 'public', process?: string) => {
    const query = new URLSearchParams();
    if (visibility !== 'public') {
      query.set('visibility', visibility);
    }
    if (process !== undefined) {
      query.set('process', process);
    }
    const suffix = query.size > 0 ? `?${query.toString()}` : '';
    return json<Validation>(`/validate${suffix}`, { method: 'POST', ...xmlBody(xml) });
  },

  deploy: (processId: string) =>
    json<VersionSummary>(`/processes/${processId}/versions`, { method: 'POST' }),

  /** Keeps the drawing of a version for exports (ADR 25). */
  async saveDiagram(processId: string, number: number, svg: string): Promise<void> {
    await request(`/processes/${processId}/versions/${number}/diagram`, {
      method: 'PUT',
      body: svg,
      headers: { 'Content-Type': 'image/svg+xml' },
    });
  },

  listVersions: (processId: string) =>
    json<VersionSummary[]>(`/processes/${processId}/versions`),

  getVersion: (processId: string, number: number) =>
    json<Version>(`/processes/${processId}/versions/${number}`),

  /** The organisation's working hours (issue #151); everyone reads them, admins set them. */
  getWorkingHours: () => json<WorkingHours>('/settings/working-hours'),
  setWorkingHours: (hours: { start: string; end: string }) =>
    json<WorkingHours>('/settings/working-hours', { method: 'PUT', ...jsonBody(hours) }),

  /** Averages over all versions (issue #145); only for those who see the flow in full. */
  getRunTimes: (processId: string) => json<RunTimes>(`/processes/${processId}/run-times`),
};
