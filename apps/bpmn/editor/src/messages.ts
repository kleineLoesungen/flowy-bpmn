/**
 * The texts of the editor in the language of the person (issue #78). Every
 * language has a file in `messages/` with the shape of the German texts, so
 * a missing or misshapen text fails the type check. Names people give things
 * (flows, roles, fields …) are not translated.
 */
import { de } from './messages/de';
import { en } from './messages/en';

/** The shape of the texts: that of the German ones, with any wording. */
type Shape<T> = {
  [Key in keyof T]: T[Key] extends string
    ? string
    : T[Key] extends (...args: infer Args) => string
      ? (...args: Args) => string
      : Shape<T[Key]>;
};

export type Messages = Shape<typeof de>;

/** The languages flowy speaks, the default first; as the directory stores them. */
export const LANGUAGES = ['de', 'en'] as const;
export type Language = (typeof LANGUAGES)[number];

const catalogs: Record<Language, Messages> = { de, en };

/** The texts of the current language; set with `useLanguage` before anything is shown. */
export const messages: Messages = { ...de };

let current: Language = 'de';

/** Shows every text from now on in `language`. */
export function useLanguage(language: Language): void {
  Object.assign(messages, catalogs[language]);
  current = language;
}

export function currentLanguage(): Language {
  return current;
}

/**
 * The language to show: the one the person picked, else the first of the
 * browser's languages flowy speaks ("en-US" counts as English), else German.
 */
export function pickLanguage(picked: string | null | undefined, browser: readonly string[]): Language {
  const known = (code: string): Language | undefined =>
    LANGUAGES.find((language) => language === code.toLowerCase().split('-')[0]);
  if (picked) {
    const language = known(picked);
    if (language) {
      return language;
    }
  }
  for (const code of browser) {
    const language = known(code);
    if (language) {
      return language;
    }
  }
  return 'de';
}

/**
 * The locale for dates and numbers: German as in Germany; English as the
 * browser writes it (US, UK …), else British.
 */
export function locale(browser: readonly string[] = globalThis.navigator?.languages ?? []): string {
  if (current === 'de') {
    return 'de-DE';
  }
  return browser.find((code) => code.toLowerCase().startsWith('en-')) ?? 'en-GB';
}

/**
 * The wording in the current language of a text the server wrote in every
 * language (issue #78), else the German one it wrote before.
 */
export function inLanguage(wordings: Partial<Record<Language, string>> | undefined, german: string): string {
  return wordings?.[current] ?? german;
}

/** Keys of texts that are plain strings, for `data-message` in the page. */
export type StaticMessage = {
  [Key in keyof Messages]: Messages[Key] extends string ? Key : never;
}[keyof Messages];
