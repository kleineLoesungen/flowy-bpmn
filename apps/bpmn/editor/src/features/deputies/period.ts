// Days of a deputy period, kept apart from the page, so they are tested
// without a browser.

import { locale } from '../../messages';

const day = (): Intl.DateTimeFormat => new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' });

/** `yyyy-mm-dd` of a date input as local midnight. */
export function startOfDay(value: string): Date {
  const [year, month, date] = value.split('-').map(Number);
  return new Date(year ?? 0, (month ?? 1) - 1, date ?? 1);
}

/** Local `yyyy-mm-dd` of a date, for date inputs. */
export function inputValue(date: Date): string {
  const pad = (part: number) => String(part).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** The period as the user entered it: the last day is included, `until` is exclusive. */
export function formatPeriod(from: string, until: string): string {
  const lastDay = new Date(new Date(until).getTime() - 1);
  return `${day().format(new Date(from))} – ${day().format(lastDay)}`;
}
