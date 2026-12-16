/**
 * "Mehr → Arbeitszeit" for admins (issue #151): when a working day starts and
 * ends, Monday to Friday. flowy turns hours into working days with its length
 * and measures real run times only within it (issue #152). Versions deployed
 * before keep the working day they were deployed with.
 */

import type { WorkingHours } from '../../api/store';
import { messages } from '../../messages';

export interface WorkingHoursUi {
  form: HTMLFormElement;
  start: HTMLInputElement;
  end: HTMLInputElement;
  notice: HTMLElement;
}

export interface WorkingHoursStore {
  get: () => Promise<WorkingHours>;
  set: (hours: { start: string; end: string }) => Promise<WorkingHours>;
}

export class WorkingHoursPage {
  constructor(
    private readonly ui: WorkingHoursUi,
    private readonly store: WorkingHoursStore,
    /** Tells the editor the new length of a working day. */
    private readonly changed: (hours: WorkingHours) => void,
    private readonly describeError: (error: unknown) => string,
  ) {
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.save();
    });
  }

  async show(): Promise<void> {
    this.ui.notice.hidden = true;
    this.fill(await this.store.get());
  }

  private fill(hours: WorkingHours): void {
    this.ui.start.value = hours.start;
    this.ui.end.value = hours.end;
  }

  private async save(): Promise<void> {
    const { notice, start, end } = this.ui;
    notice.hidden = true;
    try {
      const hours = await this.store.set({ start: start.value, end: end.value });
      this.fill(hours);
      this.changed(hours);
      this.notify('success', messages.workingHoursSaved(hours.start, hours.end, messages.hours(hours.dayMinutes / 60)));
    } catch (error) {
      console.error('Saving the working hours failed', error);
      this.notify('error', this.describeError(error));
    }
  }

  private notify(kind: 'success' | 'error', text: string): void {
    this.ui.notice.textContent = text;
    this.ui.notice.dataset.kind = kind;
    this.ui.notice.hidden = false;
  }
}
