import type { Average, Credential, DataFieldEntry, Element as ElementEntry } from '../../api/store';
import { averageTime } from '../processes/run-times';
import { create } from '../../dom';
import { messages } from '../../messages';
import type { AutomationSettings, DataUse } from '../diagram/diagram';

/** What a reader sees of a picked task (issue #69). */
export interface TaskInfo {
  name: string;
  element: string | undefined;
  /** How long a person has for it, in words: as set, or for a call task what the flow it starts takes (ADR 22). */
  duration?: string;
  /** How long it really took so far (issue #145). */
  average?: Average;
  data: DataUse[];
  fixed: string[];
  automation: AutomationSettings | undefined;
  /** Call tasks (ADR 19): the flow's name and the documents that go along. */
  call?: { flow: string; documents: string[] };
}

/** Catalogs to turn keys into names. */
export interface InfoCatalogs {
  elements: ElementEntry[];
  dataFields: DataFieldEntry[];
  credentials: Credential[];
  documents: { id: string; name: string }[];
}

/**
 * The read-only counterpart of the element, data and automation panels: for
 * whoever may only read a flow, and for published versions.
 */
export class TaskInfoPanel {
  readonly element: HTMLElement;

  constructor() {
    this.element = create('div', { className: 'task-info' });
  }

  showTask(task: TaskInfo, catalogs: InfoCatalogs): void {
    const kind = task.automation
      ? (messages.automationKinds[task.automation.kind] ?? '')
      : task.call
        ? messages.callTask
        : messages.taskKind;
    const rows: HTMLElement[] = [
      create('div', { className: 'task-info-title' }, [
        create('strong', { text: task.name }),
        create('span', { className: 'muted', text: kind }),
      ]),
    ];
    if (task.call) {
      const documentName = (id: string) => catalogs.documents.find((document) => document.id === id)?.name ?? id;
      rows.push(
        line(messages.callFlow, task.call.flow),
        line(
          messages.callDocuments,
          task.call.documents.length === 0 ? messages.none : task.call.documents.map(documentName).join(', '),
        ),
      );
    } else if (!task.automation) {
      const entry = catalogs.elements.find((candidate) => candidate.key === task.element);
      rows.push(
        line(
          messages.taskElement,
          entry ? entry.name : task.element === undefined ? messages.noElement : messages.unknownElementOption(task.element),
          entry?.description,
        ),
      );
    } else {
      rows.push(...automationLines(task.automation, catalogs));
    }
    if (!task.automation) {
      const days = task.duration ?? messages.notSet;
      rows.push(line(messages.taskDuration, task.call && task.duration !== undefined ? messages.upTo(days) : days));
      if (task.average) {
        const average = messages.taskAverageValue(averageTime(task.average), task.average.count);
        rows.push(line(messages.taskAverage, average, messages.taskAverageHint));
      }
    }
    if (task.call || !task.automation || task.automation.kind === 'webhook') {
      rows.push(this.data(task, catalogs.dataFields));
    }
    this.element.replaceChildren(...rows);
  }

  showLane(name: string, assignee: string): void {
    this.element.replaceChildren(
      create('div', { className: 'task-info-title' }, [
        create('strong', { text: name }),
        create('span', { className: 'muted', text: messages.laneKind }),
      ]),
      line(messages.laneRole, assignee),
    );
  }

  private data(task: TaskInfo, catalog: DataFieldEntry[]): HTMLElement {
    const title = task.automation ? messages.automationAnswerFields : messages.taskData;
    if (task.data.length === 0) {
      return line(title, messages.noTaskData);
    }
    const items = task.data.map((use) => {
      const field = catalog.find((candidate) => candidate.key === use.field);
      const notes = [
        use.use === 'show' ? messages.useShow : messages.useEnter,
        ...(use.use === 'enter' && use.required ? [messages.fieldRequired] : []),
        ...(task.fixed.includes(use.field) ? [messages.fixedShort] : []),
      ];
      return create('li', {}, [
        create('span', { text: field?.label ?? messages.unknownDataField(use.field) }),
        create('span', { className: 'muted', text: [field ? messages.fieldTypes[field.type] : '', ...notes].filter(Boolean).join(' · ') }),
      ]);
    });
    return create('div', { className: 'task-info-line' }, [
      create('span', { className: 'task-info-label', text: title }),
      create('ul', { className: 'task-info-fields' }, items),
    ]);
  }
}

function line(label: string, value: string, detail?: string): HTMLElement {
  return create('div', { className: 'task-info-line' }, [
    create('span', { className: 'task-info-label', text: label }),
    create('span', {}, [
      create('span', { text: value }),
      ...(detail ? [create('span', { className: 'muted task-info-detail', text: detail })] : []),
    ]),
  ]);
}

/** A template, folded: it can be long. */
function template(label: string, text: string): HTMLElement {
  return create('div', { className: 'task-info-line' }, [
    create('span', { className: 'task-info-label', text: label }),
    text === ''
      ? create('span', { className: 'muted', text: messages.notSet })
      : create('details', {}, [create('summary', { text: messages.showTemplate }), create('pre', { text })]),
  ]);
}

function automationLines(settings: AutomationSettings, catalogs: InfoCatalogs): HTMLElement[] {
  const value = (text: string) => (text.trim() === '' ? messages.notSet : text);
  const documentName = (id: string) => catalogs.documents.find((document) => document.id === id)?.name ?? id;
  switch (settings.kind) {
    case 'webhook': {
      const lines = [line(messages.automationUrl, `${settings.method} ${value(settings.url)}`)];
      if (settings.method !== 'GET') {
        lines.push(
          settings.document === ''
            ? template(messages.automationTemplate, settings.body)
            : line(messages.automationBodySource, messages.automationBodyDocument(documentName(settings.document))),
        );
      }
      const credential = catalogs.credentials.find((entry) => entry.key === settings.credential)?.name ?? settings.credential;
      const auth =
        settings.auth === 'none'
          ? messages.automationAuthNone
          : `${settings.auth === 'hmac' ? messages.automationAuthHmac : `${messages.automationAuthHeader} ${settings.header || 'Authorization'}`} · ${value(credential)}`;
      lines.push(line(messages.automationAuth, auth));
      return lines;
    }
    case 'mail':
      return [
        line(messages.automationTo, value(settings.to)),
        line(messages.automationSubject, value(settings.subject)),
        template(messages.automationText, settings.body),
        line(
          messages.automationAttachments,
          settings.attachments.length === 0 ? messages.none : settings.attachments.map(documentName).join(', '),
        ),
      ];
    case 'document':
      return [line(messages.automationFileName, value(settings.name)), template(messages.automationContent, settings.body)];
  }
}
