import type { Process } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';

/** The process list in the sidebar; the open process is highlighted. */
export class ProcessList {
  constructor(
    private readonly list: HTMLElement,
    private readonly onOpen: (processId: string) => void,
  ) {}

  /** `emptyText` is shown when there is nothing to list. */
  render(processes: Process[], openId: string | undefined, emptyText: string = messages.noProcesses): void {
    if (processes.length === 0) {
      this.list.replaceChildren(create('li', { className: 'muted', text: emptyText }));
      return;
    }
    this.list.replaceChildren(...processes.map((process) => this.item(process, openId)));
  }

  private item(process: Process, openId: string | undefined): HTMLElement {
    const button = create('button', { className: 'process-item' }, [
      create('span', { className: 'process-name', text: process.name }),
    ]);
    button.type = 'button';
    if (process.id === openId) {
      button.setAttribute('aria-current', 'true');
    }
    button.addEventListener('click', () => this.onOpen(process.id));
    return create('li', {}, [button]);
  }
}
