/**
 * flowy's own BPMN attributes, so bpmn-js reads, edits and saves them.
 * `flowy:role` on a lane holds the key of the role that works in it (ADR 8).
 * The namespace must match `FLOWY_NS` in apps/bpmn/model.
 */
export const FLOWY_NS = 'urn:flowy:bpmn:1';

export const flowyModdle = {
  name: 'flowy',
  uri: FLOWY_NS,
  prefix: 'flowy',
  xml: { tagAlias: 'lowerCase' },
  types: [
    {
      name: 'LaneRole',
      extends: ['bpmn:Lane'],
      properties: [{ name: 'role', isAttr: true, type: 'String' }],
    },
  ],
};
