/**
 * Limits the bpmn-js palette, context pad and replace menu to the elements the
 * engine supports (ADR 3): start and end events, tasks, exclusive and parallel
 * gateways, sequence flows, lanes and text annotations. Unsupported elements
 * cannot be created, so the check rarely has to reject them.
 *
 * The replace menu of a task also turns it into an automatic task (ADR 18):
 * a webhook, a mail or a document.
 */

import { messages } from '../../messages';

type Entries = Record<string, unknown>;
type EntryFilter = (entries: Entries) => Entries;

/** Palette: tools and the elements a modeller starts from. */
const PALETTE = new Set([
  'hand-tool',
  'lasso-tool',
  'space-tool',
  'global-connect-tool',
  'tool-separator',
  'create.start-event',
  'create.end-event',
  'create.task',
  'create.exclusive-gateway',
]);

/** Context pad next to a selected element. */
const CONTEXT_PAD = new Set([
  'append.end-event',
  'append.gateway',
  'append.append-task',
  'append.text-annotation',
  'connect',
  'replace',
  'delete',
  'lane-insert-above',
  'lane-insert-below',
  'lane-divide-two',
  'lane-divide-three',
  // Several elements selected: align and distribute (bpmn-js).
  'align-elements',
]);

/** Replace menu (wrench): only types that may be swapped for each other. */
const REPLACE = new Set([
  'replace-with-none-start',
  'replace-with-none-end',
  'replace-with-task',
  'replace-with-user-task',
  'replace-with-manual-task',
  'replace-with-exclusive-gateway',
  'replace-with-parallel-gateway',
]);

/** The parts of bpmn-js used for automatic tasks (the package ships no types). */
interface Shape {
  type: string;
  businessObject: { get(name: string): unknown };
}

interface BpmnReplace {
  replaceElement(element: Shape, target: { type: string }): Shape;
}

interface Modeling {
  updateProperties(element: Shape, properties: Record<string, unknown>): void;
}

interface ModdleObject {
  $type: string;
  get(name: string): unknown;
}

interface Moddle {
  create(type: string, properties?: Record<string, unknown>): ModdleObject;
}

/** Turns a task into an automatic task: BPMN type, `flowy:action` and empty settings. */
const AUTOMATIONS = [
  { id: 'replace-with-webhook', kind: 'webhook', type: 'bpmn:ServiceTask', settings: 'flowy:Webhook', icon: 'bpmn-icon-service' },
  { id: 'replace-with-mail', kind: 'mail', type: 'bpmn:SendTask', settings: 'flowy:Mail', icon: 'bpmn-icon-send' },
  { id: 'replace-with-document', kind: 'document', type: 'bpmn:ServiceTask', settings: 'flowy:Document', icon: 'bpmn-icon-data-object' },
] as const;

const TASKS = new Set([
  'bpmn:Task',
  'bpmn:UserTask',
  'bpmn:ManualTask',
  'bpmn:ServiceTask',
  'bpmn:SendTask',
  'bpmn:CallActivity',
]);

function kindOf(element: Shape): string | undefined {
  if (element.type === 'bpmn:SendTask') {
    return 'mail';
  }
  if (element.type === 'bpmn:ServiceTask') {
    return element.businessObject.get('flowy:action') === 'document' ? 'document' : 'webhook';
  }
  return undefined;
}

function keepOnly(allowed: Set<string>): EntryFilter {
  return (entries) => Object.fromEntries(Object.entries(entries).filter(([id]) => allowed.has(id)));
}

interface Palette {
  registerProvider(priority: number, provider: { getPaletteEntries(): EntryFilter }): void;
}

interface ContextPad {
  registerProvider(priority: number, provider: { getContextPadEntries(): EntryFilter }): void;
}

interface PopupMenu {
  registerProvider(
    id: string,
    priority: number,
    provider: { getPopupMenuEntries(target: Shape): EntryFilter; getPopupMenuHeaderEntries(): EntryFilter },
  ): void;
}

/** Runs after the bpmn-js providers (lower priority) and removes what is not allowed. */
function AllowedElements(
  palette: Palette,
  contextPad: ContextPad,
  popupMenu: PopupMenu,
  bpmnReplace: BpmnReplace,
  modeling: Modeling,
  moddle: Moddle,
): void {
  /** Replaces the task and gives it the settings of its kind; the others are dropped. */
  const turnInto = (target: Shape, automation: (typeof AUTOMATIONS)[number]) => {
    const replaced = target.type === automation.type ? target : bpmnReplace.replaceElement(target, { type: automation.type });
    const container = replaced.businessObject.get('extensionElements') as ModdleObject | undefined;
    const kept = ((container?.get('values') as ModdleObject[] | undefined) ?? []).filter(
      (entry) => !AUTOMATIONS.some((candidate) => candidate.settings === entry.$type),
    );
    const settings = moddle.create(automation.settings, automation.kind === 'webhook' ? { method: 'POST' } : {});
    modeling.updateProperties(replaced, {
      ...(automation.type === 'bpmn:ServiceTask' ? { 'flowy:action': automation.kind } : {}),
      extensionElements: moddle.create('bpmn:ExtensionElements', { values: [...kept, settings] }),
    });
  };
  /** A call task (ADR 19): starts another flow; settings come in its panel. */
  const call = (target: Shape): Entries =>
    TASKS.has(target.type) && target.type !== 'bpmn:CallActivity'
      ? {
          'replace-with-call': {
            label: messages.callTask,
            className: 'bpmn-icon-call-activity',
            action: () => {
              bpmnReplace.replaceElement(target, { type: 'bpmn:CallActivity' });
            },
          },
        }
      : {};
  const automations = (target: Shape): Entries =>
    TASKS.has(target.type)
      ? Object.fromEntries(
          AUTOMATIONS.filter((automation) => automation.kind !== kindOf(target)).map((automation) => [
            automation.id,
            {
              label: messages.automationKinds[automation.kind],
              className: automation.icon,
              action: () => turnInto(target, automation),
            },
          ]),
        )
      : {};
  palette.registerProvider(500, { getPaletteEntries: () => keepOnly(PALETTE) });
  contextPad.registerProvider(500, { getContextPadEntries: () => keepOnly(CONTEXT_PAD) });
  popupMenu.registerProvider('bpmn-replace', 500, {
    getPopupMenuEntries: (target: Shape) => (entries: Entries) => ({
      ...keepOnly(REPLACE)(entries),
      ...automations(target),
      ...call(target),
    }),
    // Loop, multi-instance and similar markers are not supported.
    getPopupMenuHeaderEntries: () => () => ({}),
  });
}

AllowedElements.$inject = ['palette', 'contextPad', 'popupMenu', 'bpmnReplace', 'modeling', 'moddle'];

/** bpmn-js module; pass it in `additionalModules` of the modeler. */
export const allowedElementsModule = {
  __init__: ['allowedElements'],
  allowedElements: ['type', AllowedElements],
};
