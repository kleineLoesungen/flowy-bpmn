/**
 * Client for the key service (`core/keys/openapi.yaml`): the caller's API
 * keys, reached through the gateway under `/api/keys` (ADR 24).
 */

import { json, jsonBody, request } from './http';

const BASE = '/api/keys';

/** What a key may do; `read` is always one of them. */
export type KeyScope = 'read' | 'work' | 'model' | 'admin';

export interface ApiKey {
  id: string;
  name: string;
  /** The start of the key, for recognising it. */
  prefix: string;
  scopes: KeyScope[];
  owner: { id: string; name: string | null };
  createdAt: string;
  /** Last day the key is valid (`YYYY-MM-DD`); `null` for no expiry. */
  expiresOn: string | null;
  lastUsedAt: string | null;
}

export interface NewApiKey {
  name: string;
  scopes: KeyScope[];
  expiresOn: string | null;
}

export const keys = {
  /** Own keys; admins with `all` everyone's. */
  list: (all = false) => json<ApiKey[]>(all ? `${BASE}?all=true` : BASE),

  /** Creates a key; `secret` is the key itself and is shown only now. */
  create: (key: NewApiKey) =>
    json<{ key: ApiKey; secret: string }>(BASE, { method: 'POST', ...jsonBody(key) }),

  rename: (id: string, name: string) =>
    json<ApiKey>(`${BASE}/${encodeURIComponent(id)}`, { method: 'PATCH', ...jsonBody({ name }) }),

  revoke: (id: string) => request(`${BASE}/${encodeURIComponent(id)}`, { method: 'DELETE' }),
};
