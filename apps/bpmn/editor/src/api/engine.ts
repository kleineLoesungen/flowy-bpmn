/**
 * Client for the Engine API (`apps/bpmn/engine/openapi.yaml`), reached through
 * the gateway under `/api/engine`: start instances, list and complete tasks.
 */

import { json, jsonBody } from './http';

const BASE = '/api/engine';

/** Exclusive gateway id → id of the chosen sequence flow. */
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
  /** Set when the caller completes it as deputy of the assignee. */
  onBehalfOf: string | null;
  openedAt: string;
  process: ProcessRef;
  startedBy: PersonRef;
  startedAt: string;
  decisions: Decision[];
}

export interface TaskSummary {
  id: string;
  name: string;
  role: string | null;
  assignee: string | null;
  openedAt: string;
  completedAt: string | null;
  completedBy: string | null;
}

export interface Instance {
  id: string;
  process: ProcessRef;
  startedBy: PersonRef;
  startedAt: string;
  completedAt: string | null;
  /** Open tasks in lists. */
  tasks: TaskSummary[];
}

export const engine = {
  start: (processId: string) =>
    json<Instance>(`${BASE}/instances`, { method: 'POST', ...jsonBody({ processId }) }),

  myInstances: () => json<Instance[]>(`${BASE}/instances`),

  myTasks: () => json<Task[]>(`${BASE}/tasks`),

  complete: (taskId: string, choices: Choices) =>
    json<Instance>(`${BASE}/tasks/${encodeURIComponent(taskId)}/complete`, {
      method: 'POST',
      ...jsonBody({ choices }),
    }),
};
