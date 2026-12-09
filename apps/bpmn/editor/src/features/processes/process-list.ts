import type { Process } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';

/** Most processes listed at once; the search narrows the rest down. */
const LIMIT = 100;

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
    const items = processes.slice(0, LIMIT).map((process) => this.item(process, openId));
    if (processes.length > LIMIT) {
      items.push(create('li', { className: 'muted', text: messages.moreMatches(processes.length - LIMIT) }));
    }
    this.list.replaceChildren(...items);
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
