/**
 * When an API key ends (ADR 24): the choices in the form and how a key's last
 * day reads. Days are `YYYY-MM-DD` where the person is; a key is valid through
 * its last day.
 */

/** Expiry choices in the form, in days; `never` for none, `day` for a day of one's choice. */
export type ExpiryChoice = '30' | '90' | '365' | 'never' | 'day';

/** Today where the person is, as `YYYY-MM-DD`. */
export function today(now: Date = new Date()): string {
  const pad = (value: number) => String(value).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** `day` plus `days` calendar days. */
export function addDays(day: string, days: number): string {
  const [year, month, date] = day.split('-').map(Number);
  // Noon keeps daylight saving changes from moving the day.
  const result = new Date(year ?? 1970, (month ?? 1) - 1, (date ?? 1) + days, 12);
  return today(result);
}

/** The last day for a choice; `null` for no expiry or a missing own day. */
export function lastDay(choice: ExpiryChoice, from: string, ownDay = ''): string | null {
  switch (choice) {
    case 'never':
      return null;
    case 'day':
      return ownDay === '' ? null : ownDay;
    default:
      return addDays(from, Number(choice));
  }
}

/** Whether a key with this last day still works on `on`. */
export function hasExpired(expiresOn: string | null, on: string): boolean {
  return expiresOn !== null && expiresOn < on;
}
