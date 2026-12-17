/**
 * Client for the exporter (`apps/bpmn/exporter/openapi.yaml`): where flows
 * are exported to as documentation, under `/api/exporter` (ADR 25). Admins only.
 */

import type { Language } from '../messages';
import { json, jsonBody, request } from './http';

const BASE = '/api/exporter';

export interface NotionSettings {
  /** Key of the credential in the Store's catalog that holds the Notion token. */
  credentialKey: string;
  /** Link or id of the Notion page; the exporter keeps the id. */
  parentPage: string;
  /** What flowy writes there is in this language; German if not given (issue #78). */
  language?: Language;
  /** Title of the database; flowy's own if not given. Changing it renames the database (issue #156). */
  databaseName?: string;
}

export interface ExportTarget {
  id: string;
  kind: 'notion';
  name: string;
  enabled: boolean;
  settings: NotionSettings;
  createdAt: string;
  lastRunAt: string | null;
  /** Why the last round could not export at all. */
  lastError: string | null;
  /** "Alles neu" is waiting for the next round. */
  refresh: boolean;
  exported: number;
  failed: number;
}

export interface FlowExport {
  processId: string;
  shown: 'full' | 'name' | null;
  exportedAt: string | null;
  error: string | null;
}

export interface MissingDiagram {
  processId: string;
  name: string;
  version: number;
}

const target = (id: string) => `${BASE}/targets/${encodeURIComponent(id)}`;

export const exporter = {
  list: () => json<ExportTarget[]>(`${BASE}/targets`),

  create: (name: string, settings: NotionSettings) =>
    json<ExportTarget>(`${BASE}/targets`, { method: 'POST', ...jsonBody({ kind: 'notion', name, settings }) }),

  update: (id: string, change: { name?: string; enabled?: boolean; settings?: NotionSettings }) =>
    json<ExportTarget>(target(id), { method: 'PATCH', ...jsonBody(change) }),

  remove: (id: string) => request(target(id), { method: 'DELETE' }).then(() => undefined),

  /** "Alles neu exportieren": every flow is written again, at once. */
  refresh: (id: string) => json<ExportTarget>(`${target(id)}/refresh`, { method: 'POST' }),

  flows: (id: string) => json<FlowExport[]>(`${target(id)}/flows`),

  missingDiagrams: () => json<MissingDiagram[]>(`${BASE}/missing-diagrams`),
};
