/** Small DOM helpers; texts are always set as text, never as HTML. */

import { locale } from './messages';

export function requireElement<T extends HTMLElement = HTMLElement>(id: string): T {
  const element = document.getElementById(id);
  if (!element) {
    throw new Error(`Element #${id} is missing in index.html`);
  }
  return element as T;
}

export function create<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  options: { className?: string; text?: string } = {},
  children: Node[] = [],
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (options.className) {
    element.className = options.className;
  }
  if (options.text !== undefined) {
    element.textContent = options.text;
  }
  element.append(...children);
  return element;
}

// Dates and times in the person's language (issue #78), formatted when shown.
export function formatDateTime(iso: string): string {
  return new Intl.DateTimeFormat(locale(), { dateStyle: 'short', timeStyle: 'short' }).format(new Date(iso));
}

export function formatTime(date: Date): string {
  return new Intl.DateTimeFormat(locale(), { timeStyle: 'short' }).format(date);
}

// Instance names are content: always "DD.MM.YYYY", whatever the language.
const day = new Intl.DateTimeFormat('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' });

/**
 * "<flow> - <creator> <DD.MM.YYYY>" with today's date where the person is (issue #83);
 * the editor sends it, so the name does not depend on the server's time zone.
 */
export function defaultInstanceName(flow: string, creator: string): string {
  return `${flow} - ${creator} ${day.format(new Date())}`;
}

/** Up to two initials of a name, e.g. "Sebastian Vogel" → "SV". */
export function initials(name: string): string {
  const words = name.trim().split(/[\s.@_-]+/u).filter((word) => word.length > 0);
  return words
    .slice(0, 2)
    .map((word) => word.charAt(0).toUpperCase())
    .join('');
}

/** A round badge with the person's initials; the same id always gets the same colour. */
export function avatar(id: string, name: string): HTMLSpanElement {
  const element = create('span', { className: 'avatar', text: initials(name) || '?' });
  element.setAttribute('aria-hidden', 'true');
  let hash = 0;
  for (const char of id) {
    hash = (hash * 31 + (char.codePointAt(0) ?? 0)) % 360;
  }
  element.style.setProperty('--hue', String(hash));
  return element;
}
