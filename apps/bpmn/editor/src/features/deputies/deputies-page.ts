import { type Deputy, type Me, type Person, directory, displayName } from '../../api/directory';
import { create } from '../../dom';
import { messages } from '../../messages';
import { SearchPicker } from '../picker/search-picker';

/** Elements of the deputies page in index.html. */
export interface DeputiesUi {
  supervisorInfo: HTMLElement;
  form: HTMLFormElement;
  person: HTMLInputElement;
  from: HTMLInputElement;
  until: HTMLInputElement;
  list: HTMLElement;
  notice: HTMLElement;
}

const day = new Intl.DateTimeFormat('de-DE', { dateStyle: 'medium' });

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
  return `${day.format(new Date(from))} – ${day.format(lastDay)}`;
}

/** Page for every user: who stands in for me, and when. */
export class DeputiesPage {
  private people: Person[] = [];
  private deputies: Deputy[] = [];
  private readonly personPicker: SearchPicker;

  constructor(
    private readonly me: Me,
    private readonly ui: DeputiesUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    this.personPicker = new SearchPicker({
      input: ui.person,
      placeholder: messages.searchPerson,
      options: () =>
        this.people.map((person) => ({ value: person.id, label: displayName(person), detail: person.email ?? '' })),
      onPick: () => undefined,
    });
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(() => this.add());
    });
  }

  async show(): Promise<void> {
    await this.run(async () => {
      const [people, deputies, me] = await Promise.all([
        directory.listPeople(),
        directory.listDeputies(),
        directory.me(),
      ]);
      this.people = people.filter((person) => person.id !== this.me.userId);
      this.deputies = deputies;
      this.renderSupervisor(me.supervisor);
      this.renderForm();
      this.renderList();
    });
  }

  private async add(): Promise<void> {
    const { from, until } = this.ui;
    const start = startOfDay(from.value);
    const lastDay = startOfDay(until.value);
    if (lastDay < start) {
      this.notify('error', messages.deputyPeriodOrder);
      return;
    }
    const end = new Date(lastDay);
    end.setDate(end.getDate() + 1);
    const deputyId = this.personPicker.value;
    if (deputyId === undefined) {
      this.notify('error', messages.choosePerson);
      this.personPicker.focus();
      return;
    }
    const deputy = await directory.addDeputy(deputyId, start, end);
    this.deputies = await directory.listDeputies();
    this.renderList();
    this.notify('success', messages.deputyAdded(displayName(deputy.person)));
  }

  private async remove(deputy: Deputy): Promise<void> {
    await directory.removeDeputy(deputy.id);
    this.deputies = this.deputies.filter((candidate) => candidate.id !== deputy.id);
    this.renderList();
    this.notify('success', messages.deputyRemoved(displayName(deputy.person)));
  }

  private renderSupervisor(supervisor: Person | null): void {
    this.ui.supervisorInfo.textContent =
      supervisor === null ? messages.noSupervisor : messages.yourSupervisor(displayName(supervisor));
  }

  private renderForm(): void {
    const { from, until } = this.ui;
    const today = inputValue(new Date());
    from.min = today;
    until.min = today;
    from.value ||= today;
    until.value ||= today;
  }

  private renderList(): void {
    if (this.deputies.length === 0) {
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: messages.noDeputies }));
      return;
    }
    const now = Date.now();
    this.ui.list.replaceChildren(
      ...this.deputies.map((deputy) => {
        const running = new Date(deputy.from).getTime() <= now;
        const remove = create('button', { text: messages.removeDeputy });
        remove.type = 'button';
        remove.setAttribute('aria-label', messages.removeDeputyOf(displayName(deputy.person)));
        remove.addEventListener('click', () => void this.run(() => this.remove(deputy)));
        return create('li', { className: 'deputy-item' }, [
          create('span', { className: 'user-name', text: displayName(deputy.person) }),
          create('span', { text: formatPeriod(deputy.from, deputy.until) }),
          create('span', { className: 'muted', text: running ? messages.deputyRunning : '' }),
          remove,
        ]);
      }),
    );
  }

  private notify(kind: 'success' | 'error', text: string): void {
    this.ui.notice.textContent = text;
    this.ui.notice.dataset.kind = kind;
    this.ui.notice.hidden = false;
  }

  private async run(action: () => Promise<void>): Promise<void> {
    this.ui.notice.hidden = true;
    try {
      await action();
    } catch (error) {
      console.error('Deputy action failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}
