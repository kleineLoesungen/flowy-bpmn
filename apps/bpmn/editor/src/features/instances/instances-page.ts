import { type Instance, type InstanceQuery, type Scope, type VersionCount, engine } from '../../api/engine';
import { type Process, store } from '../../api/store';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { statusBadge } from '../instance/instance-page';
import { SearchPicker } from '../picker/search-picker';
import { Names, instanceLink } from '../tasks/names';

/** Elements of the instances page in index.html. */
export interface InstancesUi {
  scope: HTMLElement;
  status: HTMLSelectElement;
  search: HTMLInputElement;
  flow: HTMLInputElement;
  version: HTMLSelectElement;
  summary: HTMLElement;
  list: HTMLElement;
  more: HTMLButtonElement;
  notice: HTMLElement;
}

const PAGE = 50;

/**
 * "Vorgänge": instances filtered by involvement, status, flow and version,
 * searched by flow or starter, a page at a time (issue #29). A flow can open
 * it with `#instances?process=<id>&version=<n>`.
 */
export class InstancesPage {
  private readonly names = new Names();
  private readonly flowPicker: SearchPicker;
  private processes: Process[] = [];
  private items: Instance[] = [];
  private total = 0;
  private searchTimer: number | undefined;

  constructor(
    private readonly ui: InstancesUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    this.flowPicker = new SearchPicker({
      input: ui.flow,
      placeholder: messages.allFlows,
      options: () => [
        { value: '', label: messages.allFlows },
        ...this.processes.map((process) => ({ value: process.id, label: process.name })),
      ],
      onPick: () => void this.run(() => this.flowChanged()),
    });
    ui.scope.addEventListener('change', () => void this.run(() => this.reload()));
    ui.status.addEventListener('change', () => void this.run(() => this.reload()));
    ui.version.addEventListener('change', () => void this.run(() => this.reload()));
    ui.search.addEventListener('input', () => {
      window.clearTimeout(this.searchTimer);
      this.searchTimer = window.setTimeout(() => void this.run(() => this.reload()), 300);
    });
    ui.more.addEventListener('click', () => void this.run(() => this.loadMore()));
  }

  /** `params` may preselect `process`, `version` and `scope`. */
  async show(params: URLSearchParams): Promise<void> {
    await this.run(async () => {
      const [, processes] = await Promise.all([this.names.load(), store.listProcesses()]);
      this.processes = processes;
      const process = params.get('process');
      if (process !== null) {
        this.flowPicker.setValue(process, this.processes.find((p) => p.id === process)?.name);
        this.setScope('visible');
        await this.fillVersions(params.get('version') ?? '');
      } else if (params.get('scope') !== null) {
        this.setScope(params.get('scope') as Scope);
      }
      await this.reload();
    });
    if (params.get('deleted') !== null) {
      this.notify('success', messages.instanceDeleted);
    }
  }

  private scope(): Scope {
    const checked = this.ui.scope.querySelector<HTMLInputElement>('input:checked');
    return (checked?.value ?? 'mine') as Scope;
  }

  private setScope(scope: Scope): void {
    const input = this.ui.scope.querySelector<HTMLInputElement>(`input[value="${scope}"]`);
    if (input) {
      input.checked = true;
    }
  }

  private query(offset: number): InstanceQuery {
    const version = this.ui.version.value;
    return {
      scope: this.scope(),
      status: this.ui.status.value as InstanceQuery['status'],
      processId: this.flowPicker.value || undefined,
      version: version === '' ? undefined : Number(version),
      q: this.ui.search.value.trim() || undefined,
      limit: PAGE,
      offset,
    };
  }

  private async flowChanged(): Promise<void> {
    // A chosen flow is about the flow, not about me: show everything visible.
    if (this.flowPicker.value) {
      this.setScope('visible');
    }
    await this.fillVersions('');
    await this.reload();
  }

  /** Versions of the chosen flow with their counts. */
  private async fillVersions(selected: string): Promise<void> {
    const processId = this.flowPicker.value;
    const counts: VersionCount[] = processId ? await engine.countInstances(processId) : [];
    const all = create('option', { text: messages.allVersions });
    all.value = '';
    this.ui.version.replaceChildren(
      all,
      ...counts.map((count) => {
        const option = create('option', {
          text: messages.versionCounts(count.version, count.running, count.completed),
        });
        option.value = String(count.version);
        return option;
      }),
    );
    this.ui.version.value = counts.some((count) => String(count.version) === selected) ? selected : '';
    this.ui.version.hidden = !processId;
  }

  private async reload(): Promise<void> {
    const page = await engine.listInstances(this.query(0));
    this.items = page.items;
    this.total = page.total;
    this.render();
  }

  private async loadMore(): Promise<void> {
    const page = await engine.listInstances(this.query(this.items.length));
    this.items = [...this.items, ...page.items];
    this.total = page.total;
    this.render();
  }

  private render(): void {
    this.ui.summary.textContent = messages.instanceCount(this.total);
    this.ui.more.hidden = this.items.length >= this.total;
    if (this.items.length === 0) {
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: messages.noInstancesFound }));
      return;
    }
    this.ui.list.replaceChildren(...this.items.map((instance) => this.item(instance)));
  }

  private item(instance: Instance): HTMLElement {
    const look = statusBadge(instance.status, instance.completedAt === null ? '' : formatDateTime(instance.completedAt));
    const state =
      instance.status === 'running'
        ? messages.waitingFor(instance.tasks.map((task) => this.names.waiting(task)).join(', '))
        : look.detail;
    const badge = create('span', { className: look.className, text: look.text });
    return create('li', { className: 'card instance-item' }, [
      create('div', { className: 'instance-head' }, [
        create('span', { className: 'user-name', text: instance.name }),
        badge,
      ]),
      create('span', {
        className: 'muted',
        text: `${instance.process.name} · ${messages.version(instance.process.version)} · ${messages.startedBy(
          this.names.person(instance.startedBy.id, instance.startedBy.name),
          formatDateTime(instance.startedAt),
        )}`,
      }),
      create('span', { text: state }),
      instanceLink(instance.id),
    ]);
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
      console.error('Instance list failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}
