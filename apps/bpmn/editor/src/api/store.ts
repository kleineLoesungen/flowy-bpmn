/**
 * Client for the Store API (`apps/bpmn/store/openapi.yaml`), reached through the
 * gateway under `/api/store` with the session cookie.
 */

import { ApiError, json as getJson, jsonBody, request as send } from './http';

const BASE = '/api/store';

export interface Process {
  id: string;
  name: string;
  createdAt: string;
  createdBy: string;
  latestVersion: number | null;
  draftUpdatedAt: string | null;
  draftUpdatedBy: string | null;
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
  listProcesses: () => json<Process[]>('/processes'),

  createProcess: (name: string) =>
    json<Process>('/processes', { method: 'POST', ...jsonBody({ name }) }),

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

  validate: (xml: string) => json<Validation>('/validate', { method: 'POST', ...xmlBody(xml) }),

  deploy: (processId: string) =>
    json<VersionSummary>(`/processes/${processId}/versions`, { method: 'POST' }),

  listVersions: (processId: string) =>
    json<VersionSummary[]>(`/processes/${processId}/versions`),

  getVersion: (processId: string, number: number) =>
    json<Version>(`/processes/${processId}/versions/${number}`),
};
