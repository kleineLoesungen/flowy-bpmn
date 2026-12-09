/**
 * Limits the bpmn-js palette, context pad and replace menu to the elements the
 * engine supports (ADR 3): start and end events, tasks, exclusive and parallel
 * gateways, sequence flows, lanes and text annotations. Unsupported elements
 * cannot be created, so the check rarely has to reject them.
 */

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
    provider: { getPopupMenuEntries(): EntryFilter; getPopupMenuHeaderEntries(): EntryFilter },
  ): void;
}

/** Runs after the bpmn-js providers (lower priority) and removes what is not allowed. */
function AllowedElements(palette: Palette, contextPad: ContextPad, popupMenu: PopupMenu): void {
  palette.registerProvider(500, { getPaletteEntries: () => keepOnly(PALETTE) });
  contextPad.registerProvider(500, { getContextPadEntries: () => keepOnly(CONTEXT_PAD) });
  popupMenu.registerProvider('bpmn-replace', 500, {
    getPopupMenuEntries: () => keepOnly(REPLACE),
    // Loop, multi-instance and similar markers are not supported.
    getPopupMenuHeaderEntries: () => () => ({}),
  });
}

AllowedElements.$inject = ['palette', 'contextPad', 'popupMenu'];

/** bpmn-js module; pass it in `additionalModules` of the modeler. */
export const allowedElementsModule = {
  __init__: ['allowedElements'],
  allowedElements: ['type', AllowedElements],
};
