import { create } from '../../dom';
import { locale, messages } from '../../messages';

/** How a due day stands today (ADR 22). */
export type DueState = 'later' | 'today' | 'overdue';

/** A `YYYY-MM-DD` day as a local date at midnight. */
function day(value: string): Date {
  const [year, month, date] = value.split('-').map(Number);
  return new Date(year ?? 0, (month ?? 1) - 1, date ?? 1);
}

/** Today at local midnight, so days compare by date only. */
function today(): Date {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth(), now.getDate());
}

/** Whether `dueOn` lies after today, is today or has passed. */
export function dueState(dueOn: string, now: Date = today()): DueState {
  const due = day(dueOn).getTime();
  return due > now.getTime() ? 'later' : due === now.getTime() ? 'today' : 'overdue';
}

/** `Do., 17.12.`: short enough for a card. */
export function shortDay(value: string): string {
  return day(value).toLocaleDateString(locale(), { weekday: 'short', day: '2-digit', month: '2-digit' });
}

/** "fällig am …", "heute fällig" or "überfällig seit …", marked by how urgent it is. */
export function dueBadge(dueOn: string): HTMLElement {
  const state = dueState(dueOn);
  const text =
    state === 'today' ? messages.dueToday : state === 'overdue' ? messages.overdueSince(shortDay(dueOn)) : messages.dueOn(shortDay(dueOn));
  return create('span', { className: `due-badge due-${state}`, text });
}
