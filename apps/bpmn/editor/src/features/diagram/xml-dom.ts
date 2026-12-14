/**
 * Small helpers to read and change BPMN files as XML documents, for the
 * passes that run when a draft is opened or saved.
 */
export const BPMN_NS = 'http://www.omg.org/spec/BPMN/20100524/MODEL';

export function parse(xml: string): Document | undefined {
  const document = new DOMParser().parseFromString(xml, 'application/xml');
  return document.getElementsByTagName('parsererror').length > 0 ? undefined : document;
}

export function serialize(document: Document, original: string): string {
  const body = new XMLSerializer().serializeToString(document).replace(/^<\?xml[^>]*\?>\s*/u, '');
  const declaration = /^<\?xml[^>]*\?>/u.exec(original)?.[0];
  return declaration ? `${declaration}\n${body}` : body;
}

export function isBpmn(element: Element, name: string): boolean {
  return element.namespaceURI === BPMN_NS && element.localName === name;
}

export function children(element: Element, name: string): Element[] {
  return [...element.children].filter((child) => isBpmn(child, name));
}

export function descendants(element: Element): Element[] {
  return [...element.getElementsByTagNameNS('*', '*')];
}

/** A BPMN element with the prefix the document already uses for BPMN. */
export function create(near: Element, name: string, attributes: Record<string, string>): Element {
  const prefix = near.ownerDocument.documentElement.lookupPrefix(BPMN_NS);
  const element = near.ownerDocument.createElementNS(BPMN_NS, prefix ? `${prefix}:${name}` : name);
  for (const [key, value] of Object.entries(attributes)) {
    element.setAttribute(key, value);
  }
  return element;
}

export function text(near: Element, name: string, value: string): Element {
  const element = create(near, name, {});
  element.textContent = value;
  return element;
}
