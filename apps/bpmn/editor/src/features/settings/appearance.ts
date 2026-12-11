/**
 * The main colour: everyone picks their own, lila is the default. Kept in this
 * browser (`localStorage`), applied before the first paint by `applyAccent`.
 */

import { create } from '../../dom';
import { messages } from '../../messages';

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
}

/** "Mehr → Darstellung": one swatch per colour, as a radio group. */
export class AppearancePage {
  constructor(private readonly ui: AppearanceUi) {}

  show(): Promise<void> {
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
    return Promise.resolve();
  }
}
