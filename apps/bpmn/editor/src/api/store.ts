/**
 * Client for the Store API (`apps/bpmn/store/openapi.yaml`), reached through the
 * gateway under `/api/store` with the session cookie.
 */

const BASE = '/api/store';

export interface Me {
  userId: string;
  email: string | null;
  isAdmin: boolean;
}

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

/** An error answer of the API, or `network` if the server could not be reached. */
export class StoreError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly details: unknown = undefined,
  ) {
    super(message);
    this.name = 'StoreError';
  }

  /** Problems of a rejected deploy (`invalid_bpmn`), otherwise empty. */
  get problems(): Problem[] {
    return this.code === 'invalid_bpmn' && Array.isArray(this.details)
      ? (this.details as Problem[])
      : [];
  }
}

interface ErrorBody {
  error?: string;
  message?: string;
  details?: unknown;
}

async function request(path: string, init: RequestInit = {}): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(`${BASE}${path}`, { credentials: 'same-origin', ...init });
  } catch (reason) {
    throw new StoreError(0, 'network', String(reason));
  }
  if (response.status === 401) {
    // The session expired: reloading lets the gateway send the user to the login.
    window.location.reload();
  }
  if (!response.ok) {
    const body = (await response.json().catch(() => ({}))) as ErrorBody;
    throw new StoreError(
      response.status,
      body.error ?? 'unknown',
      body.message ?? response.statusText,
      body.details,
    );
  }
  return response;
}

async function json<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await request(path, init);
  return (await response.json()) as T;
}

const xmlBody = (xml: string): RequestInit => ({
  body: xml,
  headers: { 'Content-Type': 'application/xml' },
});

export const store = {
  me: () => json<Me>('/me'),

  listProcesses: () => json<Process[]>('/processes'),

  createProcess: (name: string) =>
    json<Process>('/processes', {
      method: 'POST',
      body: JSON.stringify({ name }),
      headers: { 'Content-Type': 'application/json' },
    }),

  /** Returns the draft, or `null` if the process has none yet. */
  async getDraft(processId: string): Promise<string | null> {
    try {
      const response = await request(`/processes/${processId}/draft`);
      return await response.text();
    } catch (error) {
      if (error instanceof StoreError && error.code === 'draft_missing') {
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
