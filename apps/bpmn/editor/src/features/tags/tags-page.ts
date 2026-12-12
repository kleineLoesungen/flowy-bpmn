import type { Me } from '../../api/directory';
import { type Tag, store } from '../../api/store';
import { create } from '../../dom';
import { messages } from '../../messages';

/** Elements of the tags page in index.html. */
export interface TagsUi {
  list: HTMLElement;
  notice: HTMLElement;
}

/**
 * The tag catalog (issue #60): everyone reads it with how many flows use a
 * tag. Tags are added where they are used, in a flow's settings; admins
 * rename and delete them here (issue #66).
 */
export class TagsPage {
  private tags: Tag[] = [];

  constructor(
    private readonly me: Me,
    private readonly ui: TagsUi,
    private readonly describeError: (error: unknown) => string,
  ) {}

  async show(): Promise<void> {
    await this.run(async () => {
      this.tags = await store.listTags();
      this.render();
    });
  }

  private async rename(tag: Tag, name: string): Promise<void> {
    if (name.trim() === tag.name) {
      return;
    }
    const renamed = await store.renameTag(tag.key, name.trim());
    this.tags = this.tags.map((candidate) => (candidate.key === renamed.key ? renamed : candidate));
    this.notify('success', messages.tagRenamed(renamed.name));
  }

  private async remove(tag: Tag): Promise<void> {
    if (!window.confirm(messages.deleteEntryConfirm(tag.name, tag.processCount))) {
      return;
    }
    await store.deleteEntry('tags', tag.key);
    this.tags = await store.listTags();
    this.render();
    this.notify('success', messages.entryDeleted(tag.name));
  }

  private render(): void {
    const shown = this.tags.filter((tag) => tag.deletedAt === null);
    if (shown.length === 0) {
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: messages.noTags }));
      return;
    }
    this.ui.list.replaceChildren(...shown.map((tag) => this.item(tag)));
  }

  private item(tag: Tag): HTMLElement {
    const usage = create('span', { className: 'muted', text: messages.usedIn(tag.processCount) });
    if (!this.me.isAdmin) {
      return create('li', { className: 'element-item' }, [
        create('span', { className: 'tag-chip', text: tag.name }),
        create('code', { text: tag.key }),
        usage,
      ]);
    }
    const name = create('input', { className: 'role-name-input' });
    name.value = tag.name;
    name.maxLength = 100;
    name.setAttribute('aria-label', messages.tagNameOf(tag.key));
    name.addEventListener('change', () => void this.run(() => this.rename(tag, name.value)));
    const remove = create('button', { className: 'link-button danger-link', text: messages.delete });
    remove.type = 'button';
    remove.setAttribute('aria-label', messages.deleteEntryOf(tag.name));
    remove.addEventListener('click', () => void this.run(() => this.remove(tag)));
    return create('li', { className: 'element-item' }, [name, create('code', { text: tag.key }), usage, remove]);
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
      console.error('Tag action failed', error);
      this.notify('error', this.describeError(error));
      this.render();
    }
  }
}
