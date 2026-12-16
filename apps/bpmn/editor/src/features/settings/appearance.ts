/**
 * "Mehr → Darstellung": the language and the main colour.
 *
 * The language (issue #78) is kept in the directory, so texts made on the
 * server can follow it too; picking one reloads flowy in it. The main colour
 * is everyone's own, lila the default, kept in this browser (`localStorage`)
 * and applied before the first paint by `applyAccent`.
 */

import { create } from '../../dom';
import { type Language, LANGUAGES, messages } from '../../messages';

export const ACCENTS = ['lila', 'blau', 'petrol', 'gruen', 'orange', 'rosa', 'graphit'] as const;
export type Accent = (typeof ACCENTS)[number];

const STORAGE_KEY = 'flowy.accent';
const DEFAULT: Accent = 'lila';

const isAccent = (value: string | null): value is Accent => ACCENTS.some((accent) => accent === value);

export function savedAccent(): Accent {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return isAccent(value) ? value : DEFAULT;
  } catch {
    // Storage can be blocked (private mode, settings); then lila it is.
    return DEFAULT;
  }
}

/** Sets the colour tokens of `accent` (see `[data-accent]` in style.css). */
export function applyAccent(accent: Accent): void {
  if (accent === DEFAULT) {
    delete document.documentElement.dataset.accent;
  } else {
    document.documentElement.dataset.accent = accent;
  }
}

function saveAccent(accent: Accent): void {
  try {
    localStorage.setItem(STORAGE_KEY, accent);
  } catch {
    // Not kept, but applied for this visit.
  }
}

export interface AppearanceUi {
  list: HTMLElement;
  languages: HTMLElement;
}

export interface LanguageChoice {
  /** What the person picked; `null` follows the browser. */
  picked: Language | null;
  /** Keeps a pick and shows flowy in it. */
  pick: (language: Language | null) => Promise<void>;
}

/** "Mehr → Darstellung": the language as segments, one swatch per colour, both as radio groups. */
export class AppearancePage {
  constructor(
    private readonly ui: AppearanceUi,
    private readonly language: LanguageChoice,
  ) {}

  show(): Promise<void> {
    this.showLanguages();
    this.showAccents();
    return Promise.resolve();
  }

  private showLanguages(): void {
    const choices: { value: Language | null; label: string }[] = [
      { value: null, label: messages.languageAuto },
      ...LANGUAGES.map((language) => ({ value: language, label: messages.languageNames[language] })),
    ];
    this.ui.languages.replaceChildren(
      ...choices.map(({ value, label }) => {
        const input = create('input', {});
        input.type = 'radio';
        input.name = 'language';
        input.value = value ?? 'auto';
        input.checked = value === this.language.picked;
        input.addEventListener('change', () => void this.language.pick(value));
        return create('label', {}, [input, create('span', { text: label })]);
      }),
    );
  }

  private showAccents(): void {
    const current = savedAccent();
    this.ui.list.replaceChildren(
      ...ACCENTS.map((accent) => {
        const input = create('input', {});
        input.type = 'radio';
        input.name = 'accent';
        input.value = accent;
        input.checked = accent === current;
        input.addEventListener('change', () => {
          applyAccent(accent);
          saveAccent(accent);
        });
        const label = create('label', { className: 'swatch' }, [
          input,
          create('span', { className: `swatch-color swatch-${accent}` }),
          create('span', { text: messages.accents[accent] }),
        ]);
        return label;
      }),
    );
  }
}
