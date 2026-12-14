/**
 * flowy's own BPMN attributes, so bpmn-js reads, edits and saves them.
 * `flowy:role` on a lane holds the key of the role that works in it (ADR 8);
 * `flowy:performer` names a person instead, such as `creator-supervisor` (ADR 10).
 * `flowy:element` on a task holds the key of its catalog element (issue #18).
 * `flowy:duration` on a task or call task holds the working days a person has
 * for it (ADR 22, issue #82).
 * `<flowy:data field use required>` in a task's extension elements names a data
 * field it enters or shows; `<flowy:fixed field>` on the process one that
 * cannot change once entered (ADR 16).
 * Automatic tasks (ADR 18): a `serviceTask` with `flowy:action="webhook"` or
 * `"document"`, or a `sendTask`; their settings are `<flowy:webhook>`,
 * `<flowy:document>` or `<flowy:mail>` with the template as element text.
 * Call tasks (ADR 19) hand fields over with `<flowy:send from to offset>` and
 * `<flowy:receive from to offset>` (issue #72).
 * Roles, performers and data fields exist in this form only while a draft is
 * edited; saved drafts carry them in their standard BPMN form (`standard-form.ts`,
 * issues #93, #97).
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
      // Working days a person has for the task (ADR 22); not on automatic tasks.
      name: 'Duration',
      extends: ['bpmn:Task', 'bpmn:CallActivity'],
      properties: [{ name: 'duration', isAttr: true, type: 'String' }],
    },
    {
      name: 'TaskAction',
      extends: ['bpmn:ServiceTask'],
      properties: [{ name: 'action', isAttr: true, type: 'String' }],
    },
    {
      name: 'CallTask',
      extends: ['bpmn:CallActivity'],
      properties: [
        { name: 'process', isAttr: true, type: 'String' },
        { name: 'documents', isAttr: true, type: 'String' },
      ],
    },
    {
      name: 'Send',
      superClass: ['Element'],
      properties: [
        { name: 'from', isAttr: true, type: 'String' },
        { name: 'to', isAttr: true, type: 'String' },
        { name: 'offset', isAttr: true, type: 'String' },
      ],
    },
    {
      name: 'Receive',
      superClass: ['Element'],
      properties: [
        { name: 'from', isAttr: true, type: 'String' },
        { name: 'to', isAttr: true, type: 'String' },
        { name: 'offset', isAttr: true, type: 'String' },
      ],
    },
    {
      name: 'Webhook',
      superClass: ['Element'],
      properties: [
        { name: 'url', isAttr: true, type: 'String' },
        { name: 'method', isAttr: true, type: 'String' },
        { name: 'contentType', isAttr: true, type: 'String' },
        { name: 'auth', isAttr: true, type: 'String' },
        { name: 'credential', isAttr: true, type: 'String' },
        { name: 'header', isAttr: true, type: 'String' },
        { name: 'document', isAttr: true, type: 'String' },
        { name: 'body', isBody: true, type: 'String' },
      ],
    },
    {
      name: 'Mail',
      superClass: ['Element'],
      properties: [
        { name: 'to', isAttr: true, type: 'String' },
        { name: 'subject', isAttr: true, type: 'String' },
        { name: 'attachments', isAttr: true, type: 'String' },
        { name: 'body', isBody: true, type: 'String' },
      ],
    },
    {
      name: 'Document',
      superClass: ['Element'],
      properties: [
        { name: 'name', isAttr: true, type: 'String' },
        { name: 'body', isBody: true, type: 'String' },
      ],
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
