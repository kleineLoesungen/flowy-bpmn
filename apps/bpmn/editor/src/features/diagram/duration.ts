import { messages } from '../../messages';

/**
 * How long a person has for a task (ADR 22, issue #151), as
 * `apps/bpmn/model` (`durations.rs`) reads it: working days in quarters
 * (`flowy:duration="1.5"`) or whole working hours as ISO 8601 (`PT4H`).
 */
export type Duration = { unit: 'days'; quarters: number } | { unit: 'hours'; hours: number };

export type DurationUnit = Duration['unit'];

/** Longest duration a task may get: about a year of working days, or of eight-hour days in hours. */
export const MAX_DAYS = 260;
export const MAX_HOURS = 2080;
/** A working day of 8 hours, while the admins set none. */
export const DEFAULT_DAY_MINUTES = 8 * 60;

/** `flowy:duration` as a duration; nothing for anything the model would refuse. */
export function parseDuration(value: string | undefined | null): Duration | undefined {
  const text = (value ?? '').trim();
  const hours = /^PT(\d+)H$/u.exec(text);
  if (hours) {
    return hoursDuration(Number(hours[1]));
  }
  return /^[\d.]+$/u.test(text) ? daysDuration(Number(text)) : undefined;
}

/** What a person typed: an amount, with a comma or a point, in the chosen unit. */
export function durationFromInput(amount: string, unit: DurationUnit): Duration | undefined {
  const number = Number(amount.trim().replace(',', '.'));
  if (amount.trim() === '' || Number.isNaN(number)) {
    return undefined;
  }
  return unit === 'hours' ? hoursDuration(number) : daysDuration(number);
}

function hoursDuration(hours: number): Duration | undefined {
  return Number.isInteger(hours) && hours >= 1 && hours <= MAX_HOURS ? { unit: 'hours', hours } : undefined;
}

function daysDuration(days: number): Duration | undefined {
  const quarters = days * 4;
  const whole = Math.round(quarters);
  return Math.abs(quarters - whole) < 1e-9 && whole >= 1 && whole <= MAX_DAYS * 4
    ? { unit: 'days', quarters: whole }
    : undefined;
}

/** How it is written into the BPMN. */
export function durationAttribute(duration: Duration): string {
  return duration.unit === 'hours' ? `PT${String(duration.hours)}H` : String(duration.quarters / 4);
}

/** The amount for the input field, in its unit. */
export function durationAmount(duration: Duration): number {
  return duration.unit === 'hours' ? duration.hours : duration.quarters / 4;
}

/** Working days, with a working day of `dayMinutes`. */
export function durationDays(duration: Duration, dayMinutes: number): number {
  return duration.unit === 'hours' ? (duration.hours * 60) / dayMinutes : duration.quarters / 4;
}

/** The duration as it is set: "1,5 Arbeitstage" or "4 Stunden". */
export function durationText(duration: Duration): string {
  return duration.unit === 'hours' ? messages.hours(duration.hours) : messages.days(duration.quarters / 4);
}

/** Working days as words: below one in hours of a working day of `dayMinutes`, else in days to a hundredth. */
export function workingTime(days: number, dayMinutes: number): string {
  if (days > 0 && days < 1) {
    return messages.hours(Math.round(((days * dayMinutes) / 60) * 10) / 10);
  }
  return messages.days(Math.round(days * 100) / 100);
}
