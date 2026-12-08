import type { Process } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';

/** The process list in the sidebar; the open process is highlighted. */
export class ProcessList {
  constructor(
    private readonly list: HTMLElement,
    private readonly onOpen: (processId: string) => void,
    private readonly roleName: (key: string) => string,
  ) {}

  render(processes: Process[], openId: string | undefined): void {
    if (processes.length === 0) {
      this.list.replaceChildren(create('li', { className: 'muted', text: messages.noProcesses }));
      return;
    }
    this.list.replaceChildren(...processes.map((process) => this.item(process, openId)));
  }

  private item(process: Process, openId: string | undefined): HTMLElement {
    const version =
      process.latestVersion === null
        ? messages.noVersion
        : messages.latestVersion(process.latestVersion);
    const owner = process.ownerRole === null ? messages.noOwner : this.roleName(process.ownerRole);
    const state = `${owner} · ${version}`;
    const button = create('button', { className: 'process-item' }, [
      create('span', { className: 'process-name', text: process.name }),
      create('span', { className: 'process-state', text: state }),
    ]);
    button.type = 'button';
    if (process.id === openId) {
      button.setAttribute('aria-current', 'true');
    }
    button.addEventListener('click', () => this.onOpen(process.id));
    return create('li', {}, [button]);
  }
}
