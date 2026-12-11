/**
 * Client for the notify API (`core/notify/openapi.yaml`): the caller's
 * notification settings and devices, reached through the gateway under
 * `/api/notify`.
 */

import { json, jsonBody, request } from './http';

const BASE = '/api/notify';

export interface NotifySettings {
  push: boolean;
  mail: 'off' | 'digest';
  pushAvailable: boolean;
  mailAvailable: boolean;
  /** `applicationServerKey` for `PushManager.subscribe`, base64url. */
  vapidPublicKey: string | null;
  email: string | null;
  devices: number;
  digestMinutes: number;
}

export const notify = {
  settings: () => json<NotifySettings>(`${BASE}/settings`),

  saveSettings: (push: boolean, mail: NotifySettings['mail']) =>
    json<NotifySettings>(`${BASE}/settings`, { method: 'PUT', ...jsonBody({ push, mail }) }),

  /** Stores the browser's subscription (`PushSubscription.toJSON()`). */
  addDevice: (subscription: PushSubscriptionJSON) =>
    request(`${BASE}/subscriptions`, { method: 'POST', ...jsonBody(subscription) }),

  removeDevice: (endpoint: string) =>
    request(`${BASE}/subscriptions`, { method: 'DELETE', ...jsonBody({ endpoint }) }),

  sendTest: () => request(`${BASE}/test`, { method: 'POST' }),
};
