import { type Credential, store } from '../../api/store';
import { create, formatDateTime } from '../../dom';
import { messages } from '../../messages';
import { keyFromName } from '../roles/roles-page';

/** Elements of the credentials page in index.html. */
export interface CredentialsUi {
  form: HTMLFormElement;
  name: HTMLInputElement;
  key: HTMLInputElement;
  value: HTMLInputElement;
  list: HTMLElement;
  notice: HTMLElement;
}

/**
 * Credentials for webhooks (ADR 18), for admins: a name, a key flows refer
 * to, and a value that is never shown again. Admins may set a new value or
 * remove one; webhooks that still use it then go on with a note.
 */
export class CredentialsPage {
  private credentials: Credential[] = [];

  constructor(
    private readonly ui: CredentialsUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    let keyEdited = false;
    ui.key.addEventListener('input', () => {
      keyEdited = ui.key.value !== '';
    });
    ui.name.addEventListener('input', () => {
      if (!keyEdited) {
        ui.key.value = keyFromName(ui.name.value);
      }
    });
    ui.form.addEventListener('submit', (event) => {
      event.preventDefault();
      void this.run(async () => {
        const created = await store.createCredential({
          key: ui.key.value.trim(),
          name: ui.name.value.trim(),
          value: ui.value.value,
        });
        ui.form.reset();
        keyEdited = false;
        await this.load();
        this.notify('success', messages.credentialCreated(created.name));
      });
    });
  }

  async show(): Promise<void> {
    await this.run(() => this.load());
  }

  private async load(): Promise<void> {
    this.credentials = await store.listCredentials();
    this.render();
  }

  private render(): void {
    if (this.credentials.length === 0) {
      this.ui.list.replaceChildren(create('li', { className: 'muted', text: messages.noCredentials }));
      return;
    }
    this.ui.list.replaceChildren(...this.credentials.map((credential) => this.item(credential)));
  }

  private item(credential: Credential): HTMLElement {
    const value = create('input', { className: 'credential-value' });
    value.type = 'password';
    value.autocomplete = 'new-password';
    value.placeholder = messages.credentialNewValue;
    value.setAttribute('aria-label', `${messages.credentialNewValue}: ${credential.name}`);
    const save = create('button', { text: messages.save });
    save.type = 'submit';
    const form = create('form', { className: 'inline-form' }, [value, save]);
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      if (value.value === '') {
        return;
      }
      void this.run(async () => {
        await store.updateCredential(credential.key, { value: value.value });
        await this.load();
        this.notify('success', messages.credentialUpdated(credential.name));
      });
    });
    const remove = create('button', { className: 'link-button danger-link', text: messages.delete });
    remove.type = 'button';
    remove.setAttribute('aria-label', messages.deleteEntryOf(credential.name));
    remove.addEventListener('click', () => {
      if (!window.confirm(messages.credentialDeleteConfirm(credential.name))) {
        return;
      }
      void this.run(async () => {
        await store.deleteCredential(credential.key);
        await this.load();
        this.notify('success', messages.credentialDeleted(credential.name));
      });
    });
    return create('li', { className: 'element-item credential-item' }, [
      create('span', { className: 'user-name', text: credential.name }),
      create('code', { text: credential.key }),
      create('span', { className: 'muted', text: messages.credentialChanged(formatDateTime(credential.updatedAt)) }),
      form,
      remove,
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
      console.error('Credential action failed', error);
      this.notify('error', this.describeError(error));
    }
  }
}
