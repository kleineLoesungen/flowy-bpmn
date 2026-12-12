import { type Conflict, store } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';

/** Elements of the conflicts page in index.html. */
export interface ConflictsUi {
  list: HTMLElement;
  notice: HTMLElement;
  /** Counts on "Mehr" and its menu entry, so admins notice without looking. */
  badges: HTMLElement[];
}

/**
 * Conflicts between flows, for admins (issue #73): call tasks whose flow became
 * secret, was archived or is gone. Admins need not take part to be told; only
 * they see everything. The flow's owner changes the call.
 */
export class ConflictsPage {
  constructor(
    private readonly ui: ConflictsUi,
    private readonly describeError: (error: unknown) => string,
  ) {}

  async show(): Promise<void> {
    try {
      this.render(await this.load());
    } catch (error) {
      this.ui.notice.textContent = this.describeError(error);
      this.ui.notice.dataset.kind = 'error';
      this.ui.notice.hidden = false;
    }
  }

  /** Updates the counts; a failure only leaves them as they are. */
  async refreshBadges(): Promise<void> {
    try {
      await this.load();
    } catch (error) {
      console.warn('Counting conflicts failed', error);
    }
  }

  private async load(): Promise<Conflict[]> {
    const conflicts = await store.listConflicts();
    for (const badge of this.ui.badges) {
      badge.textContent = conflicts.length === 0 ? '' : String(conflicts.length);
      badge.hidden = conflicts.length === 0;
      badge.setAttribute('aria-label', messages.conflictsBadge(conflicts.length));
    }
    return conflicts;
  }

  private render(conflicts: Conflict[]): void {
    this.ui.notice.hidden = true;
    if (conflicts.length === 0) {
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: messages.noConflicts }));
      return;
    }
    this.ui.list.replaceChildren(
      ...conflicts.map((conflict) =>
        create('li', { className: 'conflict-item' }, [
          create('span', {
            text: messages.conflictText(
              conflict.taskName ?? conflict.taskId,
              conflict.processName,
              conflict.calledName ?? conflict.calledId,
              conflict.reason,
            ),
          }),
        ]),
      ),
    );
  }
}
