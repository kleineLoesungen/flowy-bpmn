/**
 * What flowy's extensions mean, in words (issue #100, ADR 21). Where BPMN has
 * no place for something (catalog elements, automatic tasks, what call tasks
 * hand over, field types beyond XML Schema, choice options, fixed fields),
 * the saved draft also says it in a `documentation` of the element (durations
 * too, ADR 22), so no
 * meaning is lost when a flow leaves flowy.
 *
 * These texts are written anew on every save and carry the id `FlowyDoc_<id>`
 * of their element; documentation written by people is left alone. Secrets
 * never appear: automatic tasks name credentials only by their key.
 */
import { durationText, parseDuration } from './duration';
import type { FieldType } from '../../api/store';
import { messages } from '../../messages';
import { FLOWY_NS } from './flowy-moddle';
import { BPMN_NS, children, create, descendants, isBpmn, parse, serialize } from './xml-dom';

const PREFIX = 'FlowyDoc_';
const FIELD = 'Field_';

/** What the descriptions name: catalog entries by their key. */
export interface DescriptionCatalog {
  fields: ReadonlyMap<string, { label: string; type: FieldType; options?: string[] }>;
  elements: ReadonlyMap<string, string>;
}

/** The saved draft with a plain-text description of each extension. */
export function describeExtensions(xml: string, catalog: DescriptionCatalog): string {
  const document = parse(xml);
  if (!document) {
    return xml;
  }
  for (const old of descendants(document.documentElement).filter(
    (element) => isBpmn(element, 'documentation') && element.id.startsWith(PREFIX),
  )) {
    old.remove();
  }
  for (const process of children(document.documentElement, 'process')) {
    const names = new Map(
      descendants(process)
        .filter((element) => element.namespaceURI === BPMN_NS && element.id !== '')
        .map((element) => [element.id, element.getAttribute('name') || element.id]),
    );
    const fixed = new Set(flowyChildren(process, 'fixed').map((entry) => attribute(entry, 'field')));
    for (const element of descendants(process).filter((candidate) => candidate.namespaceURI === BPMN_NS)) {
      const lines = isBpmn(element, 'dataObject')
        ? describeField(element, catalog, fixed)
        : describeTask(element, catalog, names);
      if (lines.length > 0) {
        // A line per statement, so templates keep their own lines readable.
        addDescription(element, lines.join('\n'));
      }
    }
  }
  return serialize(document, xml);
}

/** Catalog element, automatic task or call task; nothing for the rest. */
function describeTask(task: Element, catalog: DescriptionCatalog, names: ReadonlyMap<string, string>): string[] {
  const lines: string[] = [];
  const key = task.getAttributeNS(FLOWY_NS, 'element');
  if (key) {
    lines.push(messages.plainText.element(catalog.elements.get(key) ?? key, key));
  }
  const duration = parseDuration(task.getAttributeNS(FLOWY_NS, 'duration'));
  if (duration) {
    lines.push(messages.plainText.duration(durationText(duration)));
  }
  const [webhook] = flowyChildren(task, 'webhook');
  const [mail] = flowyChildren(task, 'mail');
  const [made] = flowyChildren(task, 'document');
  if (webhook) {
    lines.push(...describeWebhook(webhook, names), messages.plainText.automatic);
  } else if (mail) {
    lines.push(...describeMail(mail, names), messages.plainText.automatic);
  } else if (made) {
    lines.push(messages.plainText.document(attribute(made, 'name')), ...body(made, messages.plainText.template));
    lines.push(messages.plainText.automatic);
  } else if (isBpmn(task, 'callActivity')) {
    lines.push(...describeCall(task, catalog, names));
  }
  return lines;
}

function describeWebhook(webhook: Element, names: ReadonlyMap<string, string>): string[] {
  const text = messages.plainText;
  const lines = [text.webhook(attribute(webhook, 'method') || 'POST', attribute(webhook, 'url'))];
  const contentType = attribute(webhook, 'contentType');
  if (contentType) {
    lines.push(text.contentType(contentType));
  }
  const credential = attribute(webhook, 'credential');
  if (attribute(webhook, 'auth') === 'header') {
    lines.push(text.authHeader(attribute(webhook, 'header'), credential));
  } else if (attribute(webhook, 'auth') === 'hmac') {
    lines.push(text.authHmac(credential));
  }
  const document = attribute(webhook, 'document');
  if (document) {
    lines.push(text.sendsDocument(names.get(document) ?? document));
  }
  return [...lines, ...body(webhook, text.body)];
}

function describeMail(mail: Element, names: ReadonlyMap<string, string>): string[] {
  const text = messages.plainText;
  const lines = [text.mail(attribute(mail, 'to'), attribute(mail, 'subject'))];
  const attachments = idList(attribute(mail, 'attachments'), names);
  if (attachments) {
    lines.push(text.attachments(attachments));
  }
  return [...lines, ...body(mail, text.body)];
}

/** The called flow is standard (`calledElement`); what goes along is not. */
function describeCall(call: Element, catalog: DescriptionCatalog, names: ReadonlyMap<string, string>): string[] {
  const text = messages.plainText;
  const lines: string[] = [text.call];
  const documents = idList(call.getAttributeNS(FLOWY_NS, 'documents') ?? '', names);
  if (documents) {
    lines.push(text.callDocuments(documents));
  }
  const label = (key: string): string => catalog.fields.get(key)?.label ?? key;
  const pairs = (name: string): string =>
    flowyChildren(call, name)
      .map((entry) => text.mapping(label(attribute(entry, 'from')), label(attribute(entry, 'to')), attribute(entry, 'offset')))
      .join(', ');
  const send = pairs('send');
  const receive = pairs('receive');
  if (send) {
    lines.push(text.send(send));
  }
  if (receive) {
    lines.push(text.receive(receive));
  }
  return lines;
}

/** Name, type (the XML Schema type says less), options and whether it is fixed. */
function describeField(object: Element, catalog: DescriptionCatalog, fixed: ReadonlySet<string>): string[] {
  if (!object.id.startsWith(FIELD)) {
    return [];
  }
  const key = object.id.slice(FIELD.length);
  const field = catalog.fields.get(key);
  const lines = [messages.plainText.field(field?.label ?? key, key, field ? messages.fieldTypes[field.type] : '')];
  if (field?.type === 'choice' && field.options && field.options.length > 0) {
    lines.push(messages.plainText.options(field.options.join(', ')));
  }
  if (fixed.has(key)) {
    lines.push(messages.plainText.fixed);
  }
  return lines;
}

/** Adds the text after documentation people wrote, which comes first in every element. */
function addDescription(owner: Element, value: string): void {
  const documentation = create(owner, 'documentation', { id: `${PREFIX}${owner.id}`, textFormat: 'text/plain' });
  documentation.textContent = value;
  const written = children(owner, 'documentation').at(-1);
  if (written) {
    written.after(documentation);
  } else {
    owner.prepend(documentation);
  }
}

function flowyChildren(owner: Element, name: string): Element[] {
  const extensions = children(owner, 'extensionElements')[0];
  return extensions
    ? [...extensions.children].filter((child) => child.namespaceURI === FLOWY_NS && child.localName === name)
    : [];
}

function attribute(element: Element, name: string): string {
  return element.getAttribute(name)?.trim() ?? '';
}

/** The template text of an automatic task, if it has one. */
function body(element: Element, label: (value: string) => string): string[] {
  const value = element.textContent?.trim() ?? '';
  return value === '' ? [] : [label(value)];
}

/** Ids separated by spaces, as names. */
function idList(ids: string, names: ReadonlyMap<string, string>): string {
  return ids
    .split(/\s+/u)
    .filter((id) => id !== '')
    .map((id) => `„${names.get(id) ?? id}“`)
    .join(', ');
}
