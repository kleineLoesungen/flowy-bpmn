import type { Process, Tag } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';
import { tagChips } from '../tags/tag-picker';

/** Most processes listed at once; the search narrows the rest down. */
const LIMIT = 100;

/** The process list in the sidebar; the open process is highlighted. */
export class ProcessList {
  constructor(
    private readonly list: HTMLElement,
    private readonly onOpen: (processId: string) => void,
  ) {}

  /** `emptyText` is shown when there is nothing to list. */
  render(
    processes: Process[],
    openId: string | undefined,
    emptyText: string = messages.noProcesses,
    tags: Tag[] = [],
  ): void {
    if (processes.length === 0) {
      this.list.replaceChildren(create('li', { className: 'muted', text: emptyText }));
      return;
    }
    const items = processes.slice(0, LIMIT).map((process) => this.item(process, openId, tags));
    if (processes.length > LIMIT) {
      items.push(create('li', { className: 'muted', text: messages.moreMatches(processes.length - LIMIT) }));
    }
    this.list.replaceChildren(...items);
  }

  private item(process: Process, openId: string | undefined, tags: Tag[]): HTMLElement {
    const name = create('span', { className: 'process-name' }, [create('span', { text: process.name })]);
    if (process.tags.length > 0) {
      name.append(tagChips(process.tags, tags));
    }
    // Shortened by CSS to two lines; the whole text is in the flow's head (issue #83).
    if (process.description !== '') {
      name.append(create('span', { className: 'process-description', text: process.description }));
    }
    const button = create('button', { className: 'process-item' }, [name]);
    if (process.visibility !== 'public') {
      const label = process.visibility === 'secret' ? messages.secretBadge : messages.lockedBadge;
      button.append(lockIcon(label));
      button.title = label;
    }
    // Only documented flows are marked, since nobody starts them (issue #153).
    if (process.documentationOnly) {
      button.append(create('span', { className: 'lock-badge documentation-badge', text: messages.documentationOnlyBadge }));
    }
    button.type = 'button';
    if (process.id === openId) {
      button.setAttribute('aria-current', 'true');
    }
    button.addEventListener('click', () => this.onOpen(process.id));
    return create('li', {}, [button]);
  }
}

/** The padlock of locked and secret flows (ADR 14, issue #73). */
function lockIcon(label: string): SVGSVGElement {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'lock-icon');
  svg.setAttribute('aria-label', label);
  svg.setAttribute('role', 'img');
  // Lucide's "lock" (ISC), like the icons in index.html.
  svg.innerHTML = '<rect width="18" height="11" x="3" y="11" rx="2" ry="2" /><path d="M7 11V7a5 5 0 0 1 10 0v4" />';
  return svg;
}
