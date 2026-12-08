/**
 * Client for the directory API (`core/directory/openapi.yaml`): the caller,
 * roles and role assignments, reached through the gateway under `/api/directory`.
 */

import { json, jsonBody } from './http';

const BASE = '/api/directory';

export interface Role {
  key: string;
  name: string;
  /** Only `everyone`, which every signed-in user has. */
  builtIn: boolean;
  memberCount: number | null;
}

export interface Me {
  userId: string;
  email: string | null;
  name: string | null;
  isAdmin: boolean;
  /** All roles of the caller, `everyone` first. */
  roles: Role[];
}

export interface User {
  id: string;
  email: string | null;
  name: string | null;
  firstSeenAt: string;
  lastSeenAt: string;
  /** Assigned role keys, without `everyone`. */
  roles: string[];
}

export const directory = {
  me: () => json<Me>(`${BASE}/me`),

  listRoles: () => json<Role[]>(`${BASE}/roles`),

  createRole: (key: string, name: string) =>
    json<Role>(`${BASE}/roles`, { method: 'POST', ...jsonBody({ key, name }) }),

  renameRole: (key: string, name: string) =>
    json<Role>(`${BASE}/roles/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody({ name }) }),

  listUsers: () => json<User[]>(`${BASE}/users`),

  setUserRoles: (userId: string, roles: string[]) =>
    json<User>(`${BASE}/users/${encodeURIComponent(userId)}/roles`, {
      method: 'PUT',
      ...jsonBody({ roles }),
    }),
};
