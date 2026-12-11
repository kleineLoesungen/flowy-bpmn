/**
 * flowy's own BPMN attributes, so bpmn-js reads, edits and saves them.
 * `flowy:role` on a lane holds the key of the role that works in it (ADR 8);
 * `flowy:performer` names a person instead, such as `creator-supervisor` (ADR 10).
 * `flowy:element` on a task holds the key of its catalog element (issue #18).
 * `<flowy:data field use required>` in a task's extension elements names a data
 * field it enters or shows; `<flowy:fixed field>` on the process one that
 * cannot change once entered (ADR 16).
 * The namespace must match `FLOWY_NS` in apps/bpmn/model.
 */
export const FLOWY_NS = 'urn:flowy:bpmn:1';

/** Performer of the lanes whose tasks the instance creator's supervisor does (ADR 10). */
export const CREATOR_SUPERVISOR = 'creator-supervisor';

export const flowyModdle = {
  name: 'flowy',
  uri: FLOWY_NS,
  prefix: 'flowy',
  xml: { tagAlias: 'lowerCase' },
  types: [
    {
      name: 'LaneRole',
      extends: ['bpmn:Lane'],
      properties: [
        { name: 'role', isAttr: true, type: 'String' },
        { name: 'performer', isAttr: true, type: 'String' },
      ],
    },
    {
      name: 'TaskElement',
      extends: ['bpmn:Task'],
      properties: [{ name: 'element', isAttr: true, type: 'String' }],
    },
    {
      name: 'Data',
      superClass: ['Element'],
      properties: [
        { name: 'field', isAttr: true, type: 'String' },
        { name: 'use', isAttr: true, type: 'String' },
        { name: 'required', isAttr: true, type: 'Boolean' },
      ],
    },
    {
      name: 'Fixed',
      superClass: ['Element'],
      properties: [{ name: 'field', isAttr: true, type: 'String' }],
    },
  ],
};
