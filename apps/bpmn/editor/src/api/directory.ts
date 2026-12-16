/**
 * Client for the directory API (`core/directory/openapi.yaml`): the caller,
 * roles and role assignments, supervisors and deputies, reached through the
 * gateway under `/api/directory`.
 */

import type { Language } from '../messages';
import { json, jsonBody, request } from './http';

const BASE = '/api/directory';

export interface Role {
  key: string;
  name: string;
  /** Only `everyone`, which every signed-in user has. */
  builtIn: boolean;
  memberCount: number | null;
  /** In the trash since then (issue #69): grants nothing, hidden from pickers. */
  deletedAt: string | null;
}

/** Someone who has signed in, as every user may see them. */
export interface Person {
  id: string;
  name: string | null;
  email: string | null;
}

/** A deputy of the caller for a period. */
export interface Deputy {
  id: string;
  person: Person;
  from: string;
  /** End of the period, exclusive. */
  until: string;
}

export interface Me {
  userId: string;
  email: string | null;
  name: string | null;
  isAdmin: boolean;
  /** All roles of the caller, `everyone` first. */
  roles: Role[];
  supervisor: Person | null;
  /** The language picked for flowy's texts (issue #78); `null` follows the browser. */
  language: Language | null;
}

export interface User {
  id: string;
  email: string | null;
  name: string | null;
  firstSeenAt: string;
  lastSeenAt: string;
  /** Assigned role keys, without `everyone`. */
  roles: string[];
  supervisorId: string | null;
}

/** Display name: name, else e-mail, else id. */
export function displayName(person: Person): string {
  return person.name ?? person.email ?? person.id;
}

export const directory = {
  me: () => json<Me>(`${BASE}/me`),

  /** Picks the language of flowy's texts; `null` follows the browser again (issue #78). */
  setLanguage: (language: Language | null) =>
    request(`${BASE}/me/language`, { method: 'PUT', ...jsonBody({ language }) }).then(() => undefined),

  listRoles: () => json<Role[]>(`${BASE}/roles`),

  createRole: (key: string, name: string) =>
    json<Role>(`${BASE}/roles`, { method: 'POST', ...jsonBody({ key, name }) }),

  /** Admins; only roles no flow uses (`role_in_use` lists them in `details.usedBy`). */
  deleteRole: (key: string) =>
    request(`${BASE}/roles/${encodeURIComponent(key)}`, { method: 'DELETE' }).then(() => undefined),

  restoreRole: (key: string) =>
    json<Role>(`${BASE}/roles/${encodeURIComponent(key)}/restore`, { method: 'POST' }),

  renameRole: (key: string, name: string) =>
    json<Role>(`${BASE}/roles/${encodeURIComponent(key)}`, { method: 'PATCH', ...jsonBody({ name }) }),

  listUsers: () => json<User[]>(`${BASE}/users`),

  setUserRoles: (userId: string, roles: string[]) =>
    json<User>(`${BASE}/users/${encodeURIComponent(userId)}/roles`, {
      method: 'PUT',
      ...jsonBody({ roles }),
    }),

  setSupervisor: (userId: string, supervisorId: string | null) =>
    json<User>(`${BASE}/users/${encodeURIComponent(userId)}/supervisor`, {
      method: 'PUT',
      ...jsonBody({ supervisorId }),
    }),

  /** `role`: only its members, e.g. to assign a task (issue #80). */
  listPeople: (role?: string) =>
    json<Person[]>(`${BASE}/people${role === undefined ? '' : `?${new URLSearchParams({ role }).toString()}`}`),

  listDeputies: () => json<Deputy[]>(`${BASE}/me/deputies`),

  addDeputy: (deputyId: string, from: Date, until: Date) =>
    json<Deputy>(`${BASE}/me/deputies`, {
      method: 'POST',
      ...jsonBody({ deputyId, from: from.toISOString(), until: until.toISOString() }),
    }),

  removeDeputy: async (id: string): Promise<void> => {
    await request(`${BASE}/me/deputies/${encodeURIComponent(id)}`, { method: 'DELETE' });
  },
};
