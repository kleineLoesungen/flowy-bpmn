/**
 * Client for the Engine API (`apps/bpmn/engine/openapi.yaml`), reached through
 * the gateway under `/api/engine`: start instances, list and complete tasks.
 */

import type { Language } from '../messages';
import type { DataField } from './store';
import { json, jsonBody, request } from './http';

const BASE = '/api/engine';

/** Exclusive gateway id → id of the chosen sequence flow. */
/** A text the server wrote in every language flowy speaks (issue #78). */
export type Wordings = Record<Language, string>;

export type Choices = Record<string, string>;

export interface PersonRef {
  id: string;
  name: string | null;
}

export interface ProcessRef {
  id: string;
  name: string;
  version: number;
}

/** A choice to make when completing a task. */
export interface Decision {
  gateway: string;
  name: string | null;
  options: { flow: string; name: string | null }[];
}

/** An open task the caller may complete. */
export interface Task {
  id: string;
  instanceId: string;
  name: string;
  element: string | null;
  /** Members of this role may complete it … */
  role: string | null;
  /** … or this person and their deputies (ADR 10). */
  assignee: string | null;
  /** The member of the role who takes care of it; the others may still complete it (issue #80). */
  assignedTo: string | null;
  /** Set when the caller completes it as deputy of the assignee. */
  onBehalfOf: string | null;
  /** The day it is due, `YYYY-MM-DD` (ADR 22); missing without a duration. */
  dueOn?: string;
  openedAt: string;
  process: ProcessRef;
  startedBy: PersonRef;
  startedAt: string;
  decisions: Decision[];
  /** The data fields the task enters or shows, as deployed with the version (ADR 16). */
  fields: TaskField[];
  /** The instance's data pool by field key, to fill in the form (ADR 15). */
  values: Record<string, unknown>;
  /** Call tasks (ADR 19): the flow to start instead of a form. */
  /** `processId` is `null` if no flow has the key the call task names (issue #98). */
  call?: { processId: string | null; processName: string | null };
}

/** A data field as a task uses it. */
export interface TaskField extends DataField {
  use: 'enter' | 'show';
  required: boolean;
  /** Fixed in this flow and already entered: shown, not changed. */
  fixed: boolean;
}

/** A value of an instance's data pool. */
export interface InstanceValue {
  key: string;
  /** As when it was written. */
  label: string;
  type: string;
  value: unknown;
  /** `null` for values handed over when a call task started the instance (ADR 19). */
  taskId: string | null;
  changedBy: string;
  changedAt: string;
}

/** A change of the data pool, kept in the `task_completed` event. */
export interface ValueChange {
  key: string;
  label: string;
  type: string;
  value: unknown;
  previous: unknown;
}

export interface TaskSummary {
  id: string;
  name: string;
  role: string | null;
  assignee: string | null;
  /** The member of the role who takes care of it (issue #80). */
  assignedTo?: string;
  openedAt: string;
  completedAt: string | null;
  completedBy: string | null;
  comment: string | null;
  /** Automatic tasks (ADR 18) and call tasks (ADR 19); completed by `flowy`. */
  action?: AutomationAction | 'call';
  /** Call tasks: the instance started, which the task waits for. */
  childId?: string;
  /** The day it is due, `YYYY-MM-DD` (ADR 22); missing without a duration. */
  dueOn?: string;
  /** Open automatic tasks: attempts so far and the last error. */
  attempts?: number;
  lastError?: string;
  /** The same in every language (issue #78). */
  lastErrors?: Wordings;
}

export type AutomationAction = 'webhook' | 'mail' | 'document';

/** Who completes automatic tasks in the history. */
export const AUTOMATION_ACTOR = 'flowy';

/** A document written by a document task (ADR 18), without its content. */
export interface InstanceDocument {
  id: string;
  nodeId: string;
  name: string;
  mediaType: string;
  size: number;
  createdAt: string;
  /** Copied from that instance when a call task started this one (ADR 19). */
  fromInstanceId?: string;
}

/** What an automatic task did, in its `task_completed` event. */
export interface AutomationResult {
  action: AutomationAction | 'call';
  ok: boolean;
  attempts: number;
  /** Why it did not work, in German. */
  error?: string;
  /** The same in every language (issue #78); missing in entries from before. */
  errors?: Wordings;
  /** Call task (ADR 19): the instance it started. */
  child?: string;
  /** Webhook: HTTP status of the answer. */
  status?: number;
  /** Webhook: keys of the answer that fit no data field of the task. */
  ignored?: string[];
  /** Mail. */
  recipients?: number;
  attachments?: number;
  missingAttachments?: string[];
  /** Document. */
  document?: string;
  documentId?: string;
}

/** A task that may come to the caller later (issue #29). */
export interface UpcomingTask {
  instanceId: string;
  nodeId: string;
  name: string;
  role: string | null;
  /** For the caller as supervisor of the person who started. */
  asSupervisor: boolean;
  /** For the caller as the person who started (lane of "everyone"). */
  asCreator: boolean;
  /** Set when the task comes only if this path is chosen. */
  condition: { gateway: string; decision: string | null; path: string | null } | null;
  process: ProcessRef;
  startedBy: PersonRef;
  startedAt: string;
  /** The tasks the instance waits for now. */
  waitingFor: string[];
}

export type Scope = 'mine' | 'involved' | 'visible';

export interface InstanceQuery {
  scope: Scope;
  status: 'running' | 'completed' | 'all';
  processId?: string;
  version?: number;
  q?: string;
  limit?: number;
  offset?: number;
}

export interface VersionCount {
  version: number;
  running: number;
  completed: number;
}

export interface Instance {
  id: string;
  /** Chosen, or "<flow> - <creator> <date>" (issue #83). */
  name: string;
  process: ProcessRef;
  startedBy: PersonRef;
  startedAt: string;
  /** When it ended: completed, withdrawn or cancelled. */
  completedAt: string | null;
  status: InstanceStatus;
  /** Detail view only: whether the caller may withdraw or cancel it now. */
  canCancel?: boolean;
  /** Detail view only: whether the caller may rename it (issue #83). */
  canRename?: boolean;
  /** Ended instances only: whether the caller may delete it (issue #66). */
  canDelete?: boolean;
  /** Only in the trash. */
  deletedAt?: string;
  deletedBy?: string;
  /** Open tasks in lists; all tasks in the detail view. */
  tasks: TaskSummary[];
  /** Detail view only: the append-only log. */
  events?: InstanceEvent[];
  /** Detail view only: BPMN element ids by state. */
  progress?: Progress;
  /** Detail view only: the data pool (ADR 15). */
  values?: InstanceValue[];
  /** Detail view only: every data field of the version, also the empty ones (ADR 16). */
  dataFields?: (DataField & { fixed: boolean })[];
  /** Detail view only: documents of document tasks (ADR 18). */
  documents?: InstanceDocument[];
  /** Started by a call task of that instance (ADR 19); the name only in the detail view. */
  parent?: { id: string; processName?: string };
  /** Detail view of a running instance whose flow has durations: the day it likely ends (ADR 22). */
  estimatedEnd?: string;
}

export type InstanceStatus = 'running' | 'completed' | 'withdrawn' | 'cancelled';

export interface InstanceEvent {
  at: string;
  actor: string;
  kind:
    | 'started'
    | 'task_opened'
    | 'task_completed'
    | 'completed'
    | 'withdrawn'
    | 'cancelled'
    | 'call_started'
    | 'call_ended'
    | 'renamed'
    | 'assigned'
    | 'reminded';
  taskId: string | null;
  nodeId: string | null;
  details: {
    choices?: Choices;
    comment?: string | null;
    onBehalfOf?: string | null;
    role?: string | null;
    assignee?: string | null;
    /** Withdrawn or cancelled: BPMN ids of the tasks that were open. */
    openTasks?: string[];
    /** Completed: what the task changed in the data pool. */
    values?: ValueChange[];
    /** Completed automatic task: what it did (ADR 18). */
    automation?: AutomationResult;
    /** Opened automatic or call task. */
    action?: AutomationAction | 'call' | null;
    /** `call_started` and `call_ended`: the instance the call task started (ADR 19). */
    child?: string;
    /** `call_started`: the name of its flow. */
    process?: string;
    /** `call_ended`: why it ended, `withdrawn` or `cancelled`. */
    reason?: string | null;
    /** `reminded`: the day the task was due, and whether that had passed (ADR 22). */
    dueOn?: string;
    overdue?: boolean;
    /** `started`: handed over by a call task of that instance; `cancelled`: ended with it. */
    parent?: string;
    byParent?: string;
    /** `started` by a call task: copied documents, by name. */
    documents?: string[];
    /** `renamed`: the new name and the one before (issue #83). */
    name?: string;
    /** `renamed` and `assigned`: the name or person before. */
    previous?: string | null;
    /** `assigned`: who takes care of the task now, null for nobody (issue #80). */
    to?: string | null;
  };
}

export interface Progress {
  /** Completed tasks, and events and gateways the tokens passed. */
  done: string[];
  /** Open tasks and joins where tokens wait. */
  active: string[];
  /** Sequence flows the tokens followed. */
  flows: string[];
}

export const engine = {
  /** `name`: empty gives "<flow> - <creator> <date>" (issue #83). */
  start: (processId: string, name = '') =>
    json<Instance>(`${BASE}/instances`, { method: 'POST', ...jsonBody({ processId, name }) }),

  /** Assigns a role task to a member of the role, or to nobody (issue #80). */
  assignTask: async (taskId: string, userId: string | null) => {
    await request(`${BASE}/tasks/${encodeURIComponent(taskId)}/assignment`, {
      method: 'PUT',
      ...jsonBody({ userId }),
    });
  },

  renameInstance: (id: string, name: string) =>
    json<Instance>(`${BASE}/instances/${encodeURIComponent(id)}`, { method: 'PATCH', ...jsonBody({ name }) }),

  listInstances: (query: InstanceQuery) => {
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(query)) {
      if (value !== undefined && value !== '') {
        params.set(key, String(value));
      }
    }
    return json<{ items: Instance[]; total: number }>(`${BASE}/instances?${params.toString()}`);
  },

  /** Visible instances of a process per version. */
  countInstances: (processId: string) =>
    json<VersionCount[]>(`${BASE}/instances/stats?processId=${encodeURIComponent(processId)}`),

  /** One instance with all tasks, history and progress. */
  getInstance: (id: string) => json<Instance>(`${BASE}/instances/${encodeURIComponent(id)}`),

  /** Address to download a document of the instance; the gateway sends the session cookie. */
  documentUrl: (instanceId: string, documentId: string) =>
    `${BASE}/instances/${encodeURIComponent(instanceId)}/documents/${encodeURIComponent(documentId)}`,

  /** The BPMN of the version the instance runs on. */
  instanceDiagram: async (id: string): Promise<string> =>
    (await request(`${BASE}/instances/${encodeURIComponent(id)}/diagram`)).text(),

  myTasks: () => json<Task[]>(`${BASE}/tasks`),

  upcomingTasks: () => json<UpcomingTask[]>(`${BASE}/tasks/upcoming`),

  /** Withdraws (own instance) or cancels it; open tasks disappear. */
  /** Moves an ended instance to the trash, restorable for a week (issue #66). */
  deleteInstance: (id: string) =>
    request(`${BASE}/instances/${encodeURIComponent(id)}`, { method: 'DELETE' }).then(() => undefined),

  restoreInstance: (id: string) =>
    request(`${BASE}/instances/${encodeURIComponent(id)}/restore`, { method: 'POST' }).then(() => undefined),

  /** Deleted instances the caller may restore. */
  trash: () => json<Instance[]>(`${BASE}/trash/instances`),

  /** Admins: ended instances whose end lies more than `months` back; `dryRun` only counts (issue #69). */
  trashOldInstances: (months: number, dryRun: boolean) =>
    json<{ count: number }>(`${BASE}/trash/old-instances`, { method: 'POST', ...jsonBody({ months, dryRun }) }),

  cancelInstance: (id: string, comment: string) =>
    json<Instance>(`${BASE}/instances/${encodeURIComponent(id)}/cancel`, {
      method: 'POST',
      ...jsonBody({ comment: comment.trim() === '' ? undefined : comment.trim() }),
    }),

  /** Starts the flow of a call task; answers the new instance (ADR 19). */
  /** `name`: empty gives "<flow> - <creator> <date>" (issue #83). */
  startCall: (taskId: string, name = '') =>
    json<Instance>(`${BASE}/tasks/${encodeURIComponent(taskId)}/start`, { method: 'POST', ...jsonBody({ name }) }),

  complete: (taskId: string, choices: Choices, comment: string, values: Record<string, unknown> = {}) =>
    json<Instance>(`${BASE}/tasks/${encodeURIComponent(taskId)}/complete`, {
      method: 'POST',
      ...jsonBody({ choices, comment: comment.trim() === '' ? undefined : comment.trim(), values }),
    }),
};
